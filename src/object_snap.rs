//! View-independent, f64 object snap queries. No renderer or editing dependency.
//! Screen coordinates and the aperture are in logical UI points, not framebuffer pixels.

use std::collections::BTreeSet;

pub type Point3 = [f64; 3];
pub type Point2 = [f64; 2];

const MIN_PERSPECTIVE_W: f64 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SnapKind {
    Endpoint,
    Vertex,
    Intersection,
    Midpoint,
    Center,
    Perpendicular,
    Tangent,
    Near,
    Edge,
    Face,
    Grid,
}

impl SnapKind {
    pub const ALL: [Self; 11] = [
        Self::Endpoint,
        Self::Vertex,
        Self::Intersection,
        Self::Midpoint,
        Self::Center,
        Self::Perpendicular,
        Self::Tangent,
        Self::Near,
        Self::Edge,
        Self::Face,
        Self::Grid,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Endpoint => "端点",
            Self::Vertex => "点・頂点",
            Self::Intersection => "交点",
            Self::Midpoint => "中点",
            Self::Center => "中心",
            Self::Perpendicular => "垂足",
            Self::Tangent => "接線",
            Self::Near => "近接点",
            Self::Edge => "辺",
            Self::Face => "面",
            Self::Grid => "グリッド",
        }
    }

    fn bias(self) -> f64 {
        match self {
            Self::Endpoint | Self::Vertex | Self::Intersection => 0.0,
            Self::Midpoint | Self::Center => 0.75,
            Self::Perpendicular | Self::Tangent => 1.5,
            Self::Near | Self::Edge => 4.0,
            Self::Face => 6.0,
            Self::Grid => 7.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SnapSettings {
    pub enabled: bool,
    pub modes: [bool; 11],
    pub aperture: f64,
    /// World units (NODES: mm), independent of zoom and DPI.
    pub tolerance: f64,
}

impl Default for SnapSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            modes: [true; 11],
            aperture: 10.0,
            tolerance: 1e-6,
        }
    }
}

