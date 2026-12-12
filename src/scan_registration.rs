//! Robust scan registration, independent of graph values and the point-cloud index.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//! All distances are in input units. Poses map source into reference coordinates.
use crate::point_cloud::{KdTree, MAX_POINTS, Point};
use std::cell::Cell;

const CANCELLED: &str = "点群位置合わせを中断しました。";
const MAX_SCANS: usize = 32;
const MAX_BATCH_POINTS: usize = 4_000_000;
// The current KD API polls at entry and every 256 visited nodes. Count all
// callbacks (including entry) conservatively across all hypotheses and scans.
const MAX_SEARCH_POLLS: usize = 2_000_000;

const IDENTITY: [[f64; 3]; 3] = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];

fn add(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}
fn mul(a: Point, s: f64) -> Point {
    a.map(|v| v * s)
}
fn dot(a: Point, b: Point) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}
fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: Point) -> f64 {
    dot(a, a).sqrt()
}
fn rotate(r: [[f64; 3]; 3], p: Point) -> Point {
    r.map(|row| dot(row, p))
}
fn valid_point(p: Point) -> bool {
    p.iter().all(|v| v.is_finite() && v.abs() <= 1e9)
}
fn check_stop(stop: &dyn Fn() -> bool) -> Result<(), String> {
    if stop() {
        Err(CANCELLED.into())
    } else {
        Ok(())
    }
}
fn validate_cloud(points: &[Point], stop: &dyn Fn() -> bool) -> Result<(), String> {
    if !(3..=MAX_POINTS).contains(&points.len()) {
        return Err("位置合わせには3〜100万点が必要です。".into());
    }
    for (i, &p) in points.iter().enumerate() {
        if i.is_multiple_of(256) {
            check_stop(stop)?;
        }
        if !valid_point(p) {
            return Err("点群の座標が不正です。".into());
        }
    }
    Ok(())
}

/// Proper rigid transformation. Matrix is row-major; no scale or reflection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScanPose {
    pub rotation: [[f64; 3]; 3],
    pub translation: Point,
}
impl ScanPose {
    pub fn identity() -> Self {
        Self {
            rotation: IDENTITY,
            translation: [0.; 3],
        }
    }

    pub fn apply(&self, p: Point) -> Point {
        add(rotate(self.rotation, p), self.translation)
    }

