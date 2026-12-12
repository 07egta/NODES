//! Bounded point-cloud preprocessing, independent of the graph representation.
//! SPDX-License-Identifier: MIT OR Apache-2.0
use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap};
use std::io::Write;

pub type Point = [f64; 3];
pub const MAX_POINTS: usize = 1_000_000;
const MAX_BYTES: usize = 128 * 1024 * 1024;
const MAX_VISITS: usize = 200_000_000;
const MAX_NEIGHBORS: usize = 128;

fn check(p: Point) -> Result<(), String> {
    if p.iter().all(|v| v.is_finite() && v.abs() <= 1e9) {
        Ok(())
    } else {
        Err("点群の座標が不正です。".into())
    }
}

fn tick(i: usize, stop: &dyn Fn() -> bool) -> Result<(), String> {
    if i.is_multiple_of(256) && stop() {
        return Err("点群処理を中断しました。".into());
    }
    Ok(())
}

/// Strict whitespace-delimited XYZ, with optional blank lines and # comments.
/// Coordinates are preserved; units are supplied by the caller.
pub fn parse_xyz(bytes: &[u8], stop: &dyn Fn() -> bool) -> Result<Vec<Point>, String> {
    if bytes.len() > MAX_BYTES {
        return Err("点群ファイルが128 MiBを超えています。".into());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "XYZはUTF-8で保存してください。")?;
    let mut result = Vec::new();
    for (i, line) in text.lines().enumerate() {
        tick(i, stop)?;
        let mut fields = line
            .split('#')
            .next()
            .unwrap_or_default()
            .split_whitespace();
        let Some(x) = fields.next() else {
            continue;
        };
        let parse = |s: &str| {
            s.parse::<f64>()
                .map_err(|_| format!("XYZ {} 行目の数値が不正です。", i + 1))
        };
        let p = [
            parse(x)?,
            parse(fields.next().ok_or("Y座標がありません。")?)?,
            parse(fields.next().ok_or("Z座標がありません。")?)?,
        ];
        if fields.next().is_some() {
            return Err(format!("XYZ {} 行目は3列にしてください。", i + 1));
        }
        check(p)?;
        if result.len() == MAX_POINTS {
            return Err("点群の点数が上限を超えています。".into());
        }
        result.push(p);
    }
    Ok(result)
}

/// Deterministic voxel centroid sampling, with a world-origin anchored grid.
pub fn voxel_centroids(
    points: &[Point],
    size: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Point>, String> {
    if points.len() > MAX_POINTS || !size.is_finite() || !(1e-9..=1e9).contains(&size) {
        return Err("点群の点数またはボクセル寸法が不正です。".into());
    }
    let mut cells = BTreeMap::<[i64; 3], (Point, usize)>::new();
    for (i, &p) in points.iter().enumerate() {
        tick(i, stop)?;
        check(p)?;
        let key = p.map(|v| (v / size).floor() as i64);
        let (sum, count) = cells.entry(key).or_insert(([0.; 3], 0));
        for (s, v) in sum.iter_mut().zip(p) {
            *s += v;
        }
        *count += 1;
    }
    let mut result = Vec::with_capacity(cells.len());
    for (i, (sum, count)) in cells.into_values().enumerate() {
        tick(i, stop)?;
        result.push(sum.map(|v| v / count as f64));
    }
    Ok(result)
}

fn distance2(a: Point, b: Point) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum()
}

/// Balanced implicit KD tree. Index ties are resolved by original input order.
///
/// Each node splits along the axis with the widest extent of its own points
/// (lowest axis wins a tie), so planar and elongated clouds are not split
/// along a useless axis. The axis is kept per node; the answer is still the
/// exact nearest point, with the lowest original index on equal distances.
pub struct KdTree {
    points: Vec<(Point, usize)>,
    axes: Vec<u8>,
}

impl KdTree {
    pub fn new(points: &[Point], stop: &dyn Fn() -> bool) -> Result<Self, String> {
        if points.len() > MAX_POINTS {
            return Err("点群の点数が上限を超えています。".into());
        }
        let mut entries = Vec::with_capacity(points.len());
        for (i, &p) in points.iter().enumerate() {
            tick(i, stop)?;
            check(p)?;
            entries.push((p, i));
        }
        let mut axes = vec![0u8; entries.len()];
        Self::build(&mut entries, &mut axes, stop)?;
        Ok(Self {
            points: entries,
            axes,
        })
    }

    /// Axis (0..3) along which the points spread the most; the lowest axis on ties.
    fn widest_axis(entries: &[(Point, usize)]) -> usize {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for (p, _) in entries {
            for axis in 0..3 {
                lo[axis] = lo[axis].min(p[axis]);
                hi[axis] = hi[axis].max(p[axis]);
            }
        }
        let mut best = 0;
        for axis in 1..3 {
            if hi[axis] - lo[axis] > hi[best] - lo[best] {
                best = axis;
            }
        }
        best
    }

    fn build(
        entries: &mut [(Point, usize)],
        axes: &mut [u8],
        stop: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        if entries.len() <= 1 {
            return Ok(());
        }
        tick(0, stop)?;
        let axis = Self::widest_axis(entries);
        let mid = entries.len() / 2;
        let (left, _, right) = entries.select_nth_unstable_by(mid, |a, b| {
            a.0[axis].total_cmp(&b.0[axis]).then(a.1.cmp(&b.1))
        });
        let (left_axes, rest) = axes.split_at_mut(mid);
        let Some((mid_axis, right_axes)) = rest.split_first_mut() else {
            return Ok(());
        };
        *mid_axis = axis as u8;
        Self::build(left, left_axes, stop)?;
        Self::build(right, right_axes, stop)
    }

