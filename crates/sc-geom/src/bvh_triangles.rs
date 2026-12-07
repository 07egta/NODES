//! Triangle-specific BVH construction and queries. The generic median builder and pair
//! traversal remain unchanged for other callers.

use super::{Bvh, MeshIndex, Node, finite};
use crate::{Aabb3, Mesh, Vec3, compare::closest_on_triangle};

const BINS: usize = 8;
const TRI_LEAF: usize = 8;

/// Inline traversal stack. A deeper future tree can spill without losing items.
pub(super) struct QueryStack<T> {
    local: [T; 64],
    len: usize,
    spill: Vec<T>,
}

impl<T: Copy + Default> QueryStack<T> {
    pub(super) fn new(root: T) -> Self {
        let mut stack = Self { local: [T::default(); 64], len: 0, spill: Vec::new() };
        stack.push(root);
        stack
    }

    pub(super) fn push(&mut self, value: T) {
        if self.len < self.local.len() {
            self.local[self.len] = value;
            self.len += 1;
        } else {
            self.spill.push(value);
        }
    }

    pub(super) fn pop(&mut self) -> Option<T> {
        if let Some(value) = self.spill.pop() {
            return Some(value);
        }
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        Some(self.local[self.len])
    }

    pub(super) fn extend<const N: usize>(&mut self, values: [T; N]) {
        for value in values {
            self.push(value);
        }
    }
}

fn coord(p: Vec3, axis: usize) -> f64 {
    [p.x, p.y, p.z][axis]
}

fn valid(b: &Aabb3) -> bool {
    !b.is_empty() && finite(b)
}

fn area(b: &Aabb3) -> f64 {
    let s = b.size();
    s.x * s.y + s.x * s.z + s.y * s.z
}

#[derive(Clone, Copy, Default)]
struct Bin {
    bounds: Aabb3,
    count: usize,
}

impl Bin {
    fn add(&mut self, bounds: &Aabb3, count: usize) {
        self.bounds = self.bounds.union(bounds);
        self.count += count;
    }
}

/// Eight-bin surface-area heuristic along the widest centroid axis. Very uneven splits
/// are rejected; the caller also falls back to the median for extreme numeric ranges.
fn sah_partition(span: &mut [u32], boxes: &[Aabb3], centres: &[Vec3], axis: usize, lo: f64, extent: f64) -> Option<usize> {
    if !extent.is_finite() || extent <= 0.0 {
        return None;
    }
    let bin_of = |i: u32| {
        let x = (coord(centres[i as usize], axis) - lo) / extent;
        ((x * BINS as f64) as usize).min(BINS - 1)
    };
    let mut bins = [Bin::default(); BINS];
    for &i in span.iter() {
        bins[bin_of(i)].add(&boxes[i as usize], 1);
    }
    let mut suffix = [Bin::default(); BINS];
    let mut running = Bin::default();
    for i in (0..BINS).rev() {
        running.add(&bins[i].bounds, bins[i].count);
        suffix[i] = running;
    }
    let mut prefix = Bin::default();
    let mut best = f64::INFINITY;
    let mut split = None;
    let min_side = span.len() / 8;
    for i in 0..BINS - 1 {
        prefix.add(&bins[i].bounds, bins[i].count);
        let right = suffix[i + 1];
        if prefix.count < min_side || right.count < min_side {
            continue;
        }
        let cost = area(&prefix.bounds) * prefix.count as f64 + area(&right.bounds) * right.count as f64;
        if cost < best {
            best = cost;
            split = Some(i);
        }
    }
    let split = split?;
    let (mut left, mut right) = (0, span.len());
    while left < right {
        if bin_of(span[left]) <= split {
            left += 1;
        } else {
            right -= 1;
            span.swap(left, right);
        }
    }
    (left > 0 && left < span.len()).then_some(left)
}