impl SnapSettings {
    pub fn mode(&self, kind: SnapKind) -> bool {
        self.modes[kind as usize]
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SnapView {
    pub target: Point3,
    pub right: Point3,
    pub up: Point3,
    /// Unit vector towards the camera.
    pub eye: Point3,
    pub center: Point2,
    pub scale: f64,
    /// Eye-to-target distance for perspective; None for parallel projection.
    pub perspective: Option<f64>,
}

#[derive(Clone, Copy)]
struct Projected {
    screen: Point2,
    depth: f64,
    w: f64,
}

impl SnapView {
    fn valid(self) -> bool {
        self.scale.is_finite()
            && self.scale > 0.0
            && finite(self.target)
            && finite(self.right)
            && finite(self.up)
            && finite(self.eye)
            && finite(self.center)
            && self.perspective.is_none_or(|d| d.is_finite() && d > 0.0)
            && [self.right, self.up, self.eye]
                .iter()
                .all(|v| (dot(*v, *v) - 1.0).abs() < 1e-6)
            && dot(self.right, self.up).abs() < 1e-6
            && dot(self.right, self.eye).abs() < 1e-6
            && dot(self.up, self.eye).abs() < 1e-6
    }

    fn projected(self, p: Point3) -> Option<Projected> {
        if !finite(p) {
            return None;
        }
        let q = sub(p, self.target);
        let depth = dot(q, self.eye);
        let w = self.perspective.map_or(1.0, |d| (d - depth) / d);
        // The viewport clamps projection near the eye. That distorted area
        // cannot provide an unambiguous inverse; deliberately do not snap there.
        if !w.is_finite() || w <= MIN_PERSPECTIVE_W {
            return None;
        }
        let screen = [
            self.center[0] + self.scale * dot(q, self.right) / w,
            self.center[1] - self.scale * dot(q, self.up) / w,
        ];
        (finite(screen) && depth.is_finite()).then_some(Projected { screen, depth, w })
    }

    pub fn project(self, p: Point3) -> Option<Point2> {
        self.projected(p).map(|p| p.screen)
    }

    fn ray(self, cursor: Point2) -> (Point3, Point3) {
        let xy = add(
            mul(self.right, (cursor[0] - self.center[0]) / self.scale),
            mul(self.up, (self.center[1] - cursor[1]) / self.scale),
        );
        if let Some(d) = self.perspective {
            let eye = mul(self.eye, d);
            (add(self.target, eye), sub(xy, eye))
        } else {
            (add(self.target, xy), mul(self.eye, -1.0))
        }
    }
}

/// Circle data must be explicit; sampled polygons are not silently fitted to circles.
#[derive(Clone, Copy, Debug)]
pub enum SnapGeometry {
    Point {
        position: Point3,
        kind: SnapKind,
    },
    /// Straight segment. Endpoint and midpoint flags identify real features,
    /// not tessellation vertices along a sampled curve.
    Segment {
        a: Point3,
        b: Point3,
        endpoints: bool,
        midpoint: bool,
    },
    Triangle([Point3; 3]),
    /// A rendering approximation, not a topological CAD edge or exact face.
    PreviewTriangle([Point3; 3]),
    /// A display chord of a nonlinear exact curve; near hint only.
    PreviewSegment {
        a: Point3,
        b: Point3,
    },
    Circle {
        center: Point3,
        normal: Point3,
        radius: f64,
    },
    /// A certified subset of an analytic circle. Sweep is signed radians.
    CircularArc {
        center: Point3,
        normal: Point3,
        radius: f64,
        start_direction: Point3,
        sweep: f64,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct SnapPrimitive {
    pub owner: u64,
    pub geometry: SnapGeometry,
}

#[derive(Clone, Copy, Debug)]
pub struct SnapHit {
    pub kind: SnapKind,
    pub owner: Option<u64>,
    pub position: Point3,
    pub screen: Point2,
    pub distance: f64,
    /// True for tessellated CAD surfaces and display-only curve chords.
    pub approximate: bool,
    depth: f64,
    mesh: bool,
}

impl SnapHit {
    fn order(&self, other: &Self) -> std::cmp::Ordering {
        (self.distance + self.kind.bias())
            .total_cmp(&(other.distance + other.kind.bias()))
            .then_with(|| self.kind.cmp(&other.kind))
            .then_with(|| self.approximate.cmp(&other.approximate))
            .then_with(|| other.depth.total_cmp(&self.depth))
            .then_with(|| self.owner.cmp(&other.owner))
            .then_with(|| {
                self.position
                    .into_iter()
                    .zip(other.position)
                    .map(|(a, b)| a.total_cmp(&b))
                    .find(|o| !o.is_eq())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| self.mesh.cmp(&other.mesh))
    }
}

impl PartialEq for SnapHit {
    fn eq(&self, other: &Self) -> bool {
        self.order(other).is_eq()
    }
}
impl Eq for SnapHit {}
impl PartialOrd for SnapHit {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for SnapHit {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.order(other)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridSnap {
    pub origin: Point3,
    pub step: f64,
    /// Optional XY world bounds of the visible grid, inclusive.
    pub extent: Option<[Point2; 2]>,
}

#[derive(Clone, Copy)]
struct Aabb {
    lo: Point3,
    hi: Point3,
}

impl Aabb {
    fn from_points(points: &[Point3]) -> Option<Self> {
        let first = *points.first()?;
        if !points.iter().all(|p| finite(*p)) {
            return None;
        }
        let mut b = Self {
            lo: first,
            hi: first,
        };
        for p in points {
            b = b.union(Self { lo: *p, hi: *p });
        }
        Some(b)
    }

    fn union(self, rhs: Self) -> Self {
        Self {
            lo: std::array::from_fn(|i| self.lo[i].min(rhs.lo[i])),
            hi: std::array::from_fn(|i| self.hi[i].max(rhs.hi[i])),
        }
    }

    fn center(self, i: usize) -> f64 {
        self.lo[i] * 0.5 + self.hi[i] * 0.5
    }

    fn overlaps(self, view: SnapView, cursor: Point2, aperture: f64) -> bool {
        // Perspective projection is linear-fractional over a box entirely in
        // front of the near plane, so extrema occur at corners. A box crossing
        // the near plane is conservatively traversed instead of culled.
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        for mask in 0..8 {
            let p = std::array::from_fn(|i| {
                if mask & (1 << i) == 0 {
                    self.lo[i]
                } else {
                    self.hi[i]
                }
            });
            let Some(q) = view.project(p) else {
                return true;
            };
            for i in 0..2 {
                low[i] = low[i].min(q[i]);
                high[i] = high[i].max(q[i]);
            }
        }
        (0..2).all(|i| cursor[i] + aperture >= low[i] && cursor[i] - aperture <= high[i])
    }
}

impl SnapGeometry {
    // Canonical secondary BVH key: the visibility work budget must not
    // depend on insertion order when many primitives share a center/owner.
    fn stable_key(self) -> (u8, [f64; 12]) {
        let mut data = [0.0; 12];
        let tag = match self {
            Self::Point { position, kind } => {
                data[..3].copy_from_slice(&position);
                data[3] = kind as u8 as f64;
                0
            }
            Self::Segment {
                a,
                b,
                endpoints,
                midpoint,
            } => {
                data[..3].copy_from_slice(&a);
                data[3..6].copy_from_slice(&b);
                data[6] = u8::from(endpoints) as f64;
                data[7] = u8::from(midpoint) as f64;
                1
            }
            Self::Triangle(p) | Self::PreviewTriangle(p) => {
                for (dst, src) in data.as_chunks_mut::<3>().0.iter_mut().zip(p) {
                    dst.copy_from_slice(&src);
                }
                if matches!(self, Self::Triangle(_)) {
                    2
                } else {
                    3
                }
            }
            Self::PreviewSegment { a, b } => {
                data[..3].copy_from_slice(&a);
                data[3..6].copy_from_slice(&b);
                4
            }
            Self::Circle {
                center,
                normal,
                radius,
            } => {
                data[..3].copy_from_slice(&center);
                data[3..6].copy_from_slice(&normal);
                data[6] = radius;
                5
            }
            Self::CircularArc {
                center,
                normal,
                radius,
                start_direction,
                sweep,
            } => {
                data[..3].copy_from_slice(&center);
                data[3..6].copy_from_slice(&normal);
                data[6..9].copy_from_slice(&start_direction);
                data[9] = radius;
                data[10] = sweep;
                6
            }
        };
        (tag, data)
    }

    fn bounds(self) -> Option<Aabb> {
        match self {
            Self::Point { position, .. } => Aabb::from_points(&[position]),
            Self::Segment { a, b, .. } | Self::PreviewSegment { a, b } => {
                Aabb::from_points(&[a, b])
            }
            Self::Triangle(p) | Self::PreviewTriangle(p) => Aabb::from_points(&p),
            circle => {
                let c = Circle::from_geometry(circle)?;
                Aabb::from_points(&[sub(c.center, [c.radius; 3]), add(c.center, [c.radius; 3])])
            }
        }
    }
}

struct Entry {
    primitive: SnapPrimitive,
    bounds: Aabb,
}

impl Entry {
    fn stable_order(&self, other: &Self) -> std::cmp::Ordering {
        self.primitive
            .owner
            .cmp(&other.primitive.owner)
            .then_with(|| {
                let (a_tag, a) = self.primitive.geometry.stable_key();
                let (b_tag, b) = other.primitive.geometry.stable_key();
                a_tag.cmp(&b_tag).then_with(|| {
                    a.into_iter()
                        .zip(b)
                        .map(|(a, b)| a.total_cmp(&b))
                        .find(|o| !o.is_eq())
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
            })
    }
}

enum Bvh {
    Leaf {
        bounds: Aabb,
        start: usize,
        end: usize,
    },
    Branch {
        bounds: Aabb,
        left: Box<Bvh>,
        right: Box<Bvh>,
    },
}

impl Bvh {
    fn build(entries: &mut [Entry], start: usize) -> Self {
        let bounds = entries
            .iter()
            .skip(1)
            .fold(entries[0].bounds, |b, e| b.union(e.bounds));
        if entries.len() <= 12 {
            entries.sort_unstable_by(Entry::stable_order);
            return Self::Leaf {
                bounds,
                start,
                end: start + entries.len(),
            };
        }
        let axis = (0..3)
            .max_by(|&a, &b| {
                (bounds.hi[a] - bounds.lo[a]).total_cmp(&(bounds.hi[b] - bounds.lo[b]))
            })
            .unwrap_or(0);
        let mid = entries.len() / 2;
        entries.select_nth_unstable_by(mid, |a, b| {
            a.bounds
                .center(axis)
                .total_cmp(&b.bounds.center(axis))
                .then_with(|| a.stable_order(b))
        });
        let (left, right) = entries.split_at_mut(mid);
        Self::Branch {
            bounds,
            left: Box::new(Self::build(left, start)),
            right: Box::new(Self::build(right, start + mid)),
        }
    }

    fn query<'a>(
        &self,
        entries: &'a [Entry],
        view: SnapView,
        cursor: Point2,
        aperture: f64,
        out: &mut Vec<&'a SnapPrimitive>,
    ) {
        match self {
            Self::Leaf { bounds, start, end } => {
                if bounds.overlaps(view, cursor, aperture) {
                    out.extend(
                        entries[*start..*end]
                            .iter()
                            .filter(|e| e.bounds.overlaps(view, cursor, aperture))
                            .map(|e| &e.primitive),
                    );
                }
            }
            Self::Branch {
                bounds,
                left,
                right,
            } => {
                if bounds.overlaps(view, cursor, aperture) {
                    left.query(entries, view, cursor, aperture, out);
                    right.query(entries, view, cursor, aperture, out);
                }
            }
        }
    }
}

/// World-space BVH reused across camera moves and pointer events.
#[derive(Default)]
pub struct SnapIndex {
    entries: Vec<Entry>,
    root: Option<Bvh>,
}

impl SnapIndex {
    pub fn new(primitives: impl IntoIterator<Item = SnapPrimitive>) -> Self {
        let mut entries: Vec<_> = primitives
            .into_iter()
            .filter_map(|primitive| {
                Some(Entry {
                    bounds: primitive.geometry.bounds()?,
                    primitive,
                })
            })
            .collect();
        let root = (!entries.is_empty()).then(|| Bvh::build(&mut entries, 0));
        Self { entries, root }
    }

    pub fn query(
        &self,
        view: SnapView,
        settings: &SnapSettings,
        cursor: Point2,
        reference: Option<Point3>,
        grid: Option<GridSnap>,
    ) -> Option<SnapHit> {
        self.query_with_grid_candidates(view, settings, cursor, reference, grid, &[])
    }

    /// Rank precomputed work-plane lattice points with the same aperture,
    /// priority and occlusion rules as the legacy XY grid and object features.
    pub fn query_with_grid_candidates(
        &self,
        view: SnapView,
        settings: &SnapSettings,
        cursor: Point2,
        reference: Option<Point3>,
        grid: Option<GridSnap>,
        grid_points: &[Point3],
    ) -> Option<SnapHit> {
        if !settings.enabled
            || !view.valid()
            || !finite(cursor)
            || !settings.aperture.is_finite()
            || settings.aperture <= 0.0
            || !settings.tolerance.is_finite()
            || settings.tolerance < 0.0
        {
            return None;
        }
        let aperture = settings.aperture.min(100.0);
        let mut local = Vec::new();
        if let Some(root) = &self.root {
            root.query(&self.entries, view, cursor, aperture, &mut local);
        }
        let mut candidates = Candidates {
            view,
            settings,
            cursor,
            aperture,
            hits: BTreeSet::new(),
        };
        let mut segments = Vec::new();
        let mut circles = Vec::new();
        let reference = reference.filter(|p| finite(*p));
        for primitive in &local {
            let owner = Some(primitive.owner);
            match primitive.geometry {
                SnapGeometry::Point { position, kind } => {
                    candidates.push(kind, owner, position, false)
                }
                SnapGeometry::Segment {
                    a,
                    b,
                    endpoints,
                    midpoint,
                } => {
                    if endpoints {
                        candidates.push(SnapKind::Endpoint, owner, a, false);
                        candidates.push(SnapKind::Endpoint, owner, b, false);
                    }
                    if midpoint {
                        candidates.push(SnapKind::Midpoint, owner, lerp(a, b, 0.5), false);
                    }
                    if let Some((p, distance)) = segment_near(view, cursor, a, b) {
                        candidates.push(SnapKind::Near, owner, p, false);
                        if distance <= aperture && settings.mode(SnapKind::Intersection) {
                            segments.push((distance, primitive.owner, a, b));
                        }
                    }
                    if let Some(p) = reference.and_then(|r| perpendicular(r, a, b)) {
                        candidates.push(SnapKind::Perpendicular, owner, p, false);
                    }
                }
                SnapGeometry::Triangle(p) => {
                    for v in p {
                        candidates.push(SnapKind::Vertex, owner, v, true);
                    }
                    for (a, b) in [(p[0], p[1]), (p[1], p[2]), (p[2], p[0])] {
                        if let Some((point, _)) = segment_near(view, cursor, a, b) {
                            candidates.push(SnapKind::Edge, owner, point, true);
                        }
                        candidates.push(SnapKind::Midpoint, owner, lerp(a, b, 0.5), true);
                        if let Some(point) = reference.and_then(|r| perpendicular(r, a, b)) {
                            candidates.push(SnapKind::Perpendicular, owner, point, true);
                        }
                    }
                    if let Some(point) = triangle_hit(view, cursor, p) {
                        candidates.push(SnapKind::Face, owner, point, true);
                    }
                }
                SnapGeometry::PreviewTriangle(p) => {
                    if let Some(point) = triangle_hit(view, cursor, p) {
                        candidates.push_approx(SnapKind::Face, owner, point, true);
                    }
                }
                SnapGeometry::PreviewSegment { a, b } => {
                    if let Some((point, _)) = segment_near(view, cursor, a, b) {
                        candidates.push_approx(SnapKind::Near, owner, point, false);
                    }
                }
                circle => {
                    if let Some(c) = Circle::from_geometry(circle) {
                        let near = if settings.mode(SnapKind::Near)
                            || settings.mode(SnapKind::Intersection)
                        {
                            c.near(view, cursor)
                        } else {
                            None
                        };
                        if settings.mode(SnapKind::Intersection)
                            && let Some(screen) = near.and_then(|p| view.project(p))
                        {
                            let distance = distance2(cursor, screen);
                            if distance <= aperture {
                                circles.push((distance, primitive.owner, c));
                            }
                        }
                        candidates.circle(c, owner, reference, near);
                    }
                }
            }
        }
        // Pair work is explicitly bounded, in deterministic closest-first order.
        // Skew segments must not be mistaken for a projected intersection.
        segments.sort_unstable_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| compare_points(a.2, b.2))
                .then_with(|| compare_points(a.3, b.3))
        });
        segments.dedup_by(|a, b| a.1 == b.1 && a.2 == b.2 && a.3 == b.3);
        segments.truncate(64);
        for (i, &(_, owner, a, b)) in segments.iter().enumerate() {
            for &(_, other, c, d) in &segments[i + 1..] {
                // Adjacent sampled segments of the same output are not a
                // crossing; an actual endpoint has its own feature candidate.
                if owner == other && (a == c || a == d || b == c || b == d) {
                    continue;
                }
                if let Some(p) = intersection(a, b, c, d, settings.tolerance) {
                    candidates.push(SnapKind::Intersection, Some(owner.min(other)), p, false);
                }
            }
        }
        // Exact circular features join the same bounded local intersection
        // search. Never promote intersections of nonlinear display chords.
        circles.sort_unstable_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| compare_points(a.2.center, b.2.center))
                .then_with(|| a.2.radius.total_cmp(&b.2.radius))
                .then_with(|| compare_points(a.2.normal, b.2.normal))
                .then_with(|| compare_points(a.2.start, b.2.start))
                .then_with(|| a.2.sweep.total_cmp(&b.2.sweep))
        });
        circles.truncate(32);
        for (i, &(_, owner, circle)) in circles.iter().enumerate() {
            for &(_, other, a, b) in &segments {
                for p in segment_circle(a, b, circle, settings.tolerance)
                    .into_iter()
                    .flatten()
                {
                    candidates.push(SnapKind::Intersection, Some(owner.min(other)), p, false);
                }
            }
            for &(_, other, rhs) in &circles[i + 1..] {
                for p in circle_circle(circle, rhs, settings.tolerance)
                    .into_iter()
                    .flatten()
                {
                    candidates.push(SnapKind::Intersection, Some(owner.min(other)), p, false);
                }
            }
        }
        if let Some(grid) = grid.filter(|g| finite(g.origin) && g.step.is_finite() && g.step > 0.0)
        {
            let (origin, dir) = view.ray(cursor);
            if dir[2].abs() > 1e-12 * dot(dir, dir).sqrt() {
                let t = (grid.origin[2] - origin[2]) / dir[2];
                if view.perspective.is_none() || t > 0.0 {
                    let p = add(origin, mul(dir, t));
                    let x = ((p[0] - grid.origin[0]) / grid.step).round();
                    let y = ((p[1] - grid.origin[1]) / grid.step).round();
                    for i in -1..=1 {
                        for j in -1..=1 {
                            let p = [
                                grid.origin[0] + (x + f64::from(i)) * grid.step,
                                grid.origin[1] + (y + f64::from(j)) * grid.step,
                                grid.origin[2],
                            ];
                            if grid.extent.is_none_or(|[lo, hi]| {
                                (0..2).all(|i| p[i] >= lo[i] && p[i] <= hi[i])
                            }) {
                                candidates.push(SnapKind::Grid, None, p, true);
                            }
                        }
                    }
                }
            }
        }
        for &point in grid_points.iter().take(9) {
            candidates.push(SnapKind::Grid, None, point, true);
        }
        // Standalone points/curves are overlays. If the occlusion work
        // budget is exhausted, fail closed for mesh-derived candidates.
        let mut remaining = 100_000_usize;
        candidates.hits.into_iter().find(|hit| {
            if !hit.mesh {
                return true;
            }
            !local.iter().any(|p| {
                if let SnapGeometry::Triangle(tri) | SnapGeometry::PreviewTriangle(tri) = p.geometry
                {
                    if remaining == 0 {
                        return true;
                    }
                    remaining -= 1;
                    triangle_hit(view, hit.screen, tri)
                        .and_then(|p| view.projected(p))
                        .is_some_and(|p| p.depth > hit.depth + settings.tolerance)
                } else {
                    false
                }
            })
        })
    }
}

struct Candidates<'a> {
    view: SnapView,
    settings: &'a SnapSettings,
    cursor: Point2,
    aperture: f64,
    hits: BTreeSet<SnapHit>,
}

impl Candidates<'_> {
    fn push(&mut self, kind: SnapKind, owner: Option<u64>, position: Point3, mesh: bool) {
        self.push_quality(kind, owner, position, mesh, false);
    }

