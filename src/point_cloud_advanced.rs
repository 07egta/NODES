//! Deterministic, bounded point-cloud segmentation and rigid registration.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//!
//! Standalone algorithms: no changes to graph values, I/O or the shared spatial index.
use crate::point_cloud::{KdTree, MAX_POINTS, Point};
use std::collections::{BTreeMap, VecDeque};

fn valid(points: &[Point]) -> Result<(), String> {
    if points.len() > MAX_POINTS
        || points
            .iter()
            .flatten()
            .any(|v| !v.is_finite() || v.abs() > 1e9)
    {
        return Err("点群の座標または点数が不正です。".into());
    }
    Ok(())
}
fn check_stop(stop: &dyn Fn() -> bool) -> Result<(), String> {
    if stop() {
        Err("点群処理を中断しました。".into())
    } else {
        Ok(())
    }
}
fn squared(a: Point, b: Point) -> f64 {
    (0..3).map(|j| (a[j] - b[j]).powi(2)).sum()
}
fn subtract(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn rotate(r: [[f64; 3]; 3], p: Point) -> Point {
    std::array::from_fn(|i| (0..3).map(|j| r[i][j] * p[j]).sum())
}
fn matmul(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}
const IDENTITY: [[f64; 3]; 3] = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];

/// Deterministic Euclidean connected components using a spatial grid.
/// Labels refer to input indices; noise is `None`. The minimum component size is
/// applied *after* connectivity, unlike density-reachability DBSCAN.
/// A maximum candidate-pair budget avoids unbounded dense-cell work.
pub fn euclidean_clusters(
    points: &[Point],
    radius: f64,
    min_points: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Option<usize>>, String> {
    valid(points)?;
    if !radius.is_finite()
        || !(1e-9..=1e9).contains(&radius)
        || min_points == 0
        || min_points > MAX_POINTS
    {
        return Err("クラスタ半径または最小点数が不正です。".into());
    }
    check_stop(stop)?;
    let mut cells: BTreeMap<[i64; 3], Vec<usize>> = BTreeMap::new();
    for (i, &p) in points.iter().enumerate() {
        if i % 1024 == 0 {
            check_stop(stop)?;
        }
        let key = p.map(|x| (x / radius).floor() as i64);
        cells.entry(key).or_default().push(i);
    }
    let mut labels = vec![None; points.len()];
    let mut seen = vec![false; points.len()];
    let mut queue = VecDeque::new();
    let mut component = Vec::new();
    let mut pairs = 0usize;
    let radius2 = radius * radius;
    let mut next_label = 0usize;
    for seed in 0..points.len() {
        if seen[seed] {
            continue;
        }
        seen[seed] = true;
        queue.push_back(seed);
        component.clear();
        while let Some(i) = queue.pop_front() {
            component.push(i);
            if component.len() % 256 == 0 {
                check_stop(stop)?;
            }
            let key = points[i].map(|x| (x / radius).floor() as i64);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let neighbor = [
                            key[0].checked_add(dx),
                            key[1].checked_add(dy),
                            key[2].checked_add(dz),
                        ];
                        let [Some(x), Some(y), Some(z)] = neighbor else {
                            continue;
                        };
                        if let Some(bucket) = cells.get(&[x, y, z]) {
                            for &j in bucket {
                                if seen[j] {
                                    continue;
                                }
                                pairs += 1;
                                if pairs > 200_000_000 {
                                    return Err("クラスタ探索の計算量上限に達しました。".into());
                                }
                                if pairs.is_multiple_of(4096) {
                                    check_stop(stop)?;
                                }
                                if squared(points[i], points[j]) <= radius2 {
                                    seen[j] = true;
                                    queue.push_back(j);
                                }
                            }
                        }
                    }
                }
            }
        }
        if component.len() >= min_points {
            for &i in &component {
                labels[i] = Some(next_label);
            }
            next_label += 1;
        }
    }
    Ok(labels)
}