    pub fn is_proper(&self) -> bool {
        let r = self.rotation;
        r.iter()
            .flatten()
            .chain(self.translation.iter())
            .all(|v| v.is_finite())
            && (0..3).all(|i| {
                (0..3).all(|j| (dot(r[i], r[j]) - if i == j { 1. } else { 0. }).abs() <= 1e-8)
            })
            && (dot(r[0], cross(r[1], r[2])) - 1.).abs() <= 1e-8
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LandmarkFit {
    pub pose: ScanPose,
    pub rmse: f64,
    pub max_error: f64,
}

// One-sided Jacobi SVD of the centered 3x3 cross covariance. Columns of B
// become orthogonal, while V accumulates the right singular vectors. Construct
// proper oriented frames from the two largest singular directions; dropping
// the smallest direction's sign is the proper-rotation Kabsch correction.
// Unlike an absolute covariance cutoff, the rank test is relative to scale.
fn proper_rotation(mut b: [Point; 3]) -> Result<[[f64; 3]; 3], String> {
    let scale = b.iter().flatten().map(|v| v.abs()).fold(0., f64::max);
    if !scale.is_finite() || scale == 0. {
        return Err("対応点の分布が退化しています。".into());
    }
    for col in &mut b {
        *col = col.map(|x| x / scale);
    }
    let mut v = IDENTITY;
    for _ in 0..32 {
        let mut changed = false;
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            let alpha = dot(b[p], b[p]);
            let beta = dot(b[q], b[q]);
            let gamma = dot(b[p], b[q]);
            if gamma.abs() <= 1e-14 * (alpha * beta).sqrt() {
                continue;
            }
            let tau = (beta - alpha) / (2. * gamma);
            let t = tau.signum() / (tau.abs() + tau.hypot(1.));
            let c = 1. / t.hypot(1.);
            let s = t * c;
            let bp = b[p];
            let bq = b[q];
            b[p] = sub(mul(bp, c), mul(bq, s));
            b[q] = add(mul(bp, s), mul(bq, c));
            let vp = v[p];
            let vq = v[q];
            v[p] = sub(mul(vp, c), mul(vq, s));
            v[q] = add(mul(vp, s), mul(vq, c));
            changed = true;
        }
        if !changed {
            break;
        }
    }
    let mut order = [0, 1, 2];
    order.sort_by(|&i, &j| norm(b[j]).total_cmp(&norm(b[i])));
    let [i, j, _] = order;
    let a = norm(b[i]);
    let second = norm(b[j]);
    if a == 0. || second <= a * 1e-10 {
        return Err("対応点がほぼ一直線または同一点です。".into());
    }
    let u0 = mul(b[i], 1. / a);
    let u1 = mul(b[j], 1. / second);
    if dot(u0, u1).abs() > 1e-10 {
        return Err("位置合わせの特異値分解が収束しませんでした。".into());
    }
    let u = [u0, u1, cross(u0, u1)];
    let w = [v[i], v[j], cross(v[i], v[j])];
    Ok(std::array::from_fn(|row| {
        std::array::from_fn(|col| (0..3).map(|k| w[k][row] * u[k][col]).sum())
    }))
}

fn fit_pairs(pairs: &[(Point, Point)], stop: &dyn Fn() -> bool) -> Result<ScanPose, String> {
    if pairs.len() < 3 {
        return Err("対応点が3点未満です。".into());
    }
    let (a0, b0) = pairs[0];
    let n = pairs.len() as f64;
    let (mut a, mut b) = ([0.; 3], [0.; 3]);
    for (i, &(p, q)) in pairs.iter().enumerate() {
        if i.is_multiple_of(256) {
            check_stop(stop)?;
        }
        a = add(a, mul(sub(p, a0), 1. / n));
        b = add(b, mul(sub(q, b0), 1. / n));
    }
    let mut h = [[0.; 3]; 3];
    for (i, &(p, q)) in pairs.iter().enumerate() {
        if i.is_multiple_of(256) {
            check_stop(stop)?;
        }
        let x = sub(sub(p, a0), a);
        let y = sub(sub(q, b0), b);
        for (column, value) in h.iter_mut().zip(y) {
            *column = add(*column, mul(x, value / n));
        }
    }
    let rotation = proper_rotation(h)?;
    let pose = ScanPose {
        rotation,
        translation: sub(add(b0, b), rotate(rotation, add(a0, a))),
    };
    if !pose.is_proper() {
        return Err("正しい剛体変換を計算できませんでした。".into());
    }
    Ok(pose)
}

/// Manually picked corresponding points, in matching order. Returns residuals
/// across ALL supplied landmarks, including inconsistent picks. No hidden
/// rejection, scale adjustment or reflection. Use as an ICP initial pose.
pub fn fit_landmarks(
    source: &[Point],
    reference: &[Point],
    stop: &dyn Fn() -> bool,
) -> Result<LandmarkFit, String> {
    if source.len() != reference.len() {
        return Err("対応点の数を一致させてください。".into());
    }
    validate_cloud(source, stop)?;
    validate_cloud(reference, stop)?;
    let mut pairs = Vec::with_capacity(source.len());
    for (i, (&p, &q)) in source.iter().zip(reference).enumerate() {
        if i.is_multiple_of(256) {
            check_stop(stop)?;
        }
        pairs.push((p, q));
    }
    let pose = fit_pairs(&pairs, stop)?;
    let mut sum = 0.;
    let mut max_error: f64 = 0.;
    for (i, &(p, q)) in pairs.iter().enumerate() {
        if i.is_multiple_of(256) {
            check_stop(stop)?;
        }
        let d = norm(sub(pose.apply(p), q));
        sum += d * d;
        max_error = max_error.max(d);
    }
    Ok(LandmarkFit {
        pose,
        rmse: (sum / pairs.len() as f64).sqrt(),
        max_error,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RegistrationOptions {
    /// Maximum correspondence distance, in input units.
    pub max_distance: f64,
    /// Fixed fraction of sampled source points used by the trimmed objective.
    pub trim_fraction: f64,
    /// Minimum fraction of sampled source points passing the distance gate.
    pub min_overlap: f64,
    /// Maximum point displacement bound for convergence, in input units.
    pub motion_tolerance: f64,
    /// Search 24 proper axis permutations with robust center translation.
    pub search_orientations: bool,
    pub coarse_samples: usize,
    pub fine_samples: usize,
    pub coarse_iterations: usize,
    pub fine_iterations: usize,
}
impl Default for RegistrationOptions {
    fn default() -> Self {
        Self {
            max_distance: 1.,
            trim_fraction: 0.8,
            min_overlap: 0.5,
            motion_tolerance: 1e-6,
            search_orientations: true,
            coarse_samples: 512,
            fine_samples: 8_000,
            coarse_iterations: 8,
            fine_iterations: 24,
        }
    }
}
impl RegistrationOptions {
    fn validate(self) -> Result<(), String> {
        if !(1e-9..=1e9).contains(&self.max_distance)
            || !(0.25..=1.).contains(&self.trim_fraction)
            || !(0.05..=1.).contains(&self.min_overlap)
            || !(1e-12..=1e9).contains(&self.motion_tolerance)
            || !(3..=4096).contains(&self.coarse_samples)
            || !(self.coarse_samples..=100_000).contains(&self.fine_samples)
            || !(1..=32).contains(&self.coarse_iterations)
            || !(1..=100).contains(&self.fine_iterations)
        {
            return Err("点群位置合わせの設定が範囲外です。".into());
        }
        Ok(())
    }
}

/// Distances refer to nearest sampled reference POINTS, not a CAD surface.
/// The gate stats include every in-range match; trimmed stats only the closest
/// fixed fraction. Clipped RMSE assigns max_distance to missing objective slots
/// so a hypothesis cannot improve its score just by losing correspondence.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RegistrationMetrics {
    pub samples: usize,
    pub gated: usize,
    pub used: usize,
    pub gate_rmse: f64,
    pub trimmed_rmse: f64,
    pub clipped_rmse: f64,
    pub max_used_distance: f64,
}
impl RegistrationMetrics {
    pub fn overlap(&self) -> f64 {
        self.gated as f64 / self.samples as f64
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegistrationEnd {
    Converged,
    IterationLimit,
    Stalled,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RegistrationResult {
    pub pose: ScanPose,
    pub metrics: RegistrationMetrics,
    pub end: RegistrationEnd,
    /// Iterations in the winning fine refinement, not all hypotheses.
    pub fine_iterations: usize,
    pub nearest_queries: usize,
    pub search_polls: usize,
}
#[derive(Clone, Copy, Debug)]
pub struct ScanInput<'a> {
    pub points: &'a [Point],
    pub initial: Option<ScanPose>,
}

#[derive(Default)]
struct SearchBudget {
    queries: Cell<usize>,
    polls: Cell<usize>,
}
impl SearchBudget {
    fn nearest(
        &self,
        tree: &KdTree,
        p: Point,
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<(usize, f64)>, String> {
        self.queries.set(self.queries.get() + 1);
        let result = tree.nearest(p, &|| {
            self.polls.set(self.polls.get() + 1);
            self.polls.get() > MAX_SEARCH_POLLS || stop()
        });
        if self.polls.get() > MAX_SEARCH_POLLS {
            return Err(
                "点群位置合わせの探索予算を超えました。サンプル数を減らしてください。".into(),
            );
        }
        result
    }
}

fn sample(points: &[Point], max: usize) -> Vec<Point> {
    let n = points.len().min(max);
    (0..n)
        .map(|i| points[(i as u64 * points.len() as u64 / n as u64) as usize])
        .collect()
}
fn center(points: &[Point]) -> Point {
    let origin = points[0];
    let n = points.len() as f64;
    add(
        origin,
        points
            .iter()
            .fold([0.; 3], |acc, &p| add(acc, mul(sub(p, origin), 1. / n))),
    )
}
// A bounded Weiszfeld-style center estimate reduces the leverage of distant
// outliers when generating translation hypotheses. It is not an overlap oracle.
fn robust_center(points: &[Point], stop: &dyn Fn() -> bool) -> Result<Point, String> {
    let mut c = center(points);
    for _ in 0..12 {
        check_stop(stop)?;
        let mut sum = [0.; 3];
        let mut weights = 0.;
        for &p in points {
            let d = sub(p, c);
            let w = 1. / norm(d).max(1e-9);
            sum = add(sum, mul(d, w));
            weights += w;
        }
        c = add(c, mul(sum, 1. / weights));
    }
    Ok(c)
}
fn seeds(
    initial: Option<ScanPose>,
    source: &[Point],
    target_center: Point,
    options: RegistrationOptions,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<ScanPose>, String> {
    let mut result = vec![initial.unwrap_or_else(ScanPose::identity)];
    if options.search_orientations {
        let sc = robust_center(source, stop)?;
        for perm in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            for sx in [-1., 1.] {
                for sy in [-1., 1.] {
                    for sz in [-1., 1.] {
                        let mut r = [[0.; 3]; 3];
                        for (row, sign) in [sx, sy, sz].into_iter().enumerate() {
                            r[row][perm[row]] = sign;
                        }
                        if dot(r[0], cross(r[1], r[2])) > 0. {
                            result.push(ScanPose {
                                rotation: r,
                                translation: sub(target_center, rotate(r, sc)),
                            });
                        }
                    }
                }
            }
        }
    }
    Ok(result)
}

#[derive(Clone, Copy)]
struct Match {
    source: usize,
    target: usize,
    distance: f64,
}
struct Reference<'a> {
    points: &'a [Point],
    tree: KdTree,
    center: Point,
}
struct Work<'a, 'b> {
    reference: &'a Reference<'b>,
    options: RegistrationOptions,
    budget: &'a SearchBudget,
    stop: &'a dyn Fn() -> bool,
}
impl Work<'_, '_> {
    fn evaluate(
        &self,
        source: &[Point],
        pose: ScanPose,
        matches: &mut Vec<Match>,
    ) -> Result<Option<RegistrationMetrics>, String> {
        matches.clear();
        let gate = self.options.max_distance;
        for (i, &p) in source.iter().enumerate() {
            if i.is_multiple_of(256) {
                check_stop(self.stop)?;
            }
            let q = pose.apply(p);
            // Queries outside the existing KD domain are counted as misses,
            // not clamped or reported as an accurate correspondence.
            if !valid_point(q) {
                continue;
            }
            if let Some((j, d)) = self.budget.nearest(&self.reference.tree, q, self.stop)?
                && d <= gate
            {
                matches.push(Match {
                    source: i,
                    target: j,
                    distance: d,
                });
            }
        }
        let gated = matches.len();
        let required = ((source.len() as f64 * self.options.min_overlap).ceil() as usize).max(3);
        if gated < required {
            return Ok(None);
        }
        let gate_sum = matches.iter().map(|m| m.distance.powi(2)).sum::<f64>();
        let desired = ((source.len() as f64 * self.options.trim_fraction).ceil() as usize).max(3);
        let used = desired.min(gated);
        // Sorting has deterministic tie breaks, including duplicate coordinates.
        matches.sort_unstable_by(|a, b| {
            a.distance
                .total_cmp(&b.distance)
                .then(a.source.cmp(&b.source))
                .then(a.target.cmp(&b.target))
        });
        matches.truncate(used);
        let sum = matches.iter().map(|m| m.distance.powi(2)).sum::<f64>();
        Ok(Some(RegistrationMetrics {
            samples: source.len(),
            gated,
            used,
            gate_rmse: (gate_sum / gated as f64).sqrt(),
            trimmed_rmse: (sum / used as f64).sqrt(),
            clipped_rmse: ((sum + (desired - used) as f64 * gate * gate) / desired as f64).sqrt(),
            max_used_distance: matches[used - 1].distance,
        }))
    }

    fn refine(
        &self,
        source: &[Point],
        seed: ScanPose,
        iterations: usize,
    ) -> Result<Option<Refinement>, String> {
        let c = center(source);
        let radius = source.iter().map(|&p| norm(sub(p, c))).fold(0., f64::max);
        let mut matches = Vec::with_capacity(source.len());
        let mut pairs = Vec::with_capacity(source.len());
        let Some(mut metrics) = self.evaluate(source, seed, &mut matches)? else {
            return Ok(None);
        };
        let mut pose = seed;
        for i in 0..iterations {
            check_stop(self.stop)?;
            pairs.clear();
            pairs.extend(
                matches
                    .iter()
                    .map(|m| (source[m.source], self.reference.points[m.target])),
            );
            // A rank-deficient hypothesis cannot establish a unique rotation.
            let next = match fit_pairs(&pairs, self.stop) {
                Ok(next) => next,
                Err(err) if err == CANCELLED => return Err(err),
                Err(_) => return Ok(None),
            };
            let matrix_delta = pose
                .rotation
                .iter()
                .flatten()
                .zip(next.rotation.iter().flatten())
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f64>()
                .sqrt();
            let motion = norm(sub(next.apply(c), pose.apply(c))) + matrix_delta * radius;
            let Some(after) = self.evaluate(source, next, &mut matches)? else {
                return Ok(Some(Refinement {
                    pose,
                    metrics,
                    end: RegistrationEnd::Stalled,
                    iterations: i + 1,
                }));
            };
            if after.clipped_rmse > metrics.clipped_rmse + self.options.max_distance * 1e-12 {
                return Ok(Some(Refinement {
                    pose,
                    metrics,
                    end: RegistrationEnd::Stalled,
                    iterations: i + 1,
                }));
            }
            pose = next;
            metrics = after;
            if motion <= self.options.motion_tolerance {
                return Ok(Some(Refinement {
                    pose,
                    metrics,
                    end: RegistrationEnd::Converged,
                    iterations: i + 1,
                }));
            }
        }
        Ok(Some(Refinement {
            pose,
            metrics,
            end: RegistrationEnd::IterationLimit,
            iterations,
        }))
    }
}

#[derive(Clone, Copy)]
struct Refinement {
    pose: ScanPose,
    metrics: RegistrationMetrics,
    end: RegistrationEnd,
    iterations: usize,
}
fn compare(a: &Refinement, b: &Refinement) -> std::cmp::Ordering {
    a.metrics
        .clipped_rmse
        .total_cmp(&b.metrics.clipped_rmse)
        .then(b.metrics.gated.cmp(&a.metrics.gated))
}

fn register_one(input: ScanInput<'_>, work: &Work<'_, '_>) -> Result<RegistrationResult, String> {
    let before_queries = work.budget.queries.get();
    let before_polls = work.budget.polls.get();
    validate_cloud(input.points, work.stop)?;
    if input.initial.is_some_and(|p| !p.is_proper()) {
        return Err("初期姿勢は反転・拡縮を含まない剛体変換にしてください。".into());
    }
    let coarse = sample(input.points, work.options.coarse_samples);
    let fine = sample(input.points, work.options.fine_samples);
    let mut shortlist = Vec::new();
    for seed in seeds(
        input.initial,
        &coarse,
        work.reference.center,
        work.options,
        work.stop,
    )? {
        if let Some(result) = work.refine(&coarse, seed, work.options.coarse_iterations)? {
            shortlist.push(result);
        }
    }
    shortlist.sort_by(compare);
    // Only refine the three best coarse hypotheses; avoid multiplying fine
    // scans by all orientations. Skip bit-identical converged poses.
    let mut distinct = Vec::<Refinement>::with_capacity(shortlist.len());
    for candidate in shortlist {
        if !distinct.iter().any(|prior| prior.pose == candidate.pose) {
            distinct.push(candidate);
        }
    }
    let mut best: Option<Refinement> = None;
    for candidate in distinct.into_iter().take(3) {
        if let Some(result) = work.refine(&fine, candidate.pose, work.options.fine_iterations)?
            && best.is_none_or(|prior| compare(&result, &prior).is_lt())
        {
            best = Some(result);
        }
    }
    let best = best.ok_or("位置合わせに必要な重複または非退化な対応点がありません。対応点・初期姿勢・閾値を確認してください。")?;
    check_stop(work.stop)?;
    Ok(RegistrationResult {
        pose: best.pose,
        metrics: best.metrics,
        end: best.end,
        fine_iterations: best.iterations,
        nearest_queries: work.budget.queries.get() - before_queries,
        search_polls: work.budget.polls.get() - before_polls,
    })
}

/// Register multiple scans independently to the same reference frame. One
/// reference KD tree is reused. All-or-nothing on invalid input, cancellation
/// or work budget exhaustion; error messages identify the failing scan.
/// No scan-to-scan accumulation, loop closure or global pose graph optimizer.
pub fn register_many(
    reference: &[Point],
    sources: &[ScanInput<'_>],
    options: RegistrationOptions,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<RegistrationResult>, String> {
    options.validate()?;
    if sources.is_empty()
        || sources.len() > MAX_SCANS
        || sources
            .iter()
            .any(|s| !(3..=MAX_POINTS).contains(&s.points.len()))
        || reference.len() > MAX_POINTS
        || reference.len() + sources.iter().map(|s| s.points.len()).sum::<usize>()
            > MAX_BATCH_POINTS
    {
        return Err("点群の個数または合計点数が上限を超えています。".into());
    }
    validate_cloud(reference, stop)?;
    let target = Reference {
        points: reference,
        tree: KdTree::new(reference, stop)?,
        center: robust_center(&sample(reference, 4096), stop)?,
    };
    let budget = SearchBudget::default();
    let work = Work {
        reference: &target,
        options,
        budget: &budget,
        stop,
    };
    sources
        .iter()
        .enumerate()
        .map(|(i, &source)| {
            register_one(source, &work).map_err(|err| format!("点群 {}: {err}", i + 1))
        })
        .collect()
}

/// Two-cloud convenience API. See register_many for work and input limits.
pub fn register_scan(
    source: ScanInput<'_>,
    reference: &[Point],
    options: RegistrationOptions,
    stop: &dyn Fn() -> bool,
) -> Result<RegistrationResult, String> {
    register_many(reference, &[source], options, stop)?
        .into_iter()
        .next()
        .ok_or_else(|| "点群位置合わせの結果がありません。".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(n: usize) -> Vec<Point> {
        (0..n)
            .map(|i| {
                [
                    (i % 1000) as f64 * 0.12,
                    ((i / 1000) % 100) as f64 * 0.17 + (i % 7) as f64 * 0.013,
                    (i / 100_000) as f64 * 0.23 + ((i * 17) % 29) as f64 * 0.008,
                ]
            })
            .collect()
    }
    fn small_fixture() -> Vec<Point> {
        (0..120)
            .map(|i| {
                [
                    (i % 7) as f64 * 2.1 + (i % 3) as f64 * 0.13,
                    ((i / 7) % 5) as f64 * 3.2,
                    (i / 35) as f64 * 4.7 + (i % 11) as f64 * 0.07,
                ]
            })
            .collect()
    }
    fn known() -> ScanPose {
        ScanPose {
            rotation: [[0., -1., 0.], [1., 0., 0.], [0., 0., 1.]],
            translation: [42., -19., 8.],
        }
    }
    fn transform(points: &[Point], pose: ScanPose) -> Vec<Point> {
        points.iter().map(|&p| pose.apply(p)).collect()
    }
    fn assert_pose(a: ScanPose, b: ScanPose, tolerance: f64) {
        assert!(a.is_proper());
        for p in [[0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]] {
            assert!(
                norm(sub(a.apply(p), b.apply(p))) < tolerance,
                "{a:?} != {b:?}"
            );
        }
    }

    #[test]
    fn arbitrary_landmarks_and_mirror_residual() {
        let source = small_fixture();
        let (s, c) = 0.43_f64.sin_cos();
        let pose = ScanPose {
            rotation: [[c, -s, 0.], [s, c, 0.], [0., 0., 1.]],
            translation: [2., -7., 3.],
        };
        let target = transform(&source, pose);
        let fit = fit_landmarks(&source, &target, &|| false).unwrap();
        assert_pose(fit.pose, pose, 1e-9);
        assert!(fit.rmse < 1e-9);
        let mirror: Vec<_> = source.iter().map(|p| [-p[0], p[1], p[2]]).collect();
        let reflected = fit_landmarks(&source, &mirror, &|| false).unwrap();
        assert!(reflected.pose.is_proper() && reflected.rmse > 0.1);
    }

    #[test]
    fn translated_quarter_turn_without_initial_pose_and_multiple_scans() {
        let source = small_fixture();
        let target = transform(&source, known());
        let other_pose = ScanPose {
            rotation: IDENTITY,
            translation: [-21., 31., 10.],
        };
        let other: Vec<_> = target
            .iter()
            .map(|&p| sub(p, other_pose.translation))
            .collect();
        let result = register_many(
            &target,
            &[
                ScanInput {
                    points: &source,
                    initial: None,
                },
                ScanInput {
                    points: &other,
                    initial: None,
                },
            ],
            RegistrationOptions {
                max_distance: 0.2,
                ..Default::default()
            },
            &|| false,
        )
        .unwrap();
        assert_pose(result[0].pose, known(), 1e-7);
        assert_pose(result[1].pose, other_pose, 1e-7);
        assert_eq!(result[0].metrics.gated, source.len());
        assert!(result.iter().all(|r| r.metrics.clipped_rmse < 1e-8));
    }

    #[test]
    fn noisy_partial_overlap_with_outliers_and_truthful_metrics() {
        let clean = small_fixture();
        let mut source = clean.clone();
        source.extend((0..20).map(|i| [300. + i as f64, -200., 150.]));
        let mut target = transform(&clean, known());
        for (i, p) in target.iter_mut().enumerate() {
            p[0] += ((i % 5) as f64 - 2.) * 0.001;
            p[1] -= ((i % 7) as f64 - 3.) * 0.001;
        }
        target.extend((0..10).map(|i| [-400., 500. + i as f64, 300.]));
        let initial = ScanPose {
            translation: add(known().translation, [0.04, -0.03, 0.02]),
            ..known()
        };
        let options = RegistrationOptions {
            max_distance: 0.3,
            trim_fraction: 0.75,
            min_overlap: 0.7,
            search_orientations: false,
            ..Default::default()
        };
        let input = ScanInput {
            points: &source,
            initial: Some(initial),
        };
        let result = register_scan(input, &target, options, &|| false).unwrap();
        assert_pose(result.pose, known(), 0.01);
        assert_eq!(result.metrics.gated, clean.len());
        assert_eq!(result.metrics.used, 105);
        assert!(result.metrics.gate_rmse < 0.01);
        let mut distances: Vec<f64> = source
            .iter()
            .map(|&p| {
                target
                    .iter()
                    .map(|&q| norm(sub(result.pose.apply(p), q)))
                    .fold(f64::INFINITY, f64::min)
            })
            .filter(|d| *d <= options.max_distance)
            .collect();
        distances.sort_by(f64::total_cmp);
        let expected = (distances[..105].iter().map(|d| d * d).sum::<f64>() / 105.).sqrt();
        assert!((result.metrics.trimmed_rmse - expected).abs() < 1e-12);
        assert_eq!(
            result,
            register_scan(input, &target, options, &|| false).unwrap()
        );
    }

    #[test]
    fn rejects_degenerate_invalid_and_cancelled_inputs() {
        let line = [[0., 0., 0.], [1., 0., 0.], [2., 0., 0.]];
        let source = small_fixture();
        assert!(fit_landmarks(&line, &line, &|| false).is_err());
        assert!(fit_landmarks(&source[..3], &line, &|| false).is_err());
        assert!(fit_landmarks(&source, &source[..3], &|| false).is_err());
        let mut invalid = source.clone();
        invalid[2][0] = f64::NAN;
        assert!(
            register_scan(
                ScanInput {
                    points: &invalid,
                    initial: None
                },
                &source,
                Default::default(),
                &|| false
            )
            .is_err()
        );
        let mirror = ScanPose {
            rotation: [[-1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            translation: [0.; 3],
        };
        assert!(
            register_scan(
                ScanInput {
                    points: &source,
                    initial: Some(mirror)
                },
                &source,
                Default::default(),
                &|| false
            )
            .is_err()
        );
        assert!(
            register_scan(
                ScanInput {
                    points: &source,
                    initial: None
                },
                &source,
                Default::default(),
                &|| true
            )
            .is_err()
        );
        let distant = transform(&source, known());
        assert!(
            register_scan(
                ScanInput {
                    points: &source,
                    initial: None
                },
                &distant,
                RegistrationOptions {
                    max_distance: 1e-4,
                    search_orientations: false,
                    ..Default::default()
                },
                &|| false
            )
            .is_err()
        );
    }

    #[test]
    fn large_world_coordinates_and_planar_landmarks() {
        let source = [
            [1e8, -1e8, 4.],
            [1e8 + 0.1, -1e8, 4.],
            [1e8, -1e8 + 0.2, 4.],
            [1e8 + 0.3, -1e8 + 0.4, 4.],
        ];
        let target = transform(&source, known());
        let result = fit_landmarks(&source, &target, &|| false).unwrap();
        assert!(result.pose.is_proper() && result.rmse < 1e-6);
    }

    #[test]
    #[ignore = "release benchmark; record machine and actual measurements"]
    fn bench_scan_registration() {
        for n in [100_000, 1_000_000] {
            let source = fixture(n);
            let target = transform(&source, known());
            let initial = ScanPose {
                translation: add(known().translation, [0.002, -0.003, 0.004]),
                ..known()
            };
            let options = RegistrationOptions {
                max_distance: 0.05,
                fine_samples: 20_000,
                search_orientations: false,
                ..Default::default()
            };
            let input = ScanInput {
                points: &source,
                initial: Some(initial),
            };
            for trial in 0..3 {
                let start = std::time::Instant::now();
                let r = register_scan(input, &target, options, &|| false).unwrap();
                let elapsed = start.elapsed();
                assert_pose(r.pose, known(), 1e-6);
                assert!(r.metrics.gate_rmse < 1e-6);
                println!(
                    "points={n} trial={trial} elapsed_ms={} samples={} queries={} polls={} rmse={:.12e} end={:?}",
                    elapsed.as_secs_f64() * 1000.,
                    r.metrics.samples,
                    r.nearest_queries,
                    r.search_polls,
                    r.metrics.gate_rmse,
                    r.end
                );
            }
        }
    }
}