impl Bvh {
    /// Cached centroids, larger leaves, bounded SAH and left-first node allocation.
    /// Only mesh triangles opt into this builder.
    pub(super) fn new_triangles(boxes: &[Aabb3]) -> Self {
        let mut order: Vec<u32> =
            boxes.iter().take(u32::MAX as usize).enumerate().filter(|(_, b)| valid(b)).map(|(i, _)| i as u32).collect();
        if order.is_empty() {
            return Self::default();
        }
        let centres: Vec<_> = boxes.iter().map(Aabb3::center).collect();
        let empty = Node { bounds: Aabb3::EMPTY, first: 0, count: 0 };
        let mut nodes = Vec::with_capacity((order.len() / 3).max(1));
        nodes.push(empty);
        let mut work = vec![(0usize, 0usize, order.len(), 0u32)];
        while let Some((ni, start, end, depth)) = work.pop() {
            let span = &mut order[start..end];
            let (mut bounds, mut cb) = (Aabb3::EMPTY, Aabb3::EMPTY);
            for &i in span.iter() {
                bounds = bounds.union(&boxes[i as usize]);
                cb.add(centres[i as usize]);
            }
            let s = cb.size();
            let axis = if s.x >= s.y && s.x >= s.z {
                0
            } else if s.y >= s.z {
                1
            } else {
                2
            };
            let extent = coord(s, axis);
            if span.len() <= TRI_LEAF || !(extent > 0.0) {
                nodes[ni] = Node { bounds, first: start as u32, count: span.len() as u32 };
                continue;
            }
            // Depth cap for SAH; remaining median splits are logarithmically bounded.
            let sah = if span.len() >= 64 && depth < 24 { sah_partition(span, boxes, &centres, axis, coord(cb.min, axis), extent) } else { None };
            let mid = if let Some(mid) = sah {
                mid
            } else {
                let mid = span.len() / 2;
                let key = |i: u32| coord(centres[i as usize], axis);
                span.select_nth_unstable_by(mid, |a, b| key(*a).total_cmp(&key(*b)).then_with(|| a.cmp(b)));
                mid
            };
            let left = nodes.len();
            nodes.extend([empty, empty]);
            nodes[ni] = Node { bounds, first: left as u32, count: 0 };
            work.push((left + 1, start + mid, end, depth + 1));
            work.push((left, start, start + mid, depth + 1));
        }
        nodes.shrink_to_fit();
        order.shrink_to_fit();
        Self { nodes, order }
    }

    /// Update leaves, then parents in reverse allocation order. Check membership
    /// before mutation: an item entering or leaving the valid set requires a rebuild.
    fn refit_boxes(&mut self, boxes: &[Aabb3]) -> bool {
        let count = boxes.iter().take(u32::MAX as usize).filter(|b| valid(b)).count();
        if count != self.order.len() || self.order.iter().any(|&i| !boxes.get(i as usize).is_some_and(valid)) {
            return false;
        }
        for i in (0..self.nodes.len()).rev() {
            let node = self.nodes[i];
            let first = node.first as usize;
            let bounds = if node.count > 0 {
                self.order[first..first + node.count as usize].iter().fold(Aabb3::EMPTY, |acc, &id| acc.union(&boxes[id as usize]))
            } else {
                self.nodes[first].bounds.union(&self.nodes[first + 1].bounds)
            };
            self.nodes[i].bounds = bounds;
        }
        true
    }

    fn allocated_bytes(&self) -> usize {
        self.nodes.capacity() * std::mem::size_of::<Node>() + self.order.capacity() * std::mem::size_of::<u32>()
    }

    fn nearest_point(&self, p: Vec3, mut distance: impl FnMut(u32) -> Option<f64>) -> Option<(f64, u32)> {
        if !p.is_finite() {
            return None;
        }
        let lower = |b: &Aabb3| (b.min - p).max(p - b.max).max(Vec3::ZERO).len();
        let root = lower(&self.nodes.first()?.bounds);
        let mut stack = QueryStack::new((0usize, root));
        let mut best: Option<(f64, u32)> = None;
        while let Some((i, bound)) = stack.pop() {
            if best.is_some_and(|(d, _)| bound > d) {
                continue;
            }
            let node = self.nodes[i];
            let first = node.first as usize;
            if node.count > 0 {
                for &id in &self.order[first..first + node.count as usize] {
                    if let Some(d) = distance(id)
                        && d.is_finite()
                        && best.is_none_or(|(bd, bi)| d < bd || (d == bd && id < bi))
                    {
                        best = Some((d, id));
                    }
                }
            } else {
                let a = lower(&self.nodes[first].bounds);
                let b = lower(&self.nodes[first + 1].bounds);
                let (near, far) = if a <= b { ((first, a), (first + 1, b)) } else { ((first + 1, b), (first, a)) };
                if best.is_none_or(|(d, _)| far.1 <= d) {
                    stack.push(far);
                }
                if best.is_none_or(|(d, _)| near.1 <= d) {
                    stack.push(near);
                }
            }
        }
        best
    }
}

fn raw_triangle_box(mesh: &Mesh, id: usize) -> Aabb3 {
    let Some(points) = mesh.triangles.get(id).and_then(|t| mesh.tri(t)) else { return Aabb3::EMPTY };
    if points.iter().any(|p| !p.is_finite()) {
        return Aabb3::EMPTY;
    }
    points.into_iter().collect()
}

