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
pub struct KdTree {
    points: Vec<(Point, usize)>,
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
        Self::build(&mut entries, 0, stop)?;
        Ok(Self { points: entries })
    }

    fn build(
        entries: &mut [(Point, usize)],
        axis: usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        if entries.len() <= 1 {
            return Ok(());
        }
        tick(0, stop)?;
        let mid = entries.len() / 2;
        let (left, _, right) = entries.select_nth_unstable_by(mid, |a, b| {
            a.0[axis].total_cmp(&b.0[axis]).then(a.1.cmp(&b.1))
        });
        Self::build(left, (axis + 1) % 3, stop)?;
        Self::build(right, (axis + 1) % 3, stop)
    }

    /// Returns original index and Euclidean distance. Empty input returns None.
    pub fn nearest(
        &self,
        query: Point,
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<(usize, f64)>, String> {
        check(query)?;
        tick(0, stop)?;
        self.nearest_budgeted(query, &mut 0, stop)
    }

    fn nearest_budgeted(
        &self,
        query: Point,
        visits: &mut usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<(usize, f64)>, String> {
        check(query)?;
        let mut best = None;
        Self::search(&self.points, query, 0, &mut best, visits, stop)?;
        Ok(best.map(|(i, d): (usize, f64)| (i, d.sqrt())))
    }

    fn search(
        entries: &[(Point, usize)],
        query: Point,
        axis: usize,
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
        let d = distance2(query, p);
        if best.is_none_or(|(bi, bd)| d < bd || (d == bd && i < bi)) {
            *best = Some((i, d));
        }
        let delta = query[axis] - p[axis];
        let (near, far) = if delta < 0. {
            (&entries[..mid], &entries[mid + 1..])
        } else {
            (&entries[mid + 1..], &entries[..mid])
        };
        let next = (axis + 1) % 3;
        Self::search(near, query, next, best, visits, stop)?;
        if best.is_none_or(|(_, bd)| delta * delta <= bd) {
            Self::search(far, query, next, best, visits, stop)?;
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
    heap: BinaryHeap<Neighbor>,
    visits: &'a mut usize,
    stop: &'a dyn Fn() -> bool,
}

impl Neighborhood<'_> {
    fn search(&mut self, entries: &[(Point, usize)], axis: usize) -> Result<(), String> {
        if entries.is_empty() {
            return Ok(());
        }
        visit(self.visits, self.stop)?;
        let mid = entries.len() / 2;
        let (p, index) = entries[mid];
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
        let (near, far) = if delta < 0. {
            (&entries[..mid], &entries[mid + 1..])
        } else {
            (&entries[mid + 1..], &entries[..mid])
        };
        let next = (axis + 1) % 3;
        self.search(near, next)?;
        if self.heap.len() < self.k
            || self.heap.peek().is_some_and(|worst| delta * delta <= worst.squared)
        {
            self.search(far, next)?;
        }
        Ok(())
    }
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
        check(query)?;
        if k == 0 || k > MAX_NEIGHBORS || exclude.is_some_and(|i| i >= self.points.len()) {
            return Err("近傍点の設定が不正です。".into());
        }
        tick(0, stop)?;
        let mut search = Neighborhood {
            query,
            exclude,
            k,
            heap: BinaryHeap::with_capacity(k),
            visits,
            stop,
        };
        search.search(&self.points, 0)?;
        Ok(search
            .heap
            .into_sorted_vec()
            .into_iter()
            .map(|n| (n.index, n.squared.sqrt()))
            .collect())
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
        || distances.iter().any(|d| !d.is_finite() || *d < 0. || *d > 4e9)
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
    for (index, &point) in points.iter().enumerate() {
        tick(index, stop)?;
        let neighbors = tree.nearest_k_budgeted(point, k, Some(index), &mut visits, stop)?;
        distances.push(neighbors.iter().map(|(_, d)| d).sum::<f64>() / k as f64);
    }
    let mean = distances.iter().sum::<f64>() / distances.len() as f64;
    let variance = distances
        .iter()
        .map(|d| (d - mean).powi(2))
        .sum::<f64>()
        / distances.len() as f64;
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
        for k in 0..3 {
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
    for (i, &p) in points.iter().enumerate() {
        tick(i, stop)?;
        let neighbors = tree.nearest_k_budgeted(p, k, Some(i), &mut visits, stop)?;
        local.clear();
        local.push(p);
        local.extend(neighbors.into_iter().map(|(index, _)| points[index]));
        result.push(fit_plane(&local, stop)?.normal);
    }
    Ok(result)
}

pub fn plane_deviations(
    points: &[Point],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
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
            .map(|i| [(i % 100) as f64, ((i / 100) % 100) as f64, (i / 10_000) as f64])
            .collect();
        let start = Instant::now();
        let tree = KdTree::new(&points, &|| false).unwrap();
        let build = start.elapsed();
        let start = Instant::now();
        let mut visits = 0;
        for &p in &points {
            assert_eq!(tree.nearest_budgeted(p, &mut visits, &|| false).unwrap().unwrap().1, 0.);
        }
        let query = start.elapsed();
        let lower_bound = points.capacity() * std::mem::size_of::<Point>()
            + tree.points.capacity() * std::mem::size_of::<(Point, usize)>();
        println!(
            "points={} build={build:?} query={query:?} visits={visits} buffer_bytes={lower_bound} (not peak RSS)",
            points.len()
        );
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