/// Rigid point-to-point ICP transform maps source coordinates into target coordinates.
/// No scale adjustment, no reflection, no implicit coordinate system conversion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RigidTransform {
    pub rotation: [[f64; 3]; 3],
    pub translation: Point,
}
impl RigidTransform {
    pub fn identity() -> Self {
        Self {
            rotation: IDENTITY,
            translation: [0.; 3],
        }
    }
    pub fn apply(&self, p: Point) -> Point {
        add(rotate(self.rotation, p), self.translation)
    }
    fn compose(&self, prior: Self) -> Self {
        Self {
            rotation: matmul(self.rotation, prior.rotation),
            translation: add(rotate(self.rotation, prior.translation), self.translation),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IcpOptions {
    pub max_iterations: usize,
    pub correspondence_distance: f64,
    pub convergence_tolerance: f64,
    pub sample_stride: usize,
}
impl Default for IcpOptions {
    fn default() -> Self {
        Self {
            max_iterations: 40,
            correspondence_distance: 1.,
            convergence_tolerance: 1e-7,
            sample_stride: 1,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IcpTermination {
    Converged,
    MaxIterations,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IcpResult {
    pub transform: RigidTransform,
    pub rmse: f64,
    pub correspondences: usize,
    pub iterations: usize,
    pub termination: IcpTermination,
}

// Horn's quaternion least-squares rotation (dominant eigenvector of a 4x4
// symmetric matrix). Centered coordinates and deterministic sign remove large
// world-coordinate cancellation and eigenvector sign ambiguity.
fn rigid_fit(pairs: &[(Point, Point)]) -> Result<RigidTransform, String> {
    if pairs.len() < 3 {
        return Err("ICPの対応点が3点未満です。".into());
    }
    let n = pairs.len() as f64;
    let a0 = pairs[0].0;
    let b0 = pairs[0].1;
    let mut ma = [0.; 3];
    let mut mb = [0.; 3];
    for &(a, b) in pairs {
        for j in 0..3 {
            ma[j] += (a[j] - a0[j]) / n;
            mb[j] += (b[j] - b0[j]) / n;
        }
    }
    let mut h = [[0.; 3]; 3];
    for &(a, b) in pairs {
        for i in 0..3 {
            for j in 0..3 {
                h[i][j] += ((a[i] - a0[i]) - ma[i]) * ((b[j] - b0[j]) - mb[j]) / n;
            }
        }
    }
    let scatter = (0..3).map(|i| h[i][i].abs()).sum::<f64>();
    let energy = h.iter().flatten().map(|v| v * v).sum::<f64>();
    if !energy.is_finite() || energy <= 1e-24 || scatter + energy == 0. {
        return Err("ICPの対応点が退化しています。".into());
    }
    // Reject collinear source samples with an independent cross product.
    let pa = pairs[0].0;
    let mut best = [0.; 3];
    for &(p, _) in pairs.iter().skip(1) {
        let d = subtract(p, pa);
        if squared(d, [0.; 3]) > squared(best, [0.; 3]) {
            best = d;
        }
    }
    let scale = squared(best, [0.; 3]);
    if scale <= 1e-24 {
        return Err("ICPの対応点が一致しています。".into());
    }
    let mut spread = 0.0_f64;
    for &(p, _) in pairs.iter().skip(1) {
        let d = subtract(p, pa);
        let cross = [
            best[1] * d[2] - best[2] * d[1],
            best[2] * d[0] - best[0] * d[2],
            best[0] * d[1] - best[1] * d[0],
        ];
        spread = spread.max(squared(cross, [0.; 3]));
    }
    if spread <= scale * scale * 1e-16 {
        return Err("ICPの対応点がほぼ一直線です。".into());
    }
    let s = h;
    let trace = s[0][0] + s[1][1] + s[2][2];
    let mut qmat = [
        [
            trace,
            s[1][2] - s[2][1],
            s[2][0] - s[0][2],
            s[0][1] - s[1][0],
        ],
        [
            s[1][2] - s[2][1],
            s[0][0] - s[1][1] - s[2][2],
            s[0][1] + s[1][0],
            s[0][2] + s[2][0],
        ],
        [
            s[2][0] - s[0][2],
            s[0][1] + s[1][0],
            -s[0][0] + s[1][1] - s[2][2],
            s[1][2] + s[2][1],
        ],
        [
            s[0][1] - s[1][0],
            s[0][2] + s[2][0],
            s[1][2] + s[2][1],
            -s[0][0] - s[1][1] + s[2][2],
        ],
    ];
    let scale = qmat.iter().flatten().map(|v| v.abs()).fold(0., f64::max);
    for row in &mut qmat {
        for v in row {
            *v /= scale;
        }
    }
    // Jacobi eigenvectors, largest eigenvalue. No dependency changes.
    let mut eig = [[0.; 4]; 4];
    for (i, row) in eig.iter_mut().enumerate() {
        row[i] = 1.;
    }
    for _ in 0..80 {
        let mut p = 0;
        let mut q = 1;
        let mut maximum = 0.;
        for (i, row) in qmat.iter().enumerate() {
            for (j, value) in row.iter().enumerate().skip(i + 1) {
                if value.abs() > maximum {
                    maximum = value.abs();
                    p = i;
                    q = j;
                }
            }
        }
        if maximum < 1e-14 {
            break;
        }
        let tau = (qmat[q][q] - qmat[p][p]) / (2. * qmat[p][q]);
        let t = if tau >= 0. {
            1. / (tau + (1. + tau * tau).sqrt())
        } else {
            -1. / (-tau + (1. + tau * tau).sqrt())
        };
        let c = 1. / (1. + t * t).sqrt();
        let sn = t * c;
        let app = qmat[p][p];
        let aqq = qmat[q][q];
        let apq = qmat[p][q];
        qmat[p][p] = app - t * apq;
        qmat[q][q] = aqq + t * apq;
        qmat[p][q] = 0.;
        qmat[q][p] = 0.;
        for k in 0..4 {
            if k != p && k != q {
                let akp = qmat[k][p];
                let akq = qmat[k][q];
                qmat[k][p] = c * akp - sn * akq;
                qmat[p][k] = qmat[k][p];
                qmat[k][q] = sn * akp + c * akq;
                qmat[q][k] = qmat[k][q];
            }
        }
        for row in &mut eig {
            let vp = row[p];
            let vq = row[q];
            row[p] = c * vp - sn * vq;
            row[q] = sn * vp + c * vq;
        }
    }
    let mut idx = 0usize;
    for i in 1..4 {
        if qmat[i][i] > qmat[idx][idx] {
            idx = i;
        }
    }
    let mut q = [eig[0][idx], eig[1][idx], eig[2][idx], eig[3][idx]];
    if q[0] < 0. {
        for v in &mut q {
            *v = -*v;
        }
    }
    let [w, x, y, z] = q;
    let rotation = [
        [
            1. - 2. * (y * y + z * z),
            2. * (x * y - z * w),
            2. * (x * z + y * w),
        ],
        [
            2. * (x * y + z * w),
            1. - 2. * (x * x + z * z),
            2. * (y * z - x * w),
        ],
        [
            2. * (x * z - y * w),
            2. * (y * z + x * w),
            1. - 2. * (x * x + y * y),
        ],
    ];
    let ca = add(a0, ma);
    let cb = add(b0, mb);
    Ok(RigidTransform {
        rotation,
        translation: subtract(cb, rotate(rotation, ca)),
    })
}

/// Bounded deterministic point-to-point ICP. Requires a reasonable initial pose.
/// A correspondence distance rejects unrelated scans; sampled source selection is
/// stable. Re-estimates matches after the final update for a truthful final RMSE.
pub fn register_icp(
    source: &[Point],
    target: &[Point],
    initial: RigidTransform,
    options: IcpOptions,
    stop: &dyn Fn() -> bool,
) -> Result<IcpResult, String> {
    valid(source)?;
    valid(target)?;
    if source.len() < 3
        || target.len() < 3
        || !(1..=100).contains(&options.max_iterations)
        || !options.correspondence_distance.is_finite()
        || !(1e-9..=1e9).contains(&options.correspondence_distance)
        || !options.convergence_tolerance.is_finite()
        || !(0. ..=1.).contains(&options.convergence_tolerance)
        || options.sample_stride == 0
        || options.sample_stride > source.len()
        || source.len().div_ceil(options.sample_stride) > 100_000
        || initial
            .rotation
            .iter()
            .flatten()
            .chain(initial.translation.iter())
            .any(|v| !v.is_finite())
    {
        return Err("ICPの設定または入力点群が不正です。".into());
    }
    // A supplied initial transform must be a proper rotation, not a reflection or scale.
    for i in 0..3 {
        for j in 0..3 {
            let dot = (0..3)
                .map(|k| initial.rotation[k][i] * initial.rotation[k][j])
                .sum::<f64>();
            if (dot - if i == j { 1. } else { 0. }).abs() > 1e-6 {
                return Err("ICPの初期回転行列が直交行列ではありません。".into());
            }
        }
    }
    let r = initial.rotation;
    let determinant = r[0][0] * (r[1][1] * r[2][2] - r[1][2] * r[2][1])
        - r[0][1] * (r[1][0] * r[2][2] - r[1][2] * r[2][0])
        + r[0][2] * (r[1][0] * r[2][1] - r[1][1] * r[2][0]);
    if (determinant - 1.).abs() > 1e-6 {
        return Err("ICPの初期回転に反転が含まれています。".into());
    }
    let queries = source.len().div_ceil(options.sample_stride);
    if queries * (options.max_iterations + 1) > 5_000_000 {
        return Err(
            "ICPの対応点探索予算を超えています。サンプリング間隔を増やしてください。".into(),
        );
    }
    check_stop(stop)?;
    let tree = KdTree::new(target, stop)?;
    let mut current = initial;
    let max2 = options.correspondence_distance * options.correspondence_distance;
    let mut previous = f64::INFINITY;
    let mut termination = IcpTermination::MaxIterations;
    let mut iterations = 0;
    let mut pairs = Vec::with_capacity(source.len().div_ceil(options.sample_stride));
    for iteration in 0..options.max_iterations {
        check_stop(stop)?;
        pairs.clear();
        let mut err = 0.;
        for (sample, &p) in source.iter().step_by(options.sample_stride).enumerate() {
            if sample % 256 == 0 {
                check_stop(stop)?;
            }
            let transformed = current.apply(p);
            let Some((j, d)) = tree.nearest(transformed, stop)? else {
                continue;
            };
            if d * d <= max2 {
                pairs.push((transformed, target[j]));
                err += d * d;
            }
        }
        if pairs.len() < 3 {
            return Err(
                "ICPの有効対応点が3点未満です。初期姿勢または閾値を確認してください。".into(),
            );
        }
        let error = (err / pairs.len() as f64).sqrt();
        if (previous - error).abs() <= options.convergence_tolerance && iteration > 0 {
            termination = IcpTermination::Converged;
            iterations = iteration + 1;
            break;
        }
        previous = error;
        let delta = rigid_fit(&pairs)?;
        current = delta.compose(current);
        iterations = iteration + 1;
    }
    // Report metrics *after* the last transform rather than before the update.
    let mut count = 0;
    let mut sum = 0.;
    for (sample, &p) in source.iter().step_by(options.sample_stride).enumerate() {
        if sample % 256 == 0 {
            check_stop(stop)?;
        }
        let Some((_, d)) = tree.nearest(current.apply(p), stop)? else {
            continue;
        };
        if d * d <= max2 {
            count += 1;
            sum += d * d;
        }
    }
    if count < 3 {
        return Err("ICPの最終対応点が不足しています。".into());
    }
    let rmse = (sum / count as f64).sqrt();
    Ok(IcpResult {
        transform: current,
        rmse,
        correspondences: count,
        iterations,
        termination,
    })
}

/// Reproducible dominant-plane detection using bounded deterministic RANSAC.
/// Outputs a PCA-refined plane and indices of its final inliers.
/// Input indices retain the original cloud's order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaneDetectionOptions {
    pub distance_tolerance: f64,
    pub hypotheses: usize,
    pub sample_stride: usize,
    pub min_inliers: usize,
}
impl Default for PlaneDetectionOptions {
    fn default() -> Self {
        Self {
            distance_tolerance: 0.01,
            hypotheses: 128,
            sample_stride: 1,
            min_inliers: 30,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct DetectedPlane {
    pub plane: crate::point_cloud::PlaneFit,
    pub inliers: Vec<usize>,
}
fn point_plane_distance(p: Point, origin: Point, normal: Point) -> f64 {
    (0..3)
        .map(|j| (p[j] - origin[j]) * normal[j])
        .sum::<f64>()
        .abs()
}
fn sample_next(state: &mut u64, modulus: usize) -> usize {
    *state ^= *state >> 12;
    *state ^= *state << 25;
    *state ^= *state >> 27;
    ((*state).wrapping_mul(2685821657736338717) % modulus as u64) as usize
}
pub fn detect_dominant_plane(
    points: &[Point],
    options: PlaneDetectionOptions,
    stop: &dyn Fn() -> bool,
) -> Result<DetectedPlane, String> {
    valid(points)?;
    if points.len() < 3
        || !(1e-9..=1e9).contains(&options.distance_tolerance)
        || !(1..=512).contains(&options.hypotheses)
        || options.sample_stride == 0
        || options.sample_stride > points.len()
        || points.len().div_ceil(options.sample_stride) > 100_000
        || options.min_inliers < 3
        || options.min_inliers > points.len()
    {
        return Err("平面検出の設定または点数が不正です。".into());
    }
    check_stop(stop)?;
    let samples: Vec<usize> = (0..points.len()).step_by(options.sample_stride).collect();
    if samples.len() < 3 {
        return Err("平面検出のサンプル点が不足しています。".into());
    }
    let mut state = 0x9e3779b97f4a7c15_u64;
    let mut winner = None;
    let mut best_count = 0usize;
    let mut best_error = f64::INFINITY;
    for _hypothesis in 0..options.hypotheses {
        check_stop(stop)?;
        let ia = samples[sample_next(&mut state, samples.len())];
        let ib = samples[sample_next(&mut state, samples.len())];
        let ic = samples[sample_next(&mut state, samples.len())];
        if ia == ib || ia == ic || ib == ic {
            continue;
        }
        let origin = points[ia];
        let u = subtract(points[ib], origin);
        let v = subtract(points[ic], origin);
        let mut normal = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let magnitude = squared(normal, [0.; 3]).sqrt();
        let length = squared(u, [0.; 3]) * squared(v, [0.; 3]);
        if !magnitude.is_finite() || magnitude <= 1e-10 * length.sqrt() {
            continue;
        }
        for value in &mut normal {
            *value /= magnitude;
        }
        let mut count = 0usize;
        let mut error = 0.;
        for (i, &idx) in samples.iter().enumerate() {
            if i % 1024 == 0 {
                check_stop(stop)?;
            }
            let d = point_plane_distance(points[idx], origin, normal);
            if d <= options.distance_tolerance {
                count += 1;
                error += d * d;
            }
        }
        if count > best_count || (count == best_count && error < best_error) {
            winner = Some((origin, normal));
            best_count = count;
            best_error = error;
        }
    }
    let (origin, normal) = winner.ok_or("平面候補を検出できません。")?;
    let mut inliers = Vec::new();
    for (i, &p) in points.iter().enumerate() {
        if i % 1024 == 0 {
            check_stop(stop)?;
        }
        if point_plane_distance(p, origin, normal) <= options.distance_tolerance {
            inliers.push(i);
        }
    }
    if inliers.len() < options.min_inliers {
        return Err("平面の支持点数が不足しています。".into());
    }
    let selected: Vec<_> = inliers.iter().map(|&i| points[i]).collect();
    let plane = crate::point_cloud::fit_plane(&selected, stop)?;
    let mut final_inliers = Vec::new();
    for (i, &p) in points.iter().enumerate() {
        if i % 1024 == 0 {
            check_stop(stop)?;
        }
        if point_plane_distance(p, plane.origin, plane.normal) <= options.distance_tolerance {
            final_inliers.push(i);
        }
    }
    if final_inliers.len() < options.min_inliers {
        return Err("平面の再推定後に支持点が不足しました。".into());
    }
    Ok(DetectedPlane {
        plane,
        inliers: final_inliers,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separates_clusters_and_filters_noise() {
        let pts = [
            [0., 0., 0.],
            [0.2, 0., 0.],
            [5., 0., 0.],
            [5.1, 0., 0.],
            [100., 0., 0.],
        ];
        assert_eq!(
            euclidean_clusters(&pts, 0.3, 2, &|| false).unwrap(),
            vec![Some(0), Some(0), Some(1), Some(1), None]
        );
        assert!(euclidean_clusters(&pts, 0.3, 2, &|| true).is_err());
        assert!(euclidean_clusters(&[[f64::NAN, 0., 0.]], 1., 1, &|| false).is_err());
        assert_eq!(euclidean_clusters(&[], 1., 1, &|| false).unwrap(), vec![]);
    }
    #[test]
    fn plane_detection_rejects_outliers_and_is_repeatable() {
        let mut pts: Vec<Point> = (0..200)
            .map(|i| {
                [
                    (i % 20) as f64,
                    (i / 20) as f64,
                    0.003 * ((i % 5) as f64 - 2.),
                ]
            })
            .collect();
        pts.extend((0..20).map(|i| [(i % 5) as f64, (i / 5) as f64, 10. + i as f64]));
        let options = PlaneDetectionOptions {
            distance_tolerance: 0.02,
            hypotheses: 128,
            sample_stride: 1,
            min_inliers: 150,
        };
        let result = detect_dominant_plane(&pts, options, &|| false).unwrap();
        assert_eq!(result.inliers.len(), 200);
        assert_eq!(
            result,
            detect_dominant_plane(&pts, options, &|| false).unwrap()
        );
        assert!(detect_dominant_plane(&pts, options, &|| true).is_err());
    }
    #[test]
    fn icp_recovers_small_translation() {
        let target: Vec<Point> = (0..30)
            .map(|i| {
                let x = (i % 5) as f64;
                let y = (i / 5) as f64;
                [x * 3., y * 2., ((i * i + 3 * i) % 7) as f64 * 0.7]
            })
            .collect();
        let source: Vec<Point> = target.iter().map(|&p| add(p, [0.2, -0.1, 0.15])).collect();
        let result = register_icp(
            &source,
            &target,
            RigidTransform::identity(),
            IcpOptions {
                correspondence_distance: 0.6,
                ..IcpOptions::default()
            },
            &|| false,
        )
        .unwrap();
        assert!(result.rmse < 1e-6, "{:?}", result);
        for &p in &source {
            let q = result.transform.apply(p);
            assert!(target.iter().any(|&t| squared(t, q) < 1e-10));
        }
    }
    #[test]
    fn rigid_fit_recovers_rotation_and_translation() {
        let a: Vec<Point> = (0..12)
            .map(|i| {
                [
                    (i % 4) as f64 * 4.,
                    (i / 4) as f64 * 3.,
                    ((i * 7) % 5) as f64,
                ]
            })
            .collect();
        let angle = 0.35_f64;
        let (sin, cos) = angle.sin_cos();
        let b: Vec<Point> = a
            .iter()
            .map(|&p| {
                [
                    cos * p[0] - sin * p[1] + 1.,
                    sin * p[0] + cos * p[1] - 2.,
                    p[2] + 0.5,
                ]
            })
            .collect();
        let pairs: Vec<_> = a.iter().zip(&b).map(|(&x, &y)| (x, y)).collect();
        let transform = rigid_fit(&pairs).unwrap();
        for (&a, &b) in a.iter().zip(&b) {
            assert!(squared(transform.apply(a), b) < 1e-18, "{:?}", transform);
        }
    }
    #[test]
    fn icp_handles_noisy_and_invalid_inputs() {
        let target: Vec<Point> = (0..30)
            .map(|i| [(i % 5) as f64 * 5., (i / 5) as f64 * 5., (i % 3) as f64])
            .collect();
        let source: Vec<Point> = target
            .iter()
            .enumerate()
            .map(|(i, &p)| add(p, [0.1 + (i % 3) as f64 * 0.001, 0.03, -0.06]))
            .collect();
        let fitted = register_icp(
            &source,
            &target,
            RigidTransform::identity(),
            IcpOptions {
                correspondence_distance: 0.8,
                ..IcpOptions::default()
            },
            &|| false,
        )
        .unwrap();
        assert!(fitted.rmse < 0.01);
        assert!(
            register_icp(
                &source,
                &target,
                RigidTransform::identity(),
                IcpOptions::default(),
                &|| true
            )
            .is_err()
        );
        assert!(
            register_icp(
                &source,
                &target,
                RigidTransform::identity(),
                IcpOptions {
                    sample_stride: 0,
                    ..IcpOptions::default()
                },
                &|| false
            )
            .is_err()
        );
        assert!(
            register_icp(
                &source,
                &target,
                RigidTransform {
                    rotation: [[2., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
                    translation: [0.; 3]
                },
                IcpOptions::default(),
                &|| false
            )
            .is_err()
        );
        assert!(
            register_icp(
                &[[0.; 3], [1., 0., 0.], [2., 0., 0.]],
                &[[0.; 3], [1., 0., 0.], [2., 0., 0.]],
                RigidTransform::identity(),
                IcpOptions::default(),
                &|| false
            )
            .is_err()
        );
    }
}