    fn push_approx(&mut self, kind: SnapKind, owner: Option<u64>, position: Point3, mesh: bool) {
        self.push_quality(kind, owner, position, mesh, true);
    }

    fn push_quality(
        &mut self,
        kind: SnapKind,
        owner: Option<u64>,
        position: Point3,
        mesh: bool,
        approximate: bool,
    ) {
        if !self.settings.mode(kind) {
            return;
        }
        if let Some(p) = self.view.projected(position) {
            let distance = distance2(self.cursor, p.screen);
            if distance <= self.aperture {
                let hit = SnapHit {
                    kind,
                    owner,
                    position,
                    screen: p.screen,
                    distance,
                    approximate,
                    depth: p.depth,
                    mesh,
                };
                // A large coincident mesh must not allocate/sort millions of
                // candidates. The total order also collapses shared vertices.
                const MAX_HITS: usize = 64;
                if self.hits.len() < MAX_HITS || self.hits.last().is_some_and(|worst| hit < *worst)
                {
                    self.hits.insert(hit);
                    if self.hits.len() > MAX_HITS {
                        let _ = self.hits.pop_last();
                    }
                }
            }
        }
    }

    fn circle(
        &mut self,
        c: Circle,
        owner: Option<u64>,
        reference: Option<Point3>,
        near: Option<Point3>,
    ) {
        self.push(SnapKind::Center, owner, c.center, false);
        if c.sweep.abs() < std::f64::consts::TAU - 1e-10 {
            self.push(SnapKind::Endpoint, owner, c.point(0.0), false);
            self.push(SnapKind::Endpoint, owner, c.point(1.0), false);
            self.push(SnapKind::Midpoint, owner, c.point(0.5), false);
        }
        if let Some(p) = near {
            self.push(SnapKind::Near, owner, p, false);
        }
        if let Some(reference) = reference {
            for p in circle_tangents(
                c.center,
                c.normal,
                c.radius,
                reference,
                self.settings.tolerance,
            )
            .into_iter()
            .flatten()
            .filter(|p| c.contains(*p))
            {
                self.push(SnapKind::Tangent, owner, p, false);
            }
            let q = sub(reference, c.center);
            if let Some(radial) = unit(sub(q, mul(c.normal, dot(q, c.normal)))) {
                for sign in [-1.0, 1.0] {
                    let p = add(c.center, mul(radial, sign * c.radius));
                    if c.contains(p) {
                        self.push(SnapKind::Perpendicular, owner, p, false);
                    }
                }
            }
        }
    }
}