    /// Returns original index and Euclidean distance. Empty input returns None.
    pub fn nearest(
        &self,
        query: Point,
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<(usize, f64)>, String> {
        check(query)?;
        tick(0, stop)?;
        let mut visits = 0;
        self.nearest_budgeted(query, &mut visits, stop)
    }

    fn nearest_budgeted(
        &self,
        query: Point,
        visits: &mut usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<(usize, f64)>, String> {
        check(query)?;
        let mut best = None;
        Self::search(&self.points, &self.axes, query, &mut best, visits, stop)?;
        Ok(best.map(|(i, d): (usize, f64)| (i, d.sqrt())))
    }

    fn search(
        entries: &[(Point, usize)],
        axes: &[u8],
        query: Point,
        best: &mut Option<(usize, f64)>,
        visits: &mut usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        if entries.is_empty() {
            return Ok(());
        }
        visit(visits, stop)?;
        let mid = entries.len() / 2;
        let (p, i) = entries[mid];
        let axis = usize::from(axes[mid]).min(2);
        let d = distance2(query, p);
        if best.is_none_or(|(bi, bd)| d < bd || (d == bd && i < bi)) {
            *best = Some((i, d));
        }
        let delta = query[axis] - p[axis];
        let ((near, near_axes), (far, far_axes)) = if delta < 0. {
            (
                (&entries[..mid], &axes[..mid]),
                (&entries[mid + 1..], &axes[mid + 1..]),
            )
        } else {
            (
                (&entries[mid + 1..], &axes[mid + 1..]),
                (&entries[..mid], &axes[..mid]),
            )
        };
        Self::search(near, near_axes, query, best, visits, stop)?;
        if best.is_none_or(|(_, bd)| delta * delta <= bd) {
            Self::search(far, far_axes, query, best, visits, stop)?;
        }
        Ok(())
    }
}

/// Directed cloud-to-cloud distances, not a symmetric Hausdorff metric.
/// A shared actual-visit budget bounds degenerate searches without rejecting every large pair of clouds.
pub fn directed_distances(
    source: &[Point],
    target: &[Point],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    if source.len() > MAX_POINTS || target.is_empty() || target.len() > MAX_POINTS {
        return Err("点群距離の対象または計算量が不正です。間引いてください。".into());
    }
    let tree = KdTree::new(target, stop)?;
    let mut distances = Vec::with_capacity(source.len());
    let mut visits = 0;
    for &p in source {
        tick(distances.len(), stop)?;
        let (_, d) = tree
            .nearest_budgeted(p, &mut visits, stop)?
            .ok_or("比較点群が空です。")?;
        distances.push(d);
    }
    Ok(distances)
}

fn visit(visits: &mut usize, stop: &dyn Fn() -> bool) -> Result<(), String> {
    if *visits >= MAX_VISITS {
        return Err("点群探索の計算量上限に達しました。間引いてください。".into());
    }
    tick(*visits, stop)?;
    *visits += 1;
    Ok(())
}

/// XYZ export to a caller-provided stream. An I/O error or cancellation can
/// leave a partial stream; a file caller must use a temporary file.
pub fn write_xyz(
    points: &[Point],
    mut writer: impl Write,
    stop: &dyn Fn() -> bool,
) -> Result<(), String> {
    if points.len() > MAX_POINTS {
        return Err("点群の点数が上限を超えています。".into());
    }
    for (i, &p) in points.iter().enumerate() {
        tick(i, stop)?;
        check(p)?;
    }
    for (i, [x, y, z]) in points.iter().enumerate() {
        tick(i, stop)?;
        writeln!(writer, "{x:e} {y:e} {z:e}").map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Neighbor {
    index: usize,
    squared: f64,
}

impl PartialEq for Neighbor {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Neighbor {}

impl PartialOrd for Neighbor {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Neighbor {
    fn cmp(&self, other: &Self) -> Ordering {
        self.squared
            .total_cmp(&other.squared)
            .then(self.index.cmp(&other.index))
    }
}

struct Neighborhood<'a> {
    query: Point,
    exclude: Option<usize>,
    k: usize,
    heap: &'a mut BinaryHeap<Neighbor>,
    visits: &'a mut usize,
    stop: &'a dyn Fn() -> bool,
}

impl Neighborhood<'_> {
    fn search(&mut self, entries: &[(Point, usize)], axes: &[u8]) -> Result<(), String> {
        if entries.is_empty() {
            return Ok(());
        }
        visit(self.visits, self.stop)?;
        let mid = entries.len() / 2;
        let (p, index) = entries[mid];
        let axis = usize::from(axes[mid]).min(2);
        if Some(index) != self.exclude {
            let candidate = Neighbor {
                index,
                squared: distance2(p, self.query),
            };
            if self.heap.len() < self.k {
                self.heap.push(candidate);
            } else if self.heap.peek().is_some_and(|worst| candidate < *worst) {
                self.heap.pop();
                self.heap.push(candidate);
            }
        }
        let delta = self.query[axis] - p[axis];
        let ((near, near_axes), (far, far_axes)) = if delta < 0. {
            (
                (&entries[..mid], &axes[..mid]),
                (&entries[mid + 1..], &axes[mid + 1..]),
            )
        } else {
            (
                (&entries[mid + 1..], &axes[mid + 1..]),
                (&entries[..mid], &axes[..mid]),
            )
        };
        self.search(near, near_axes)?;
        if self.heap.len() < self.k
            || self
                .heap
                .peek()
                .is_some_and(|worst| delta * delta <= worst.squared)
        {
            self.search(far, far_axes)?;
        }
        Ok(())
    }
}

// Reused only within a single batch. Never shares mutable search state across threads.
#[derive(Default)]
struct NeighborScratch {
    heap: BinaryHeap<Neighbor>,
    sorted: Vec<(usize, f64)>,
}

impl KdTree {
    /// Exact neighbors ordered by distance, then original index.
    /// Exclusion refers to the original index, not coordinate equality.
    pub fn nearest_k(
        &self,
        query: Point,
        k: usize,
        exclude: Option<usize>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<(usize, f64)>, String> {
        let mut visits = 0;
        self.nearest_k_budgeted(query, k, exclude, &mut visits, stop)
    }

    fn nearest_k_budgeted(
        &self,
        query: Point,
        k: usize,
        exclude: Option<usize>,
        visits: &mut usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<(usize, f64)>, String> {
        let mut heap = BinaryHeap::new();
        self.search_neighbors(query, k, exclude, visits, stop, &mut heap)?;
        Ok(heap
            .into_sorted_vec()
            .into_iter()
            .map(|n| (n.index, n.squared.sqrt()))
            .collect())
    }

    fn search_neighbors(
        &self,
        query: Point,
        k: usize,
        exclude: Option<usize>,
        visits: &mut usize,
        stop: &dyn Fn() -> bool,
        heap: &mut BinaryHeap<Neighbor>,
    ) -> Result<(), String> {
        heap.clear();
        check(query)?;
        if k == 0 || k > MAX_NEIGHBORS || exclude.is_some_and(|i| i >= self.points.len()) {
            return Err("近傍点の設定が不正です。".into());
        }
        tick(0, stop)?;
        heap.reserve(k);
        let mut search = Neighborhood {
            query,
            exclude,
            k,
            heap,
            visits,
            stop,
        };
        search.search(&self.points, &self.axes)
    }

    fn nearest_k_reuse<'a>(
        &self,
        query: Point,
        k: usize,
        exclude: Option<usize>,
        visits: &mut usize,
        stop: &dyn Fn() -> bool,
        scratch: &'a mut NeighborScratch,
    ) -> Result<&'a [(usize, f64)], String> {
        scratch.sorted.clear();
        self.search_neighbors(query, k, exclude, visits, stop, &mut scratch.heap)?;
        // Use the same heap sort and square roots as the single-query path.
        // Return its allocation to the heap instead of freeing it per point.
        let mut sorted = std::mem::take(&mut scratch.heap).into_sorted_vec();
        scratch
            .sorted
            .extend(sorted.iter().map(|n| (n.index, n.squared.sqrt())));
        sorted.clear();
        scratch.heap = BinaryHeap::from(sorted);
        Ok(&scratch.sorted)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeviationStats {
    pub count: usize,
    pub mean: f64,
    pub rms: f64,
    pub max: f64,
}

/// Unsigned distances only. RMS does not imply scanner accuracy or registration confidence.
pub fn deviation_stats(distances: &[f64]) -> Result<DeviationStats, String> {
    if distances.is_empty()
        || distances.len() > MAX_POINTS
        || distances
            .iter()
            .any(|d| !d.is_finite() || *d < 0. || *d > 4e9)
    {
        return Err("偏差データが不正です。".into());
    }
    let count = distances.len();
    let n = count as f64;
    Ok(DeviationStats {
        count,
        mean: distances.iter().sum::<f64>() / n,
        rms: (distances.iter().map(|d| d * d).sum::<f64>() / n).sqrt(),
        max: distances.iter().copied().fold(0., f64::max),
    })
}

/// Statistical outlier removal: mean distance to k neighbors (excluding self),
/// then keep distances <= population mean + sigma * population stddev.
pub fn statistical_outliers(
    points: &[Point],
    k: usize,
    sigma: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Point>, String> {
    if !(1..=MAX_NEIGHBORS).contains(&k)
        || points.len() <= k
        || !sigma.is_finite()
        || !(0. ..=10.).contains(&sigma)
    {
        return Err("外れ値除去の近傍数または閾値が不正です。".into());
    }
    let tree = KdTree::new(points, stop)?;
    let mut distances = Vec::with_capacity(points.len());
    let mut visits = 0;
    let mut scratch = NeighborScratch::default();
    for (index, &point) in points.iter().enumerate() {
        tick(index, stop)?;
        let neighbors =
            tree.nearest_k_reuse(point, k, Some(index), &mut visits, stop, &mut scratch)?;
        distances.push(neighbors.iter().map(|(_, d)| d).sum::<f64>() / k as f64);
    }
    let mean = distances.iter().sum::<f64>() / distances.len() as f64;
    let variance =
        distances.iter().map(|d| (d - mean).powi(2)).sum::<f64>() / distances.len() as f64;
    let threshold = mean + sigma * variance.sqrt();
    let mut result = Vec::new();
    for (i, (&p, d)) in points.iter().zip(distances).enumerate() {
        tick(i, stop)?;
        if d <= threshold {
            result.push(p);
        }
    }
    Ok(result)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaneFit {
    pub origin: Point,
    pub normal: Point,
    pub rms: f64,
}

/// Symmetric 3x3 Jacobi eigensolver. Eigenvectors are columns.
/// Scale before rotation to avoid tiny or huge covariance causing loss of convergence.
fn eigen_symmetric(mut a: [[f64; 3]; 3]) -> Result<([f64; 3], [[f64; 3]; 3]), String> {
    let scale = a.iter().flatten().copied().map(f64::abs).fold(0., f64::max);
    if scale == 0. || !scale.is_finite() {
        return Err("共分散が退化しています。".into());
    }
    for row in &mut a {
        for x in row {
            *x /= scale;
        }
    }
    let mut v = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
    for _ in 0..64 {
        let (p, q) = [(0, 1), (0, 2), (1, 2)]
            .into_iter()
            .max_by(|&(p, q), &(r, s)| a[p][q].abs().total_cmp(&a[r][s].abs()))
            .ok_or("固有値計算に失敗しました。")?;
        let apq = a[p][q];
        if apq.abs() <= 1e-15 {
            return Ok(([a[0][0] * scale, a[1][1] * scale, a[2][2] * scale], v));
        }
        let theta = 0.5 * (2. * apq).atan2(a[q][q] - a[p][p]);
        let (sin, cos) = theta.sin_cos();
        let (app, aqq) = (a[p][p], a[q][q]);
        a[p][p] = cos * cos * app - 2. * sin * cos * apq + sin * sin * aqq;
        a[q][q] = sin * sin * app + 2. * sin * cos * apq + cos * cos * aqq;
        a[p][q] = 0.;
        a[q][p] = 0.;
        for k in [0, 1, 2] {
            if k != p && k != q {
                let (akp, akq) = (a[k][p], a[k][q]);
                a[k][p] = cos * akp - sin * akq;
                a[p][k] = a[k][p];
                a[k][q] = sin * akp + cos * akq;
                a[q][k] = a[k][q];
            }
        }
        for row in &mut v {
            let (vp, vq) = (row[p], row[q]);
            row[p] = cos * vp - sin * vq;
            row[q] = sin * vp + cos * vq;
        }
    }
    Err("共分散の固有値計算が収束しませんでした。".into())
}

/// Orthogonal least-squares plane; reject collinear or ambiguous isotropic neighborhoods.
/// The sign is canonical (dominant component positive), not scanner-oriented.
pub fn fit_plane(points: &[Point], stop: &dyn Fn() -> bool) -> Result<PlaneFit, String> {
    if !(3..=MAX_POINTS).contains(&points.len()) {
        return Err("平面近似には3点以上が必要です。".into());
    }
    let anchor = points[0];
    let mut mean = [0.; 3];
    let n = points.len() as f64;
    for (i, &point) in points.iter().enumerate() {
        tick(i, stop)?;
        check(point)?;
        for j in 0..3 {
            mean[j] += (point[j] - anchor[j]) / n;
        }
    }
    let mut cov = [[0.; 3]; 3];
    for (i, &point) in points.iter().enumerate() {
        tick(i, stop)?;
        let p = std::array::from_fn::<_, 3, _>(|j| point[j] - anchor[j] - mean[j]);
        for (j, row) in cov.iter_mut().enumerate() {
            for (k, value) in row.iter_mut().enumerate() {
                *value += p[j] * p[k] / n;
            }
        }
    }
    let (values, vectors) = eigen_symmetric(cov)?;
    let mut order = [0, 1, 2];
    order.sort_by(|&a, &b| values[a].total_cmp(&values[b]));
    let [a, b, c] = order;
    if values[c] <= 0.
        || values[b] <= values[c] * 1e-12
        || values[b] - values[a] <= values[c] * 1e-12
    {
        return Err("点群から一意な平面を推定できません。".into());
    }
    let mut normal = vectors.map(|row| row[a]);
    let dominant = (0..3)
        .max_by(|&a, &b| normal[a].abs().total_cmp(&normal[b].abs()))
        .ok_or("法線推定に失敗しました。")?;
    if normal[dominant] < 0. {
        normal = normal.map(|v| -v);
    }
    let origin = std::array::from_fn(|j| anchor[j] + mean[j]);
    let mut sum = 0.;
    for (i, &p) in points.iter().enumerate() {
        tick(i, stop)?;
        let d = (0..3)
            .map(|j| (p[j] - anchor[j] - mean[j]) * normal[j])
            .sum::<f64>();
        sum += d * d;
    }
    Ok(PlaneFit {
        origin,
        normal,
        rms: (sum / n).sqrt(),
    })
}

/// Local PCA normal estimate in the original point order.
/// Reject any degenerate neighborhood instead of inventing a normal.
pub fn estimate_normals(
    points: &[Point],
    k: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Point>, String> {
    if !(2..=MAX_NEIGHBORS).contains(&k) || points.len() <= k {
        return Err("法線推定の近傍数が不正です。".into());
    }
    let tree = KdTree::new(points, stop)?;
    let mut result = Vec::with_capacity(points.len());
    let mut local = Vec::with_capacity(k + 1);
    let mut visits = 0;
    let mut scratch = NeighborScratch::default();
    for (i, &p) in points.iter().enumerate() {
        tick(i, stop)?;
        let neighbors = tree.nearest_k_reuse(p, k, Some(i), &mut visits, stop, &mut scratch)?;
        local.clear();
        local.push(p);
        local.extend(neighbors.iter().map(|&(index, _)| points[index]));
        result.push(fit_plane(&local, stop)?.normal);
    }
    Ok(result)
}

pub fn plane_deviations(points: &[Point], stop: &dyn Fn() -> bool) -> Result<Vec<f64>, String> {
    let plane = fit_plane(points, stop)?;
    points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            tick(i, stop)?;
            Ok((0..3)
                .map(|j| (p[j] - plane.origin[j]) * plane.normal[j])
                .sum::<f64>()
                .abs())
        })
        .collect()
}

// Graph adapter: existing point lists remain limited by model::MAX_ITEMS.
// Large cloud support here is a kernel capability, not a lifted graph limit.
pub(crate) fn spec(kind: crate::model::NodeKind) -> Option<&'static crate::model::NodeSpec> {
    use crate::model::{DataType as D, NodeKind as K, NodeSpec, g, i, n};
    macro_rules! spec {
        ($label:literal, $desc:literal, $keywords:literal, $out:expr, [$($input:expr),* $(,)?]) => {{
            static SPEC: NodeSpec = NodeSpec {
                label: $label,
                category: "点群",
                description: $desc,
                keywords: $keywords,
                inputs: &[$($input),*],
                output: $out,
            };
            Some(&SPEC)
        }};
    }
    match kind {
        K::CloudVoxelCentroids => spec!(
            "点群ボクセル間引き",
            "各ボクセル内の点の重心を返します。格子は世界原点基準です。",
            "point cloud voxel downsample 点群 間引き",
            D::Point,
            [
                g("points", "点群", D::Point),
                n("size", "ボクセル寸法", 1., 1e-9, 1e9, 0.1)
            ]
        ),
        K::CloudStatisticalFilter => spec!(
            "点群外れ値除去",
            "近傍平均距離が全体平均＋指定標準偏差を超える点を除きます。密度の差にも影響されます。",
            "point cloud statistical outlier filter 点群 外れ値 ノイズ",
            D::Point,
            [
                g("points", "点群", D::Point),
                i("neighbors", "近傍数", 8., 1., 128.),
                n("sigma", "標準偏差倍率", 2., 0., 10., 0.1)
            ]
        ),
        K::CloudEstimateNormals => spec!(
            "点群法線推定",
            "局所PCAによる単位法線を点と同順に返します。法線は外向きには整列されません。",
            "point cloud normal estimation pca 点群 法線",
            D::Point,
            [
                g("points", "点群", D::Point),
                i("neighbors", "近傍数", 8., 2., 128.)
            ]
        ),
        K::CloudPlaneDeviation => spec!(
            "点群平面偏差",
            "最小二乗平面への符号なし直交距離を入力と同順に返します。退化した点群はエラーです。",
            "point cloud plane fit deviation pca 点群 平面 偏差",
            D::Number,
            [g("points", "点群", D::Point)]
        ),
        K::CloudDirectedDeviation => spec!(
            "点群比較距離",
            "各測定点から参照点群への最近傍距離を返します。連続したCAD曲面への厳密距離ではありません。",
            "point cloud compare nearest deviation scan 点群 比較 誤差",
            D::Number,
            [
                g("source", "測定点群", D::Point),
                g("target", "参照点群", D::Point)
            ]
        ),
        K::CloudDeviationRms => spec!(
            "偏差RMS",
            "符号なし偏差の二乗平均平方根を返します。測定精度の保証ではありません。",
            "point cloud deviation rms 点群 偏差 誤差",
            D::Number,
            [g("distances", "偏差距離", D::Number)]
        ),
        _ => None,
    }
}

pub(crate) fn is_list_kind(kind: crate::model::NodeKind) -> bool {
    spec(kind).is_some()
}

pub(crate) fn run_list(
    kind: crate::model::NodeKind,
    lists: &[&[crate::model::Value]],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<crate::model::Value>, String> {
    use crate::model::{MAX_ITEMS, NodeKind as K, Value};
    let spec = spec(kind).ok_or("点群ノードが不明です。")?;
    if lists.len() != spec.inputs.len() || lists.iter().any(|list| list.len() > MAX_ITEMS) {
        return Err("点群入力が不正です。".into());
    }
    tick(0, stop)?;
    let points = |index: usize| -> Result<Vec<Point>, String> {
        lists[index]
            .iter()
            .map(|v| match v {
                Value::Point(p) => Ok(*p),
                _ => Err("点群には点を接続してください。".into()),
            })
            .collect()
    };
    let number = |index: usize| -> Result<f64, String> {
        match lists[index].first() {
            Some(Value::Number(n)) if n.is_finite() => Ok(*n),
            _ => Err("有限の数値を指定してください。".into()),
        }
    };
    let neighbors = || -> Result<usize, String> {
        let k = number(1)?;
        if !(1. ..=128.).contains(&k) || k.fract() != 0. {
            return Err("近傍数は1〜128の整数にしてください。".into());
        }
        Ok(k as usize)
    };
    let point_values = |points: Vec<Point>| points.into_iter().map(Value::Point).collect();
    let number_values = |values: Vec<f64>| values.into_iter().map(Value::Number).collect();
    match kind {
        K::CloudVoxelCentroids => Ok(point_values(voxel_centroids(
            &points(0)?,
            number(1)?,
            stop,
        )?)),
        K::CloudStatisticalFilter => Ok(point_values(statistical_outliers(
            &points(0)?,
            neighbors()?,
            number(2)?,
            stop,
        )?)),
        K::CloudEstimateNormals => Ok(point_values(estimate_normals(
            &points(0)?,
            neighbors()?,
            stop,
        )?)),
        K::CloudPlaneDeviation => Ok(number_values(plane_deviations(&points(0)?, stop)?)),
        K::CloudDirectedDeviation => Ok(number_values(directed_distances(
            &points(0)?,
            &points(1)?,
            stop,
        )?)),
        K::CloudDeviationRms => {
            let distances: Result<Vec<_>, String> = lists[0]
                .iter()
                .map(|value| match value {
                    Value::Number(n) => Ok(*n),
                    _ => Err("偏差距離には数値を接続してください。".into()),
                })
                .collect();
            Ok(vec![Value::Number(deviation_stats(&distances?)?.rms)])
        }
        _ => Err("点群ノードが不明です。".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xyz_rejects_bad_rows_and_nonfinite() {
        assert_eq!(
            parse_xyz(b"# scan\n1 2 3\n-1 0 4", &|| false).unwrap(),
            vec![[1., 2., 3.], [-1., 0., 4.]]
        );
        for bytes in [b"1 2".as_slice(), b"1 2 3 4", b"NaN 0 0", b"inf 0 0"] {
            assert!(parse_xyz(bytes, &|| false).is_err());
        }
        assert!(parse_xyz(b"1 2 3", &|| true).is_err());
    }

    #[test]
    fn voxel_negative_and_positive_cells() {
        let points = [[-0.2, 0., 0.], [0.2, 0., 0.], [0.4, 0., 0.]];
        let result = voxel_centroids(&points, 1., &|| false).unwrap();
        assert_eq!(result.len(), 2);
        assert_eq!(result[0], points[0]);
        assert!((result[1][0] - 0.3).abs() < 1e-14);
        assert!(voxel_centroids(&points, 0., &|| false).is_err());
    }

    #[test]
    fn kd_matches_brute_force_and_resolves_ties() {
        let points: Vec<_> = (0..1000)
            .map(|i| [(i % 31) as f64, (i % 17) as f64, (i % 7) as f64])
            .collect();
        let tree = KdTree::new(&points, &|| false).unwrap();
        for i in 0..50 {
            let q = [i as f64 / 2., 3.2, 2.1];
            let (expected, p) = points
                .iter()
                .enumerate()
                .min_by(|a, b| {
                    distance2(*a.1, q)
                        .total_cmp(&distance2(*b.1, q))
                        .then(a.0.cmp(&b.0))
                })
                .unwrap();
            let (actual, d) = tree.nearest(q, &|| false).unwrap().unwrap();
            assert_eq!(actual, expected);
            assert_eq!(d, distance2(*p, q).sqrt());
        }
        let tied = KdTree::new(&[[-1., 0., 0.], [1., 0., 0.]], &|| false).unwrap();
        assert_eq!(tied.nearest([0.; 3], &|| false).unwrap(), Some((0, 1.)));
        assert!(tree.nearest([0.; 3], &|| true).is_err());
    }

    #[test]
    fn graph_adapters_keep_order_and_validate_inputs() {
        use crate::model::{NodeKind as K, Value};
        let points = [Value::Point([0., 0., 3.]), Value::Point([10., 0., 4.])];
        let reference = [Value::Point([0., 0., 0.]), Value::Point([10., 0., 0.])];
        let values =
            run_list(K::CloudDirectedDeviation, &[&points, &reference], &|| false).unwrap();
        assert!(
            matches!(&values[..], [Value::Number(a), Value::Number(b)] if *a == 3. && *b == 4.)
        );
        let rms = run_list(K::CloudDeviationRms, &[&values], &|| false).unwrap();
        assert!(matches!(&rms[..], [Value::Number(n)] if (*n - 12.5_f64.sqrt()).abs() < 1e-12));
        assert!(run_list(K::CloudDirectedDeviation, &[&points, &[]], &|| false).is_err());
        assert!(
            run_list(
                K::CloudVoxelCentroids,
                &[&points, &[Value::Number(0.)]],
                &|| false
            )
            .is_err()
        );
    }

    #[test]
    fn xyz_roundtrip() {
        let points = [[1e-30, -1.25, 2.], [0., 3., 1e9]];
        let mut bytes = Vec::new();
        write_xyz(&points, &mut bytes, &|| false).unwrap();
        assert_eq!(parse_xyz(&bytes, &|| false).unwrap(), points);
    }

    #[test]
    fn knn_matches_brute_force_with_duplicates_and_exclusion() {
        let points: Vec<_> = (0..200)
            .map(|i| [(i % 5) as f64, (i % 7) as f64, (i % 3) as f64])
            .collect();
        let tree = KdTree::new(&points, &|| false).unwrap();
        for i in 0..points.len() {
            let mut expected: Vec<_> = points
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(j, p)| (j, distance2(*p, points[i]).sqrt()))
                .collect();
            expected.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
            assert_eq!(
                tree.nearest_k(points[i], 12, Some(i), &|| false).unwrap(),
                expected[..12]
            );
        }
        assert!(tree.nearest_k([0.; 3], 5, None, &|| true).is_err());
    }

    #[test]
    fn reused_neighbors_preserve_order_bits_budget_and_allocations() {
        let points: Vec<_> = (0..200)
            .map(|i| [(i % 5) as f64, (i % 7) as f64, (i % 3) as f64])
            .collect();
        let tree = KdTree::new(&points, &|| false).unwrap();
        let mut scratch = NeighborScratch::default();
        let mut fresh_visits = 0;
        let mut reused_visits = 0;
        for (i, point) in points.iter().enumerate() {
            let k = if i % 2 == 0 { 128 } else { 3 };
            let expected = tree
                .nearest_k_budgeted(*point, k, Some(i), &mut fresh_visits, &|| false)
                .unwrap();
            let heap_capacity = scratch.heap.capacity();
            let output_capacity = scratch.sorted.capacity();
            let actual = tree
                .nearest_k_reuse(
                    *point,
                    k,
                    Some(i),
                    &mut reused_visits,
                    &|| false,
                    &mut scratch,
                )
                .unwrap();
            assert_eq!(actual.len(), expected.len());
            for (a, b) in actual.iter().zip(&expected) {
                assert_eq!((a.0, a.1.to_bits()), (b.0, b.1.to_bits()));
            }
            assert_eq!(fresh_visits, reused_visits);
            if i != 0 {
                assert_eq!(scratch.heap.capacity(), heap_capacity);
                assert_eq!(scratch.sorted.capacity(), output_capacity);
            }
        }
        assert!(
            tree.nearest_k_reuse(
                points[0],
                8,
                None,
                &mut reused_visits,
                &|| true,
                &mut scratch,
            )
            .is_err()
        );
        assert!(scratch.sorted.is_empty());
        let recovered = tree
            .nearest_k_reuse(
                points[0],
                8,
                None,
                &mut reused_visits,
                &|| false,
                &mut scratch,
            )
            .unwrap();
        assert_eq!(
            recovered,
            tree.nearest_k(points[0], 8, None, &|| false).unwrap()
        );
    }

    #[test]
    #[ignore = "explicit same-input performance measurement"]
    fn bench_reused_neighbor_buffers() {
        bench_neighbor_buffers(10_000);
    }

    #[test]
    #[ignore = "explicit million-point batch performance measurement"]
    fn bench_large_point_cloud_knn_scratch() {
        bench_neighbor_buffers(MAX_POINTS);
    }

    fn bench_neighbor_buffers(point_count: usize) {
        use std::hint::black_box;
        use std::time::Instant;

        let points: Vec<_> = (0..point_count)
            .map(|i| {
                [
                    (i % 100) as f64,
                    ((i / 100) % 100) as f64,
                    (i / 10_000) as f64 + (i % 7) as f64 * 0.01,
                ]
            })
            .collect();
        let build_start = Instant::now();
        let tree = KdTree::new(&points, &|| false).unwrap();
        let build_ms = build_start.elapsed().as_secs_f64() * 1000.;
        let input_bytes = points.capacity() * std::mem::size_of::<Point>();
        let index_bytes = tree.points.capacity() * std::mem::size_of::<(Point, usize)>()
            + tree.axes.capacity() * std::mem::size_of::<u8>();
        let stride = (point_count / 10_000).saturating_sub(3).max(1);
        let run = |reuse: bool| {
            let mut scratch = NeighborScratch::default();
            let mut visits = 0;
            let mut checksum = 0_u64;
            let start = Instant::now();
            for (index, &point) in points.iter().enumerate().step_by(stride).take(10_000) {
                let owned;
                let neighbors = if reuse {
                    tree.nearest_k_reuse(
                        point,
                        16,
                        Some(index),
                        &mut visits,
                        &|| false,
                        &mut scratch,
                    )
                    .unwrap()
                } else {
                    owned = tree
                        .nearest_k_budgeted(point, 16, Some(index), &mut visits, &|| false)
                        .unwrap();
                    &owned
                };
                for &(i, d) in black_box(neighbors) {
                    checksum = checksum.rotate_left(7) ^ (i as u64) ^ d.to_bits();
                }
            }
            let elapsed_ms = start.elapsed().as_secs_f64() * 1000.;
            let scratch_bytes = scratch.heap.capacity() * std::mem::size_of::<Neighbor>()
                + scratch.sorted.capacity() * std::mem::size_of::<(usize, f64)>();
            (elapsed_ms, visits, checksum, scratch_bytes)
        };
        // Warm both paths before collecting alternating-order samples.
        let _ = run(false);
        let _ = run(true);
        for repeat in 0..7 {
            let (fresh, reused) = if repeat % 2 == 0 {
                (run(false), run(true))
            } else {
                let reused = run(true);
                (run(false), reused)
            };
            assert_eq!((fresh.1, fresh.2), (reused.1, reused.2));
            println!(
                "{}",
                serde_json::json!({
                    "benchmark": "point_cloud_knn_scratch",
                    "repeat": repeat,
                    "points": points.len(),
                    "queries": 10_000,
                    "build_ms": build_ms,
                    "input_buffer_bytes": input_bytes,
                    "index_buffer_bytes": index_bytes,
                    "retained_reused_scratch_bytes": reused.3,
                    "k": 16,
                    "fresh_ms": fresh.0,
                    "reused_ms": reused.0,
                    "visits": fresh.1,
                    "checksum": format!("{:016x}", fresh.2),
                    "os": std::env::consts::OS,
                    "arch": std::env::consts::ARCH,
                })
            );
        }
    }

    #[test]
    fn fit_tilted_plane_and_reject_degenerate_cloud() {
        let points: Vec<_> = (0..25)
            .map(|i| {
                let x = (i % 5) as f64;
                let y = (i / 5) as f64;
                [x, y, 2. * x + 3. * y + 7.]
            })
            .collect();
        let plane = fit_plane(&points, &|| false).unwrap();
        assert!(plane.rms < 1e-12);
        let expected = [2. / 14_f64.sqrt(), 3. / 14_f64.sqrt(), -1. / 14_f64.sqrt()];
        assert!(distance2(plane.normal, expected) < 1e-24);
        assert!(fit_plane(&[[0.; 3], [1., 0., 0.], [2., 0., 0.]], &|| false).is_err());
        for normal in estimate_normals(&points, 8, &|| false).unwrap() {
            assert!(distance2(normal, expected) < 1e-24);
        }
    }

    #[test]
    fn outlier_and_deviation_stats() {
        let mut points: Vec<_> = (0..25)
            .map(|i| [(i % 5) as f64, (i / 5) as f64, 0.])
            .collect();
        points.push([100., 100., 100.]);
        let result = statistical_outliers(&points, 4, 2., &|| false).unwrap();
        assert_eq!(result, points[..25]);
        let stats = deviation_stats(&[3., 4.]).unwrap();
        assert_eq!(stats.mean, 3.5);
        assert!((stats.rms - 12.5_f64.sqrt()).abs() < 1e-12);
        assert_eq!(stats.max, 4.);
        assert!(deviation_stats(&[f64::NAN]).is_err());
    }

    #[test]
    #[ignore = "explicit million-point performance measurement"]
    fn bench_million_point_cloud() {
        use std::time::Instant;
        let points: Vec<_> = (0..MAX_POINTS)
            .map(|i| {
                [
                    (i % 100) as f64,
                    ((i / 100) % 100) as f64,
                    (i / 10_000) as f64,
                ]
            })
            .collect();
        let start = Instant::now();
        let tree = KdTree::new(&points, &|| false).unwrap();
        let build = start.elapsed();
        let start = Instant::now();
        let mut visits = 0;
        for &p in &points {
            assert_eq!(
                tree.nearest_budgeted(p, &mut visits, &|| false)
                    .unwrap()
                    .unwrap()
                    .1,
                0.
            );
        }
        let query = start.elapsed();
        let lower_bound = points.capacity() * std::mem::size_of::<Point>()
            + tree.points.capacity() * std::mem::size_of::<(Point, usize)>()
            + tree.axes.capacity() * std::mem::size_of::<u8>();
        println!(
            "points={} build={build:?} query={query:?} visits={visits} buffer_bytes={lower_bound} (not peak RSS)",
            points.len()
        );
    }

    #[test]
    fn kd_widest_axis_split_matches_brute_force_on_planar_and_line_clouds() {
        // A flat sheet (z constant), a thin line, duplicates and a lattice with many equal distances.
        let sheet: Vec<_> = (0..900)
            .map(|i| [(i % 30) as f64 * 0.5, (i / 30) as f64 * 0.25, 7.])
            .collect();
        let line: Vec<_> = (0..500)
            .map(|i| [0., (i % 250) as f64 * 1e-3, 0.])
            .collect();
        let lattice: Vec<_> = (0..216)
            .map(|i| [(i % 6) as f64, ((i / 6) % 6) as f64, (i / 36) as f64])
            .collect();
        for (name, points) in [("sheet", sheet), ("line", line), ("lattice", lattice)] {
            let tree = KdTree::new(&points, &|| false).unwrap();
            for q in 0..120 {
                let f = q as f64;
                let query = [f * 0.13 - 3., f * 0.071 - 1., (f * 0.37).sin() * 9.];
                let (expected, p) = points
                    .iter()
                    .enumerate()
                    .min_by(|a, b| {
                        distance2(*a.1, query)
                            .total_cmp(&distance2(*b.1, query))
                            .then(a.0.cmp(&b.0))
                    })
                    .unwrap();
                let (actual, d) = tree.nearest(query, &|| false).unwrap().unwrap();
                assert_eq!(actual, expected, "{name} query {q}");
                assert_eq!(d, distance2(*p, query).sqrt(), "{name} query {q}");
            }
        }
        let one = KdTree::new(&[[1., 2., 3.]], &|| false).unwrap();
        assert_eq!(one.nearest([1., 2., 3.], &|| false).unwrap(), Some((0, 0.)));
        let none = KdTree::new(&[], &|| false).unwrap();
        assert_eq!(none.nearest([0.; 3], &|| false).unwrap(), None);
    }

    #[test]
    fn directed_distances_known_translation() {
        let source = [[0., 0., 3.], [10., 0., 4.]];
        let target = [[0., 0., 0.], [10., 0., 0.]];
        assert_eq!(
            directed_distances(&source, &target, &|| false).unwrap(),
            vec![3., 4.]
        );
        assert!(directed_distances(&source, &[], &|| false).is_err());
    }
}
