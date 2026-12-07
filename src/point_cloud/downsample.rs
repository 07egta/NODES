//! Deterministic CPU point-cloud reduction with source-index provenance.
//! SPDX-License-Identifier: MIT OR Apache-2.0
use super::{MAX_POINTS, Point, check, distance2, tick};
use std::cmp::Ordering;
use std::collections::BTreeMap;

type Key = [i64; 3];

/// A voxel centroid and its nearest original point (not an averaged attribute).
/// Use source_index to select colors, normals, or other parallel attributes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoxelSample {
    pub centroid: Point,
    pub source_index: usize,
    pub source_count: usize,
}

struct Cell {
    anchor: Point,
    sum: Point,
    correction: Point,
    count: usize,
    index: usize,
}

impl Cell {
    fn new(point: Point, index: usize) -> Self {
        Self {
            anchor: point,
            sum: [0.; 3],
            correction: [0.; 3],
            count: 0,
            index,
        }
    }

    fn add(&mut self, point: Point) {
        // Neumaier summation in a local frame avoids losing small variations
        // when many points have a large world-coordinate offset.
        for (axis, value) in point.into_iter().enumerate() {
            let delta = value - self.anchor[axis];
            let sum = self.sum[axis];
            let next = sum + delta;
            self.correction[axis] += if sum.abs() >= delta.abs() {
                (sum - next) + delta
            } else {
                (delta - next) + sum
            };
            self.sum[axis] = next;
        }
        self.count += 1;
    }

    fn centroid(&self) -> Point {
        std::array::from_fn(|axis| {
            self.anchor[axis] + (self.sum[axis] + self.correction[axis]) / self.count as f64
        })
    }
}

fn cell_key(point: Point, size: f64) -> Result<Key, String> {
    let q = point.map(|v| (v / size).floor());
    // Beyond this conservative bound, adjacent grid boundaries cannot be
    // distinguished reliably in f64. Reject rather than silently alias cells.
    if q.iter().any(|v| v.abs() >= 4_503_599_627_370_496.) {
        return Err("ボクセル添字が精度上限を超えています。".into());
    }
    Ok(q.map(|v| v as i64))
}

fn cells(
    points: &[Point],
    size: f64,
    stop: &dyn Fn() -> bool,
) -> Result<BTreeMap<Key, Cell>, String> {
    if points.len() > MAX_POINTS || !size.is_finite() || !(1e-9..=1e9).contains(&size) {
        return Err("点群の点数またはボクセル寸法が不正です。".into());
    }
    tick(0, stop)?;
    let mut result = BTreeMap::new();
    for (i, &point) in points.iter().enumerate() {
        tick(i, stop)?;
        check(point)?;
        result
            .entry(cell_key(point, size)?)
            .or_insert_with(|| Cell::new(point, i))
            .add(point);
    }
    Ok(result)
}