/// Validated orthonormal representation used only inside the snap engine.
#[derive(Clone, Copy)]
struct Circle {
    center: Point3,
    normal: Point3,
    radius: f64,
    start: Point3,
    sweep: f64,
}

impl Circle {
    fn from_geometry(g: SnapGeometry) -> Option<Self> {
        let (center, normal, radius, start, sweep) = match g {
            SnapGeometry::Circle {
                center,
                normal,
                radius,
            } => {
                let normal = unit(normal)?;
                let helper = if normal[0].abs() < 0.9 {
                    [1., 0., 0.]
                } else {
                    [0., 1., 0.]
                };
                let start = unit(sub(helper, mul(normal, dot(helper, normal))))?;
                (center, normal, radius, start, std::f64::consts::TAU)
            }
            SnapGeometry::CircularArc {
                center,
                normal,
                radius,
                start_direction,
                sweep,
            } => (center, unit(normal)?, radius, unit(start_direction)?, sweep),
            _ => return None,
        };
        if !finite(center)
            || !radius.is_finite()
            || radius <= 0.0
            || !sweep.is_finite()
            || sweep.abs() <= 0.0
            || sweep.abs() > std::f64::consts::TAU
            || dot(normal, start).abs() > 1e-9
        {
            return None;
        }
        let start = unit(sub(start, mul(normal, dot(normal, start))))?;
        Some(Self {
            center,
            normal,
            radius,
            start,
            sweep,
        })
    }