fn pad(b: Aabb3) -> Aabb3 {
    if !valid(&b) {
        return b;
    }
    // Retain the existing relative padding for ray/box rounding, saturating at finite bounds.
    let scale = [b.min.x, b.min.y, b.min.z, b.max.x, b.max.y, b.max.z].iter().fold(1.0f64, |m, v| m.max(v.abs()));
    let e = scale * 1e-9;
    let delta = Vec3::new(e, e, e);
    let max = Vec3::new(f64::MAX, f64::MAX, f64::MAX);
    Aabb3 { min: (b.min - delta).max(-max), max: (b.max + delta).min(max) }
}

pub(super) fn triangle_boxes(mesh: &Mesh) -> Vec<Aabb3> {
    (0..mesh.triangles.len()).map(|i| pad(raw_triangle_box(mesh, i))).collect()
}

pub(super) fn segment_boxes(mesh: &Mesh) -> (Vec<(u32, u32)>, Vec<Aabb3>) {
    let mut segment_of = Vec::new();
    let mut boxes = Vec::new();
    for (ei, e) in mesh.edges.iter().enumerate() {
        let n = if e.len() == 1 { 1 } else { e.len().saturating_sub(1) };
        for si in 0..n {
            let (Some(a), Some(b)) = (e.get(si), e.get(si + 1).or(e.get(si))) else { continue };
            let mut bx = Aabb3::EMPTY;
            bx.add(*a);
            bx.add(*b);
            boxes.push(pad(bx));
            segment_of.push((ei as u32, si as u32));
        }
    }
    (segment_of, boxes)
}

fn triangle_distance(mesh: &Mesh, id: usize, p: Vec3) -> Option<f64> {
    let [a, b, c] = mesh.triangles.get(id).and_then(|t| mesh.tri(t))?;
    if ![a, b, c].iter().all(|v| v.is_finite()) {
        return None;
    }
    // Treat coincident/collinear triangles as the union of their segments.
    let cross = (b - a).cross(c - a);
    let d = if cross == Vec3::ZERO {
        p.dist_to_segment(a, b).min(p.dist_to_segment(b, c)).min(p.dist_to_segment(c, a))
    } else {
        closest_on_triangle(p, a, b, c).dist(p)
    };
    d.is_finite().then_some(d)
}

impl MeshIndex {
    /// Refresh after a mesh edit. Returns true if the triangle hierarchy was refitted
    /// in place, false if changed membership/count required a rebuild.
    /// Edge polylines are refreshed as well. For major deformations a fresh build
    /// can give a better partition.
    pub fn refit(&mut self, mesh: &Mesh) -> bool {
        let boxes = triangle_boxes(mesh);
        let reused = mesh.triangles.len() == self.triangle_count && self.triangles.refit_boxes(&boxes);
        if !reused {
            self.triangles = Bvh::new_triangles(&boxes);
            self.triangle_count = mesh.triangles.len();
        }
        let (segment_of, seg_boxes) = segment_boxes(mesh);
        if segment_of != self.segment_of || !self.segments.refit_boxes(&seg_boxes) {
            self.segments = Bvh::new(&seg_boxes);
            self.segment_of = segment_of;
        }
        reused
    }

    /// Nearest triangle to a finite point: (distance, original triangle index).
    /// Equal distances choose the lowest index. Query the indexed/refitted mesh;
    /// a differing triangle count falls back to a scan.
    pub fn nearest_triangle(&self, mesh: &Mesh, p: Vec3) -> Option<(f64, usize)> {
        if !p.is_finite() {
            return None;
        }
        if mesh.triangles.len() != self.triangle_count {
            return (0..mesh.triangles.len())
                .filter_map(|i| triangle_distance(mesh, i, p).map(|d| (d, i)))
                .min_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        }
        self.triangles.nearest_point(p, |i| triangle_distance(mesh, i as usize, p)).map(|(d, i)| (d, i as usize))
    }

    /// Original triangle indices whose unpadded AABBs overlap the given region.
    /// Broad phase, not exact triangle/box intersection. Results are unique and
    /// sorted by index, independent of partition or refit.
    pub fn triangles_in_bounds(&self, mesh: &Mesh, region: &Aabb3) -> Vec<usize> {
        if !valid(region) {
            return Vec::new();
        }
        let mut found = Vec::new();
        let mut item = |i| {
            if raw_triangle_box(mesh, i).meets(region) {
                found.push(i);
            }
        };
        if mesh.triangles.len() != self.triangle_count {
            for i in 0..mesh.triangles.len() {
                item(i);
            }
        } else {
            self.triangles.visit(|b| b.meets(region), |i| item(i as usize));
        }
        found.sort_unstable();
        found
    }

    /// Capacity in bytes of the triangle index alone (excludes input mesh,
    /// edge hierarchy and transient build/refit buffers).
    pub fn triangle_index_bytes(&self) -> usize {
        self.triangles.allocated_bytes()
    }
}