pub(super) fn centroid_points(
    points: &[Point],
    size: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Point>, String> {
    let mut result = Vec::new();
    let cells = cells(points, size, stop)?;
    result.reserve(cells.len());
    for (i, cell) in cells.into_values().enumerate() {
        tick(i, stop)?;
        result.push(cell.centroid());
    }
    tick(0, stop)?;
    Ok(result)
}

fn point_cmp(a: Point, b: Point) -> Ordering {
    a[0].total_cmp(&b[0])
        .then(a[1].total_cmp(&b[1]))
        .then(a[2].total_cmp(&b[2]))
}

/// One sample per occupied world-origin voxel, in lexicographic cell order.
/// Cells use floor(coordinate / size), including negative coordinates.
/// The representative minimizes distance to the computed voxel centroid;
/// ties use lexicographic position, then the lowest original index.
/// Identical ordered inputs produce identical results; reordering input can
/// change floating-point rounding of centroids and indices of duplicate points.
pub fn voxel_representatives(
    points: &[Point],
    size: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<VoxelSample>, String> {
    let mut cells = cells(points, size, stop)?;
    for (i, &point) in points.iter().enumerate() {
        tick(i, stop)?;
        let cell = cells
            .get_mut(&cell_key(point, size)?)
            .ok_or("点群ボクセルの対応がありません。")?;
        let center = cell.centroid();
        let best = points[cell.index];
        let order = distance2(point, center)
            .total_cmp(&distance2(best, center))
            .then(point_cmp(point, best))
            .then(i.cmp(&cell.index));
        if order.is_lt() {
            cell.index = i;
        }
    }
    let mut result = Vec::with_capacity(cells.len());
    for (i, cell) in cells.into_values().enumerate() {
        tick(i, stop)?;
        result.push(VoxelSample {
            centroid: cell.centroid(),
            source_index: cell.index,
            source_count: cell.count,
        });
    }
    tick(0, stop)?;
    Ok(result)
}

// Interleave 21 bits per axis into a 63-bit Morton key.
fn spread_bits(mut x: u64) -> u64 {
    x = (x | (x << 32)) & 0x001f_0000_0000_ffff;
    x = (x | (x << 16)) & 0x001f_0000_ff00_00ff;
    x = (x | (x << 8)) & 0x100f_00f0_0f00_f00f;
    x = (x | (x << 4)) & 0x10c3_0c30_c30c_30c3;
    (x | (x << 2)) & 0x1249_2492_4924_9249
}

fn morton(point: Point, lo: Point, hi: Point) -> u64 {
    let q: [u64; 3] = std::array::from_fn(|axis| {
        let extent = hi[axis] - lo[axis];
        if extent == 0. {
            0
        } else {
            (((point[axis] - lo[axis]) / extent) * 2_097_151.).floor() as u64
        }
    });
    spread_bits(q[0]) | (spread_bits(q[1]) << 1) | (spread_bits(q[2]) << 2)
}

/// Select min(target, points.len()) distinct original indices using equal-rank
/// strata in normalized Morton order. Zero selects none; a request at or above
/// the input count returns all original indices in input order. This is a
/// spatially ordered, density-proportional sample, not a uniform-area sample or
/// a guarantee of covering every sparse feature. No RNG or new geometry.
/// Source-index tie breaking matters only for exactly equal positions.
/// Cancellation is checked around the bounded (at most MAX_POINTS) sort.
pub fn sample_count(
    points: &[Point],
    target: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<usize>, String> {
    if points.len() > MAX_POINTS {
        return Err("点群の点数が上限を超えています。".into());
    }
    tick(0, stop)?;
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for (i, &point) in points.iter().enumerate() {
        tick(i, stop)?;
        check(point)?;
        for (axis, value) in point.into_iter().enumerate() {
            lo[axis] = lo[axis].min(value);
            hi[axis] = hi[axis].max(value);
        }
    }
    tick(0, stop)?;
    let count = target.min(points.len());
    if count == 0 {
        return Ok(Vec::new());
    }
    if count == points.len() {
        let mut result = Vec::with_capacity(count);
        for i in 0..count {
            tick(i, stop)?;
            result.push(i);
        }
        return Ok(result);
    }

    let mut order = Vec::with_capacity(points.len());
    for (i, &point) in points.iter().enumerate() {
        tick(i, stop)?;
        order.push((morton(point, lo, hi), i));
    }
    tick(0, stop)?;
    order.sort_unstable_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| point_cmp(points[a.1], points[b.1]))
            .then(a.1.cmp(&b.1))
    });
    tick(0, stop)?;
    let mut result = Vec::with_capacity(count);
    for i in 0..count {
        tick(i, stop)?;
        // Midpoint of each equal-rank stratum; u64 also works on 32-bit hosts.
        let rank = ((2 * i as u64 + 1) * points.len() as u64 / (2 * count as u64)) as usize;
        result.push(order[rank].1);
    }
    tick(0, stop)?;
    Ok(result)
}