    fn point(self, t: f64) -> Point3 {
        let (sin, cos) = (self.sweep * t).sin_cos();
        add(
            self.center,
            mul(
                add(
                    mul(self.start, cos),
                    mul(cross(self.normal, self.start), sin),
                ),
                self.radius,
            ),
        )
    }

    fn contains(self, point: Point3) -> bool {
        use std::f64::consts::TAU;
        if self.sweep.abs() >= TAU - 1e-10 {
            return true;
        }
        let Some(r) = unit(sub(point, self.center)) else {
            return false;
        };
        let angle = dot(self.normal, cross(self.start, r)).atan2(dot(self.start, r));
        let angle = (angle * self.sweep.signum()).rem_euclid(TAU);
        angle <= self.sweep.abs() + 1e-10 || TAU - angle <= 1e-10
    }

    fn accepts(self, p: Point3, tolerance: f64) -> bool {
        if !finite(p) {
            return false;
        }
        let q = sub(p, self.center);
        dot(q, self.normal).abs() <= tolerance
            && (norm(q) - self.radius).abs() <= tolerance
            && self.contains(p)
    }

    fn near(self, view: SnapView, cursor: Point2) -> Option<Point3> {
        // Minimize projected distance, not the distance to a display chord.
        // Multiple local minima in perspective are independently refined.
        const N: usize = 32;
        let distance = |t| {
            view.project(self.point(t))
                .map_or(f64::INFINITY, |p| distance2(p, cursor))
        };
        let ds: [f64; N + 1] = std::array::from_fn(|i| distance(i as f64 / N as f64));
        let mut best = (f64::INFINITY, 0.0);
        for (i, &d) in ds.iter().enumerate() {
            let t = i as f64 / N as f64;
            if d < best.0 {
                best = (d, t);
            }
            let left = i.saturating_sub(1);
            let right = (i + 1).min(N);
            if !d.is_finite() || d > ds[left] || d > ds[right] || (d == ds[left] && d == ds[right])
            {
                continue;
            }
            let mut a = left as f64 / N as f64;
            let mut b = right as f64 / N as f64;
            for _ in 0..48 {
                let x = a + (b - a) / 3.0;
                let y = b - (b - a) / 3.0;
                if distance(x) < distance(y) {
                    b = y;
                } else {
                    a = x;
                }
            }
            let t = (a + b) * 0.5;
            let d = distance(t);
            if d < best.0 {
                best = (d, t);
            }
        }
        best.0.is_finite().then(|| self.point(best.1))
    }
}

