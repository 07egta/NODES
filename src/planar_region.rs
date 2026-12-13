//! Bounded, explicitly quantized planar regions for fabrication. Coordinates are
//! in caller units (e.g. mm). No implicit scaling, tolerance or repair policy.
//! The grid predicates are exact; constructed intersections are NOT exact CAD
//! intersections. This API is independent of B-rep, NURBS and mesh import.
use clipper2_rust::{ClipType, Clipper64, FillRule, Paths64, Point64};
use spade::{ConstrainedDelaunayTriangulation, Point2 as SpadePoint, Triangulation};
use std::collections::{BTreeMap, BTreeSet};

pub type Point2 = [f64; 2];
pub type Point3 = [f64; 3];
type IPoint = [i64; 2];
type Ring = Vec<IPoint>;
pub const MAX_REGION_VERTICES: usize = 4096;
// Well within the Clipper integer range, exactly representable by f64 for
// Spade, and leaves ample i128 headroom for determinants and accumulated area.
const MAX_GRID: f64 = 1.0e12;

fn check_cancel(cancel: &dyn Fn() -> bool) -> Result<(), String> {
    if cancel() {
        Err("平面領域の計算を停止しました。".into())
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    step: f64,
}

impl Grid {
    /// Grid spacing in caller units. Use a common local frame for both operands.
    pub fn new(step: f64) -> Result<Self, String> {
        if !(1.0e-100..=1.0e100).contains(&step) {
            return Err("格子間隔は有限な正数 (1e-100〜1e100) にしてください。".into());
        }
        Ok(Self { step })
    }

    pub fn step(self) -> f64 {
        self.step
    }

    fn snap(self, point: Point2) -> Result<IPoint, String> {
        let q = point.map(|v| (v / self.step).round());
        if q.iter().any(|v| !v.is_finite() || v.abs() > MAX_GRID) {
            return Err("座標が格子範囲を超えています。原点・格子間隔を調整してください。".into());
        }
        Ok(q.map(|v| v as i64))
    }

    fn unsnap(self, point: IPoint) -> Point2 {
        point.map(|v| v as f64 * self.step)
    }

    /// Check the raw snapped contours before regularization. A repeated closing
    /// vertex and exact consecutive duplicates are accepted; self crossings,
    /// overlaps, backtracking and T-junctions are not. Nested rings are allowed.
    pub fn validate_contours(
        self,
        contours: &[Vec<Point2>],
        cancel: &dyn Fn() -> bool,
    ) -> Result<BoundaryReport, String> {
        audit(&snap_contours(self, contours, cancel)?, false, cancel)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    /// Nested rings alternate material and void regardless of winding.
    EvenOdd,
    /// Material where the signed winding is nonzero.
    NonZero,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boolean {
    Union,
    Difference,
    Intersection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Location {
    Outside,
    Boundary,
    Inside,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundaryReport {
    /// Separate loops share one or more endpoints. Valid as an area region,
    /// but not certified as disjoint closed laser-cut paths.
    pub point_contact: bool,
}

impl BoundaryReport {
    pub fn disjoint_loops(self) -> bool {
        !self.point_contact
    }
}

/// Canonical, oriented, open-ended rings on one integer grid. Outer boundaries
/// are CCW, holes CW; nested material islands are independent CCW rings.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    grid: Grid,
    rings: Vec<Ring>,
    boundary: BoundaryReport,
}

/// Hierarchy entry indexed in the same order as Region::contours().
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContourInfo {
    pub parent: Option<usize>,
    pub depth: usize,
    pub twice_signed_grid_area: i128,
}

impl ContourInfo {
    pub fn is_hole(self) -> bool {
        !self.depth.is_multiple_of(2)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlanarMesh {
    pub vertices: Vec<Point2>,
    pub triangles: Vec<[usize; 3]>,
}

impl Region {
    /// Explicitly regularize contours using the selected winding rule. This may
    /// split self intersections or remove zero-area parts. Empty results are
    /// valid. Call Grid::validate_contours first to reject malformed input.
    pub fn from_contours(
        grid: Grid,
        contours: &[Vec<Point2>],
        fill: Fill,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        let input = snap_contours(grid, contours, cancel)?;
        let fill = match fill {
            Fill::EvenOdd => FillRule::EvenOdd,
            Fill::NonZero => FillRule::NonZero,
        };
        Self::clip(grid, &input, &[], ClipType::Union, fill, cancel)
    }

    pub fn boolean(
        &self,
        other: &Self,
        op: Boolean,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        check_cancel(cancel)?;
        if self.grid != other.grid {
            return Err("平面領域の格子間隔が一致しません。".into());
        }
        if self.is_empty() || other.is_empty() {
            return Ok(match op {
                Boolean::Union if self.is_empty() => other.clone(),
                Boolean::Union | Boolean::Difference => self.clone(),
                Boolean::Intersection if self.is_empty() => self.clone(),
                Boolean::Intersection => other.clone(),
            });
        }
        let op = match op {
            Boolean::Union => ClipType::Union,
            Boolean::Difference => ClipType::Difference,
            Boolean::Intersection => ClipType::Intersection,
        };
        Self::clip(
            self.grid,
            &self.rings,
            &other.rings,
            op,
            FillRule::NonZero,
            cancel,
        )
    }

    fn clip(
        grid: Grid,
        subject: &[Ring],
        clip: &[Ring],
        op: ClipType,
        fill: FillRule,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        check_cancel(cancel)?;
        limit(subject.iter().chain(clip).map(Vec::len))?;
        if subject.is_empty() && clip.is_empty() {
            return Ok(Self {
                grid,
                rings: Vec::new(),
                boundary: BoundaryReport {
                    point_contact: false,
                },
            });
        }
        let paths = |rings: &[Ring]| -> Paths64 {
            rings
                .iter()
                .map(|r| r.iter().map(|p| Point64 { x: p[0], y: p[1] }).collect())
                .collect()
        };
        let mut engine = Clipper64::new();
        engine.set_preserve_collinear(true);
        engine.add_subject(&paths(subject));
        engine.add_clip(&paths(clip));
        let mut result = Paths64::new();
        // Non-interruptible upstream call; check cancellation on both sides.
        if !engine.execute(op, fill, &mut result, None) || engine.error_code() != 0 {
            return Err("平面領域の Boolean 演算に失敗しました。".into());
        }
        check_cancel(cancel)?;
        limit(result.iter().map(Vec::len))?;
        let mut pending: Vec<Ring> = result
            .into_iter()
            .map(|r| r.into_iter().map(|p| [p.x, p.y]).collect())
            .collect();
        insert_contact_vertices(&mut pending, cancel)?;
        cancel_shared_edges(&mut pending, cancel)?;
        let mut rings = Vec::new();
        // Clipper can produce a contour that visits a point contact twice.
        // Separate those cycles without perturbing coordinates or winding.
        while let Some(mut ring) = pending.pop() {
            check_cancel(cancel)?;
            ring.dedup();
            if ring.first() == ring.last() {
                ring.pop();
            }
            if ring.len() < 3 {
                return Err("Boolean の出力輪郭が退化しています。".into());
            }
            let mut seen = BTreeMap::new();
            let repeated = ring
                .iter()
                .enumerate()
                .find_map(|(j, &p)| seen.insert(p, j).map(|i| (i, j)));
            if let Some((i, j)) = repeated {
                let part = ring[i..j].to_vec();
                drop(ring.drain(i..j));
                pending.push(part);
                pending.push(ring);
                continue;
            }
            let start = ring
                .iter()
                .enumerate()
                .min_by_key(|(_, p)| **p)
                .map(|(i, _)| i)
                .ok_or_else(|| "空の輪郭です。".to_owned())?;
            ring.rotate_left(start);
            rings.push(ring);
        }
        rings.sort_unstable();
        let boundary = audit(&rings, true, cancel)?;
        if !rings.is_empty() && area2(&rings) <= 0 {
            return Err("Boolean 出力の面積または向きが不正です。".into());
        }
        Ok(Self {
            grid,
            rings,
            boundary,
        })
    }

    pub fn grid(&self) -> Grid {
        self.grid
    }

    pub fn is_empty(&self) -> bool {
        self.rings.is_empty()
    }

    pub fn boundary_report(&self) -> BoundaryReport {
        self.boundary
    }

    /// Coordinates converted back from the grid; closure is implicit.
    pub fn contours(&self) -> Vec<Vec<Point2>> {
        self.rings
            .iter()
            .map(|r| r.iter().map(|&p| self.grid.unsnap(p)).collect())
            .collect()
    }

    /// Exact containment hierarchy for the audited contours. A parent is the
    /// smallest containing ring; even depth is material, odd depth is a hole.
    /// Point tangencies do not change nesting.
    pub fn contour_info(&self, cancel: &dyn Fn() -> bool) -> Result<Vec<ContourInfo>, String> {
        check_cancel(cancel)?;
        let areas: Vec<_> = self.rings.iter().map(|r| ring_area2(r)).collect();
        let mut info = Vec::with_capacity(self.rings.len());
        for (i, ring) in self.rings.iter().enumerate() {
            check_cancel(cancel)?;
            let a = ring[0].map(i128::from);
            let b = ring[1].map(i128::from);
            let midpoint = [a[0] + b[0], a[1] + b[1]];
            let mut containers = Vec::new();
            for (j, other) in self.rings.iter().enumerate() {
                if i == j {
                    continue;
                }
                match winding_scaled(other, midpoint, 2) {
                    Some(0) => {}
                    Some(_) => containers.push(j),
                    None => return Err("輪郭の包含階層が不正です。".into()),
                }
            }
            info.push(ContourInfo {
                parent: containers.iter().copied().min_by_key(|&j| areas[j].abs()),
                depth: containers.len(),
                twice_signed_grid_area: areas[i],
            });
        }
        Ok(info)
    }

    /// Exact twice-signed material area in integer grid units squared.
    pub fn twice_grid_area(&self) -> i128 {
        area2(&self.rings)
    }

    /// Area in caller units squared; conversion to f64 rounds.
    pub fn area(&self) -> f64 {
        self.twice_grid_area() as f64 * 0.5 * self.grid.step * self.grid.step
    }

    /// Classify a query AFTER snapping it to this grid. A point within one
    /// rounding cell of a boundary can be classified as Boundary.
    pub fn locate(&self, point: Point2) -> Result<Location, String> {
        let p = self.grid.snap(point)?.map(i128::from);
        Ok(locate_scaled(&self.rings, p, 1))
    }

    /// Hole-aware constrained triangulation. No triangles outside the region;
    /// the exact grid area and oriented boundary are audited before return.
    pub fn triangulate(&self, cancel: &dyn Fn() -> bool) -> Result<PlanarMesh, String> {
        check_cancel(cancel)?;
        if self.is_empty() {
            return Ok(PlanarMesh {
                vertices: Vec::new(),
                triangles: Vec::new(),
            });
        }
        let unique: BTreeSet<_> = self.rings.iter().flatten().copied().collect();
        let points: Vec<_> = unique.into_iter().collect();
        let ids: BTreeMap<_, _> = points.iter().enumerate().map(|(i, &p)| (p, i)).collect();
        let mut expected = BTreeMap::new();
        let mut edges = Vec::new();
        for ring in &self.rings {
            for (a, b) in ring_edges(ring) {
                let (a, b) = (ids[&a], ids[&b]);
                edges.push([a, b]);
                add_edge(&mut expected, a, b);
            }
        }
        let vertices = points
            .iter()
            .map(|p| SpadePoint::new(p[0] as f64, p[1] as f64))
            .collect();
        let mut conflict = false;
        check_cancel(cancel)?;
        let cdt = ConstrainedDelaunayTriangulation::<SpadePoint<f64>>::try_bulk_load_cdt(
            vertices,
            edges,
            |_| conflict = true,
        )
        .map_err(|e| format!("平面の三角形分割に失敗しました: {e:?}"))?;
        check_cancel(cancel)?;
        if conflict || cdt.num_vertices() != points.len() {
            return Err("制約辺が失われました。".into());
        }
        for v in cdt.vertices() {
            let p = v.position();
            let Some(q) = points.get(v.index()) else {
                return Err("分割の頂点番号が不正です。".into());
            };
            if [p.x, p.y] != q.map(|x| x as f64) {
                return Err("分割で頂点順序が変わりました。".into());
            }
        }
        let mut triangles = Vec::new();
        let mut actual = BTreeMap::new();
        let mut total = 0i128;
        for face in cdt.inner_faces() {
            check_cancel(cancel)?;
            let mut t = face.vertices().map(|v| v.index());
            let [a, b, c] = t.map(|i| points[i]);
            let centroid = [
                i128::from(a[0]) + i128::from(b[0]) + i128::from(c[0]),
                i128::from(a[1]) + i128::from(b[1]) + i128::from(c[1]),
            ];
            match locate_scaled(&self.rings, centroid, 3) {
                Location::Outside => continue,
                Location::Boundary => {
                    return Err("三角形の内部が制約境界上にあります。".into());
                }
                Location::Inside => {}
            }
            let cross = orient(a, b, c);
            if cross <= 0 {
                return Err("三角形の向きが不正です。".into());
            }
            total += cross;
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                add_edge(&mut actual, a, b);
            }
            let start = if t[1] < t[0] && t[1] < t[2] {
                1
            } else if t[2] < t[0] && t[2] < t[1] {
                2
            } else {
                0
            };
            t.rotate_left(start);
            triangles.push(t);
        }
        actual.retain(|_, value| *value != 0);
        expected.retain(|_, value| *value != 0);
        if total != self.twice_grid_area() || actual != expected {
            return Err("三角形分割の面積または制約境界が一致しません。".into());
        }
        triangles.sort_unstable();
        Ok(PlanarMesh {
            vertices: points.into_iter().map(|p| self.grid.unsnap(p)).collect(),
            triangles,
        })
    }
}

fn add_edge(edges: &mut BTreeMap<(usize, usize), i32>, a: usize, b: usize) {
    *edges.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
}

fn limit(lengths: impl Iterator<Item = usize>) -> Result<(), String> {
    let mut total = 0usize;
    for n in lengths {
        total = total.saturating_add(n);
        if total > MAX_REGION_VERTICES {
            return Err("平面領域の頂点数が上限 (4096) を超えています。".into());
        }
    }
    Ok(())
}

fn snap_contours(
    grid: Grid,
    contours: &[Vec<Point2>],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Ring>, String> {
    check_cancel(cancel)?;
    if contours.len() > MAX_REGION_VERTICES {
        return Err("輪郭数が上限を超えています。".into());
    }
    limit(contours.iter().map(Vec::len))?;
    // Reject collapsed distinct authored vertices within an operand; exact
    // duplicate coordinates are allowed (including signed zero).
    let mut authored = BTreeMap::new();
    let mut result = Vec::with_capacity(contours.len());
    for contour in contours {
        check_cancel(cancel)?;
        let mut ring = Vec::new();
        for &p in contour {
            let q = grid.snap(p)?;
            if authored.insert(q, p).is_some_and(|old| old != p) {
                return Err(
                    "格子丸めで異なる頂点が重なります。格子間隔を小さくしてください。".into(),
                );
            }
            if ring.last() != Some(&q) {
                ring.push(q);
            }
        }
        if ring.first() == ring.last() {
            ring.pop();
        }
        if ring.len() < 3 || !ring[2..].iter().any(|&p| orient(ring[0], ring[1], p) != 0) {
            return Err("輪郭は非共線な3頂点以上が必要です。".into());
        }
        result.push(ring);
    }
    Ok(result)
}

fn ring_edges(ring: &[IPoint]) -> impl Iterator<Item = (IPoint, IPoint)> + '_ {
    ring.iter()
        .copied()
        .zip(ring.iter().copied().cycle().skip(1))
}

fn orient(a: IPoint, b: IPoint, c: IPoint) -> i128 {
    let [ax, ay] = a.map(i128::from);
    let [bx, by] = b.map(i128::from);
    let [cx, cy] = c.map(i128::from);
    (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
}

fn ring_area2(ring: &[IPoint]) -> i128 {
    ring_edges(ring)
        .map(|(a, b)| i128::from(a[0]) * i128::from(b[1]) - i128::from(a[1]) * i128::from(b[0]))
        .sum()
}

fn area2(rings: &[Ring]) -> i128 {
    rings.iter().map(|r| ring_area2(r)).sum()
}

fn between(a: i64, b: i64, p: i64) -> bool {
    (a.min(b)..=a.max(b)).contains(&p)
}

fn on_segment(a: IPoint, b: IPoint, p: IPoint) -> bool {
    orient(a, b, p) == 0 && (0..2).all(|i| between(a[i], b[i], p[i]))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Contact {
    None,
    Endpoint,
    Invalid,
}

fn contact(a: IPoint, b: IPoint, c: IPoint, d: IPoint) -> Contact {
    let shared = a == c || a == d || b == c || b == d;
    let o = [
        orient(a, b, c),
        orient(a, b, d),
        orient(c, d, a),
        orient(c, d, b),
    ];
    if o == [0; 4] {
        let axis = if a[0] == b[0] { 1 } else { 0 };
        let lo = a[axis].min(b[axis]).max(c[axis].min(d[axis]));
        let hi = a[axis].max(b[axis]).min(c[axis].max(d[axis]));
        if lo < hi {
            return Contact::Invalid;
        }
        if lo == hi {
            return if shared {
                Contact::Endpoint
            } else {
                Contact::Invalid
            };
        }
        return Contact::None;
    }
    if o[0].signum() * o[1].signum() < 0 && o[2].signum() * o[3].signum() < 0 {
        return Contact::Invalid;
    }
    if on_segment(a, b, c) || on_segment(a, b, d) || on_segment(c, d, a) || on_segment(c, d, b) {
        return if shared {
            Contact::Endpoint
        } else {
            Contact::Invalid
        };
    }
    Contact::None
}

// Split only at vertices already represented on the grid. This handles a
// point on the middle of another contour's edge without a geometric nudge.
// Overlapping edges and genuine crossings remain errors in audit().
fn insert_contact_vertices(rings: &mut [Ring], cancel: &dyn Fn() -> bool) -> Result<(), String> {
    let points: BTreeSet<_> = rings.iter().flatten().copied().collect();
    if points
        .iter()
        .flatten()
        .any(|v| v.unsigned_abs() > MAX_GRID as u64)
    {
        return Err("Boolean の出力座標が格子範囲を超えています。".into());
    }
    let mut count = 0usize;
    for ring in rings {
        let mut split = Vec::new();
        for (a, b) in ring_edges(ring) {
            check_cancel(cancel)?;
            split.push(a);
            count += 1;
            let mut interior: Vec<_> = points
                .range(a.min(b)..=a.max(b))
                .copied()
                .filter(|&p| p != a && p != b && on_segment(a, b, p))
                .collect();
            if a > b {
                interior.reverse();
            }
            count += interior.len();
            if count > MAX_REGION_VERTICES {
                return Err("接触点の分割で頂点数上限を超えました。".into());
            }
            split.extend(interior);
        }
        *ring = split;
    }
    Ok(())
}

// Clipper can return two output contours that still share part of an edge,
// traversed in opposite directions (e.g. the union of squares that meet along
// one grid unit). After contact vertices are inserted those parts are exact
// opposite edge pairs; they bound no area, so drop them and re-link the rest
// into closed cycles. Repeated vertices are separated by the caller as usual.
fn cancel_shared_edges(rings: &mut Vec<Ring>, cancel: &dyn Fn() -> bool) -> Result<(), String> {
    let mut count: BTreeMap<(IPoint, IPoint), usize> = BTreeMap::new();
    for ring in rings.iter() {
        check_cancel(cancel)?;
        for (a, b) in ring_edges(ring) {
            if a != b {
                *count.entry((a, b)).or_default() += 1;
            }
        }
    }
    let shared: Vec<_> = count
        .iter()
        .filter(|((a, b), _)| a < b)
        .filter_map(|(&(a, b), &n)| count.get(&(b, a)).map(|&m| ((a, b), n.min(m))))
        .collect();
    if shared.is_empty() {
        return Ok(());
    }
    for ((a, b), n) in shared {
        for key in [(a, b), (b, a)] {
            if let Some(c) = count.get_mut(&key) {
                *c -= n;
            }
        }
    }
    let mut out: BTreeMap<IPoint, Vec<IPoint>> = BTreeMap::new();
    let mut total = 0usize;
    for ((a, b), n) in count {
        for _ in 0..n {
            out.entry(a).or_default().push(b);
            total += 1;
        }
    }
    let mut linked = Vec::new();
    let mut used = 0usize;
    while let Some((&start, _)) = out.iter().find(|(_, ends)| !ends.is_empty()) {
        check_cancel(cancel)?;
        let mut ring = vec![start];
        let mut at = start;
        loop {
            let next = out
                .get_mut(&at)
                .and_then(Vec::pop)
                .ok_or_else(|| "Boolean の出力輪郭を閉じられません。".to_owned())?;
            used += 1;
            if used > total {
                return Err("Boolean の出力輪郭を閉じられません。".into());
            }
            if next == start {
                break;
            }
            ring.push(next);
            at = next;
        }
        linked.push(ring);
    }
    *rings = linked;
    Ok(())
}

fn audit(
    rings: &[Ring],
    canonical: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<BoundaryReport, String> {
    limit(rings.iter().map(Vec::len))?;
    let mut edges = Vec::new();
    for (r, ring) in rings.iter().enumerate() {
        check_cancel(cancel)?;
        if ring
            .iter()
            .flatten()
            .any(|v| v.unsigned_abs() > MAX_GRID as u64)
        {
            return Err("輪郭の座標が格子範囲を超えています。".into());
        }
        if ring.len() < 3 || ring_area2(ring) == 0 {
            return Err("輪郭の面積がゼロ、または自己交差しています。".into());
        }
        for (i, (a, b)) in ring_edges(ring).enumerate() {
            if a == b {
                return Err("輪郭に退化した辺または範囲外の座標があります。".into());
            }
            edges.push((r, i, a, b));
        }
    }
    let mut point_contact = false;
    for (k, &(r, i, a, b)) in edges.iter().enumerate() {
        check_cancel(cancel)?;
        for &(s, j, c, d) in &edges[k + 1..] {
            let adjacent = r == s && (i + 1 == j || (i == 0 && j + 1 == rings[r].len()));
            match contact(a, b, c, d) {
                Contact::None if !adjacent => {}
                Contact::Endpoint if adjacent => {}
                Contact::Endpoint if r != s => point_contact = true,
                _ => return Err("輪郭に交差・重複・T接続または自己接触があります。".into()),
            }
        }
    }
    // At a shared endpoint, segment checks alone cannot distinguish a
    // tangency from two rings crossing through that endpoint. Classify each
    // edge midpoint against every other ring exactly. With crossings and
    // coincident edges already excluded, each ring must be wholly nested or
    // wholly outside the other.
    for (i, ring) in rings.iter().enumerate() {
        let mut depth = 0usize;
        for (j, other) in rings.iter().enumerate() {
            if i == j {
                continue;
            }
            check_cancel(cancel)?;
            let mut inside = false;
            let mut outside = false;
            for (a, b) in ring_edges(ring) {
                let midpoint = [
                    i128::from(a[0]) + i128::from(b[0]),
                    i128::from(a[1]) + i128::from(b[1]),
                ];
                match winding_scaled(other, midpoint, 2) {
                    Some(0) => outside = true,
                    Some(_) => inside = true,
                    None => return Err("輪郭の境界が重複しています。".into()),
                }
                if inside && outside {
                    return Err("輪郭が共有頂点を通じて交差しています。".into());
                }
            }
            if inside {
                depth += 1;
            }
        }
        if canonical && (ring_area2(ring) > 0) != depth.is_multiple_of(2) {
            return Err("外周・穴の向きと包含階層が一致しません。".into());
        }
    }
    Ok(BoundaryReport { point_contact })
}

// Exact rational point p / den, for integer queries and triangle centroids.
// None means on the boundary.
fn winding_scaled(ring: &[IPoint], p: [i128; 2], den: i128) -> Option<i32> {
    let mut winding = 0i32;
    for (a, b) in ring_edges(ring) {
        let [ax, ay] = a.map(i128::from);
        let [bx, by] = b.map(i128::from);
        let cross = (bx - ax) * (p[1] - ay * den) - (by - ay) * (p[0] - ax * den);
        if cross == 0
            && ax.min(bx) * den <= p[0]
            && p[0] <= ax.max(bx) * den
            && ay.min(by) * den <= p[1]
            && p[1] <= ay.max(by) * den
        {
            return None;
        }
        if ay * den <= p[1] && p[1] < by * den && cross > 0 {
            winding += 1;
        } else if by * den <= p[1] && p[1] < ay * den && cross < 0 {
            winding -= 1;
        }
    }
    Some(winding)
}

fn locate_scaled(rings: &[Ring], p: [i128; 2], den: i128) -> Location {
    let mut winding = 0i32;
    for ring in rings {
        let Some(w) = winding_scaled(ring, p, den) else {
            return Location::Boundary;
        };
        winding += w;
    }
    if winding == 0 {
        Location::Outside
    } else {
        Location::Inside
    }
}

/// Orthonormal right-handed frame for explicit projection to a chosen plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaneFrame {
    origin: Point3,
    x: Point3,
    y: Point3,
    normal: Point3,
}

fn dot(a: Point3, b: Point3) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}

fn cross(a: Point3, b: Point3) -> Point3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(p: Point3) -> Result<Point3, String> {
    let length = p[0].hypot(p[1]).hypot(p[2]);
    if !length.is_finite() || length == 0.0 {
        return Err("平面の軸が不正です。".into());
    }
    Ok(p.map(|v| v / length))
}

impl PlaneFrame {
    /// x_hint and y_hint define a plane; parallel or nearly parallel axes fail.
    pub fn new(origin: Point3, x_hint: Point3, y_hint: Point3) -> Result<Self, String> {
        if origin.iter().any(|v| !v.is_finite()) {
            return Err("平面原点が不正です。".into());
        }
        let x = unit(x_hint)?;
        let y_hint = unit(y_hint)?;
        let n = cross(x, y_hint);
        if n[0].hypot(n[1]).hypot(n[2]) <= 1.0e-12 {
            return Err("平面の軸が平行です。".into());
        }
        let normal = unit(n)?;
        let y = unit(cross(normal, x))?;
        Ok(Self {
            origin,
            x,
            y,
            normal,
        })
    }

    /// Project only if the perpendicular distance is within caller tolerance.
    /// Use the same frame for every operand; binary64 projection is rounded.
    pub fn project(self, p: Point3, tolerance: f64) -> Result<Point2, String> {
        if !tolerance.is_finite() || tolerance < 0.0 || p.iter().any(|v| !v.is_finite()) {
            return Err("投影点または許容誤差が不正です。".into());
        }
        let local = std::array::from_fn(|i| p[i] - self.origin[i]);
        let distance = dot(local, self.normal);
        let xy = [dot(local, self.x), dot(local, self.y)];
        if !distance.is_finite() || distance.abs() > tolerance || xy.iter().any(|v| !v.is_finite())
        {
            return Err("点が平面の許容誤差を超えています。".into());
        }
        Ok(xy)
    }

    pub fn lift(self, p: Point2) -> Result<Point3, String> {
        let result = std::array::from_fn(|i| self.origin[i] + p[0] * self.x[i] + p[1] * self.y[i]);
        if result.iter().any(|v| !v.is_finite()) {
            return Err("平面からの復元座標が不正です。".into());
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests;