fn finite<const N: usize>(p: [f64; N]) -> bool {
    p.iter().all(|v| v.is_finite())
}

fn add(a: Point3, b: Point3) -> Point3 {
    std::array::from_fn(|i| a[i] + b[i])
}

fn sub(a: Point3, b: Point3) -> Point3 {
    std::array::from_fn(|i| a[i] - b[i])
}

fn mul(a: Point3, s: f64) -> Point3 {
    a.map(|x| x * s)
}

fn dot(a: Point3, b: Point3) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn norm(a: Point3) -> f64 {
    a[0].hypot(a[1]).hypot(a[2])
}

fn unit(a: Point3) -> Option<Point3> {
    let l = norm(a);
    (l.is_finite() && l > 0.0).then(|| a.map(|x| x / l))
}

fn cross(a: Point3, b: Point3) -> Point3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn lerp(a: Point3, b: Point3, t: f64) -> Point3 {
    add(a, mul(sub(b, a), t))
}

fn distance2(a: Point2, b: Point2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn compare_points(a: Point3, b: Point3) -> std::cmp::Ordering {
    a.into_iter()
        .zip(b)
        .map(|(a, b)| a.total_cmp(&b))
        .find(|o| !o.is_eq())
        .unwrap_or(std::cmp::Ordering::Equal)
}

// Return a point on the original edge, just inside the valid perspective
// region. The renderer's clamped region is never an inverse-picking surface.
// This does not introduce a new topological endpoint or midpoint.
fn clip_near(
    view: SnapView,
    visible: Point3,
    projected: Projected,
    hidden: Point3,
) -> Option<Point3> {
    let distance = view.perspective?;
    let hidden_w = (distance - dot(sub(hidden, view.target), view.eye)) / distance;
    if !hidden_w.is_finite() || hidden_w > MIN_PERSPECTIVE_W {
        return None;
    }
    // A small inward margin keeps the recomputed projection strictly valid.
    // If the visible vertex is itself very near the boundary, stay between it
    // and the boundary rather than extending the segment.
    let cutoff = MIN_PERSPECTIVE_W + (projected.w - MIN_PERSPECTIVE_W).min(2e-8) * 0.5;
    let t = (projected.w - cutoff) / (projected.w - hidden_w);
    if !t.is_finite() || !(0.0..=1.0).contains(&t) {
        return None;
    }
    let point = lerp(visible, hidden, t);
    view.projected(point)?;
    Some(point)
}

fn segment_near(
    view: SnapView,
    cursor: Point2,
    mut a: Point3,
    mut b: Point3,
) -> Option<(Point3, f64)> {
    let (pa, pb) = match (view.projected(a), view.projected(b)) {
        (Some(pa), Some(pb)) => (pa, pb),
        (Some(pa), None) => {
            b = clip_near(view, a, pa, b)?;
            (pa, view.projected(b)?)
        }
        (None, Some(pb)) => {
            a = clip_near(view, b, pb, a)?;
            (view.projected(a)?, pb)
        }
        (None, None) => return None,
    };
    let d = [pb.screen[0] - pa.screen[0], pb.screen[1] - pa.screen[1]];
    let l2 = d[0] * d[0] + d[1] * d[1];
    if !l2.is_finite() || l2 <= 1e-20 {
        return None;
    }
    let s = (((cursor[0] - pa.screen[0]) * d[0] + (cursor[1] - pa.screen[1]) * d[1]) / l2)
        .clamp(0.0, 1.0);
    let t = (s / pb.w) / ((1.0 - s) / pa.w + s / pb.w);
    let p = lerp(a, b, t);
    Some((p, distance2(cursor, view.project(p)?)))
}

fn perpendicular(reference: Point3, a: Point3, b: Point3) -> Option<Point3> {
    let ab = sub(b, a);
    let u = unit(ab)?;
    let t = dot(sub(reference, a), u) / norm(ab);
    (0.0..=1.0).contains(&t).then(|| lerp(a, b, t))
}

fn intersection(a: Point3, b: Point3, c: Point3, d: Point3, tolerance: f64) -> Option<Point3> {
    let (ab, cd) = (sub(b, a), sub(d, c));
    let (u, v) = (unit(ab)?, unit(cd)?);
    let n = cross(u, v);
    let n2 = dot(n, n);
    if n2 <= 1e-24 {
        // Parallel/overlapping segments have no unique crossing.
        return None;
    }
    let delta = sub(c, a);
    let t = dot(cross(delta, v), n) / n2 / norm(ab);
    let s = dot(cross(delta, u), n) / n2 / norm(cd);
    if !(0.0..=1.0).contains(&t) || !(0.0..=1.0).contains(&s) {
        return None;
    }
    let (p, q) = (lerp(a, b, t), lerp(c, d, s));
    (norm(sub(p, q)) <= tolerance).then_some(p)
}

fn triangle_hit(view: SnapView, cursor: Point2, tri: [Point3; 3]) -> Option<Point3> {
    let projected = tri.map(|p| view.projected(p));
    if let [Some(a), Some(b), Some(c)] = projected {
        return projected_triangle_hit(cursor, tri, [a, b, c]);
    }
    // A triangle crossing the near boundary still has a visible portion.
    // Clip the original triangle to that half-space, preserving winding and
    // using at most four vertices. Reuse the existing perspective weights for
    // both face snapping and the occlusion query. No new snap features exist
    // on the synthetic clipping edge.
    let mut polygon = [[0.0; 3]; 4];
    let mut count = 0;
    for i in 0..3 {
        let j = (i + 1) % 3;
        if projected[i].is_some() {
            polygon[count] = tri[i];
            count += 1;
        }
        let crossing = match (projected[i], projected[j]) {
            (Some(a), None) => clip_near(view, tri[i], a, tri[j])?,
            (None, Some(b)) => clip_near(view, tri[j], b, tri[i])?,
            _ => continue,
        };
        polygon[count] = crossing;
        count += 1;
    }
    if count < 3 {
        return None;
    }
    for i in 1..count - 1 {
        let triangle = [polygon[0], polygon[i], polygon[i + 1]];
        let projected = [
            view.projected(triangle[0])?,
            view.projected(triangle[1])?,
            view.projected(triangle[2])?,
        ];
        if let Some(point) = projected_triangle_hit(cursor, triangle, projected) {
            return Some(point);
        }
    }
    None
}

fn projected_triangle_hit(
    cursor: Point2,
    tri: [Point3; 3],
    projected: [Projected; 3],
) -> Option<Point3> {
    let [a, b, c] = projected;
    let v = [b.screen[0] - a.screen[0], b.screen[1] - a.screen[1]];
    let w = [c.screen[0] - a.screen[0], c.screen[1] - a.screen[1]];
    let q = [cursor[0] - a.screen[0], cursor[1] - a.screen[1]];
    let det = v[0] * w[1] - v[1] * w[0];
    if !det.is_finite()
        || det.abs() <= 1e-12 * distance2(b.screen, a.screen) * distance2(c.screen, a.screen)
    {
        return None;
    }
    let s = (q[0] * w[1] - q[1] * w[0]) / det;
    let t = (v[0] * q[1] - v[1] * q[0]) / det;
    let r = 1.0 - s - t;
    if [r, s, t].iter().any(|x| !x.is_finite() || *x < -1e-10) {
        return None;
    }
    let weights = [r.max(0.0) / a.w, s.max(0.0) / b.w, t.max(0.0) / c.w];
    let sum = weights.iter().sum::<f64>();
    let p = add(
        tri[0],
        add(
            mul(sub(tri[1], tri[0]), weights[1] / sum),
            mul(sub(tri[2], tri[0]), weights[2] / sum),
        ),
    );
    finite(p).then_some(p)
}

fn half_chord(radius: f64, distance: f64, tolerance: f64) -> Option<f64> {
    if !distance.is_finite() || distance > radius + tolerance {
        return None;
    }
    let ratio = (distance / radius).clamp(-1.0, 1.0);
    Some(radius * ((1.0 - ratio) * (1.0 + ratio)).max(0.0).sqrt())
}

fn segment_circle(a: Point3, b: Point3, circle: Circle, tolerance: f64) -> [Option<Point3>; 2] {
    let ab = sub(b, a);
    let len = norm(ab);
    let Some(u) = unit(ab) else {
        return [None; 2];
    };
    let q = sub(a, circle.center);
    let h = dot(q, circle.normal);
    let slope = dot(u, circle.normal);
    let hit = |t: f64| {
        if !(0.0..=len).contains(&t) {
            return None;
        }
        let p = add(a, mul(u, t));
        circle.accepts(p, tolerance).then_some(p)
    };
    if slope.abs() > 1e-12 {
        return [hit(-h / slope), None];
    }
    if h.abs() > tolerance || dot(sub(b, circle.center), circle.normal).abs() > tolerance {
        return [None; 2];
    }
    let planar_u = sub(u, mul(circle.normal, slope));
    let speed = norm(planar_u);
    let Some(dir) = unit(planar_u) else {
        return [None; 2];
    };
    let planar_q = sub(q, mul(circle.normal, h));
    let along = dot(planar_q, dir);
    let dist = norm(sub(planar_q, mul(dir, along)));
    let Some(offset) = half_chord(circle.radius, dist, tolerance) else {
        return [None; 2];
    };
    [
        hit((-along - offset) / speed),
        hit((-along + offset) / speed),
    ]
}

fn circle_circle(a: Circle, b: Circle, tolerance: f64) -> [Option<Point3>; 2] {
    let delta = sub(b.center, a.center);
    let accept = |p: Point3| (a.accepts(p, tolerance) && b.accepts(p, tolerance)).then_some(p);
    let line = cross(a.normal, b.normal);
    let line_length = norm(line);
    if line_length <= 1e-10 {
        if dot(delta, a.normal).abs() > tolerance {
            return [None; 2];
        }
        let planar = sub(delta, mul(a.normal, dot(delta, a.normal)));
        let d = norm(planar);
        let Some(dir) = unit(planar) else {
            return [None; 2];
        };
        let scale = d.max(a.radius).max(b.radius);
        let (r, s, dd) = (a.radius / scale, b.radius / scale, d / scale);
        if dd == 0.0 {
            return [None; 2];
        }
        let x = scale * ((r - s) * (r + s) + dd * dd) / (2.0 * dd);
        let Some(h) = half_chord(a.radius, x.abs(), tolerance) else {
            return [None; 2];
        };
        let base = add(a.center, mul(dir, x));
        let off = mul(cross(a.normal, dir), h);
        return [accept(add(base, off)), accept(sub(base, off))];
    }
    // Non-parallel circle planes meet along a line. Work relative to a.center
    // to avoid cancellation from large absolute plane constants.
    let Some(dir) = unit(line) else {
        return [None; 2];
    };
    let transverse = cross(dir, a.normal);
    let denom = dot(transverse, b.normal);
    let offset = dot(delta, b.normal) / denom;
    let Some(h) = half_chord(a.radius, offset.abs(), tolerance) else {
        return [None; 2];
    };
    let base = add(a.center, mul(transverse, offset));
    let off = mul(dir, h);
    [accept(add(base, off)), accept(sub(base, off))]
}

fn circle_tangents(
    center: Point3,
    normal: Point3,
    radius: f64,
    reference: Point3,
    tolerance: f64,
) -> [Option<Point3>; 2] {
    let Some(n) = unit(normal) else {
        return [None; 2];
    };
    let q = sub(reference, center);
    let h = dot(q, n);
    if h.abs() > tolerance {
        return [None; 2];
    }
    let q = sub(q, mul(n, h));
    let d = norm(q);
    if !d.is_finite() || d < radius || d == 0.0 {
        return [None; 2];
    }
    let u = mul(q, 1.0 / d);
    let ratio = radius / d;
    let base = add(center, mul(u, radius * ratio));
    let off = mul(cross(n, u), radius * (1.0 - ratio * ratio).max(0.0).sqrt());
    [Some(add(base, off)), Some(sub(base, off))]
}

#[cfg(test)]
mod tests;
