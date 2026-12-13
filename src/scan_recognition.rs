//! Bounded analytic scan recognition. The fitted support is not an inferred trim
//! boundary or evidence that unobserved portions of a solid exist.
//! SPDX-License-Identifier: MIT OR Apache-2.0
use crate::kernel_bridge::{self, BrepValue};
use crate::point_cloud::{self, DeviationStats, KdTree, MAX_POINTS, Point};
use crate::surface_kernel::{NurbsSurface, PlaneSurface, Surface, SurfaceValue};
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, TAU};

type R<T> = Result<T, String>;
type Stop<'a> = &'a dyn Fn() -> bool;
const MAX_WORK: usize = 200_000_000;
const MAX_SAMPLE: usize = 1024;

fn add(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}
fn mul(a: Point, s: f64) -> Point {
    a.map(|x| x * s)
}
fn dot(a: Point, b: Point) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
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
fn unit(a: Point) -> Option<Point> {
    let n = norm(a);
    (n > 1e-14 && n.is_finite()).then(|| mul(a, 1. / n))
}
fn canonical(a: Point) -> Point {
    let j = (0..3)
        .max_by(|&i, &j| a[i].abs().total_cmp(&a[j].abs()))
        .unwrap_or(0);
    if a[j] < 0. { mul(a, -1.) } else { a }
}
fn frame(axis: Point) -> (Point, Point) {
    let j = (0..3)
        .min_by(|&i, &j| axis[i].abs().total_cmp(&axis[j].abs()))
        .unwrap_or(0);
    let mut e = [0.; 3];
    e[j] = 1.;
    // All internal axes are normalized, so this cross product is nonzero.
    let u = mul(cross(axis, e), 1. / norm(cross(axis, e)));
    (u, cross(axis, u))
}
fn radial(p: Point, origin: Point, axis: Point) -> Point {
    let d = sub(p, origin);
    sub(d, mul(axis, dot(d, axis)))
}
fn tick(i: usize, stop: Stop<'_>) -> R<()> {
    if i.is_multiple_of(256) && stop() {
        Err("スキャン認識を中断しました。".into())
    } else {
        Ok(())
    }
}
fn validate_points(points: &[Point], stop: Stop<'_>) -> R<()> {
    if points.len() > MAX_POINTS {
        return Err("スキャン点数が上限を超えています。".into());
    }
    for (i, p) in points.iter().enumerate() {
        tick(i, stop)?;
        if p.iter().any(|x| !x.is_finite() || x.abs() > 1e9) {
            return Err("スキャン座標が不正です。".into());
        }
    }
    tick(0, stop)
}

#[derive(Clone, Copy, Debug)]
pub struct RecognitionOptions {
    /// Orthogonal distance threshold, in the input coordinate units.
    pub tolerance: f64,
    pub min_inliers: usize,
    /// Fraction of the currently unassigned points, not the entire scan.
    pub min_fraction: f64,
    /// Bound on curved model radii in input units.
    pub max_radius: f64,
    pub sample_size: usize,
    pub hypotheses: usize,
    pub neighbors: usize,
    pub max_faces: usize,
    pub seed: u64,
}
impl Default for RecognitionOptions {
    fn default() -> Self {
        Self {
            tolerance: 0.05,
            min_inliers: 20,
            min_fraction: 0.1,
            max_radius: 1e6,
            sample_size: 512,
            hypotheses: 256,
            neighbors: 16,
            max_faces: 8,
            seed: 0x83a5_7819_cde7_b123,
        }
    }
}
impl RecognitionOptions {
    fn validate(self) -> R<()> {
        if !(1e-9..=1e6).contains(&self.tolerance)
            || !(6..=MAX_POINTS).contains(&self.min_inliers)
            || !(0. ..=1.).contains(&self.min_fraction)
            || !(3. * self.tolerance..=1e9).contains(&self.max_radius)
            || !(16..=MAX_SAMPLE).contains(&self.sample_size)
            || !(1..=2048).contains(&self.hypotheses)
            || !(5..=128).contains(&self.neighbors)
            || !(1..=32).contains(&self.max_faces)
        {
            return Err("スキャン認識の設定が不正です。".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Primitive {
    Plane {
        origin: Point,
        normal: Point,
    },
    Cylinder {
        origin: Point,
        axis: Point,
        radius: f64,
    },
    Sphere {
        center: Point,
        radius: f64,
    },
}
impl Primitive {
    /// Unsigned distance to the unbounded support, not to an inferred trim.
    /// Call on finite input points and on parameters returned by recognition.
    pub fn residual(self, p: Point) -> f64 {
        self.signed(p).abs()
    }
    fn signed(self, p: Point) -> f64 {
        match self {
            Self::Plane { origin, normal } => dot(sub(p, origin), normal),
            Self::Cylinder {
                origin,
                axis,
                radius,
            } => norm(radial(p, origin, axis)) - radius,
            Self::Sphere { center, radius } => norm(sub(p, center)) - radius,
        }
    }
    fn kind(self) -> usize {
        match self {
            Self::Plane { .. } => 0,
            Self::Cylinder { .. } => 1,
            Self::Sphere { .. } => 2,
        }
    }
    fn complexity(self) -> f64 {
        [3., 5., 4.][self.kind()]
    }
    fn allowed(self, tolerance: f64, max_radius: f64) -> bool {
        match self {
            Self::Plane { origin, normal } => origin.iter().chain(&normal).all(|x| x.is_finite()),
            Self::Cylinder {
                origin,
                axis,
                radius,
            } => {
                origin.iter().chain(&axis).all(|x| x.is_finite())
                    && (3. * tolerance..=max_radius).contains(&radius)
            }
            Self::Sphere { center, radius } => {
                center.iter().all(|x| x.is_finite())
                    && (3. * tolerance..=max_radius).contains(&radius)
            }
        }
    }
    fn world(self, origin: Point, scale: f64) -> Self {
        let point = |p| add(origin, mul(p, scale));
        match self {
            Self::Plane { origin, normal } => Self::Plane {
                origin: point(origin),
                normal,
            },
            Self::Cylinder {
                origin,
                axis,
                radius,
            } => Self::Cylinder {
                origin: point(origin),
                axis,
                radius: radius * scale,
            },
            Self::Sphere { center, radius } => Self::Sphere {
                center: point(center),
                radius: radius * scale,
            },
        }
    }
}

/// Local PCA features. An ambiguous or degenerate neighborhood is explicitly
/// represented by None; it is not assigned an invented normal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalFeature {
    pub index: usize,
    pub normal: Option<Point>,
    pub neighborhood_radius: f64,
    pub plane_rms: Option<f64>,
}
impl LocalFeature {
    /// Dimensionless local planarity residual, not a curvature estimate.
    pub fn relative_plane_error(self) -> Option<f64> {
        self.plane_rms
            .filter(|_| self.neighborhood_radius > 0.)
            .map(|rms| rms / self.neighborhood_radius)
    }
}

#[derive(Default)]
struct Work(usize);
impl Work {
    fn charge(&mut self, amount: usize) -> R<()> {
        self.0 = self.0.saturating_add(amount);
        if self.0 > MAX_WORK {
            return Err("スキャン認識の処理上限を超えました。点群を分割してください。".into());
        }
        Ok(())
    }
}

fn features(
    points: &[Point],
    indices: &[usize],
    k: usize,
    work: &mut Work,
    stop: Stop<'_>,
) -> R<Vec<LocalFeature>> {
    if indices.len() > MAX_SAMPLE
        || !(5..=128).contains(&k)
        || points.len() <= k
        || indices.iter().any(|&i| i >= points.len())
    {
        return Err("局所特徴の近傍数または点番号が不正です。".into());
    }
    // Charge the worst-case number of visited points per query, not just k.
    work.charge(
        points
            .len()
            .saturating_mul(indices.len().saturating_add(32)),
    )?;
    let tree = KdTree::new(points, stop)?;
    let mut result = Vec::with_capacity(indices.len());
    let mut patch = Vec::with_capacity(k + 1);
    for (j, &i) in indices.iter().enumerate() {
        tick(j, stop)?;
        let near = tree.nearest_k(points[i], k, Some(i), stop)?;
        let radius = near.last().map_or(0., |&(_, d)| d);
        patch.clear();
        patch.push(points[i]);
        patch.extend(near.iter().map(|&(j, _)| points[j]));
        let fit = point_cloud::fit_plane(&patch, stop).ok();
        tick(0, stop)?;
        result.push(LocalFeature {
            index: i,
            normal: fit.map(|f| f.normal),
            neighborhood_radius: radius,
            plane_rms: fit.map(|f| f.rms),
        });
    }
    Ok(result)
}

/// Extract local features only for requested original indices (at most 1024).
/// Uses the existing exact KD search and PCA API; does not modify their internals.
pub fn local_features(
    points: &[Point],
    indices: &[usize],
    k: usize,
    stop: Stop<'_>,
) -> R<Vec<LocalFeature>> {
    validate_points(points, stop)?;
    features(points, indices, k, &mut Work::default(), stop)
}

struct Rng(u64);
impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}
fn sample_indices(n: usize, count: usize, rng: &mut Rng, stop: Stop<'_>) -> R<Vec<usize>> {
    let mut indices: Vec<_> = (0..n).collect();
    for i in 0..count {
        tick(i, stop)?;
        let j = i + rng.next(n - i);
        indices.swap(i, j);
    }
    indices.truncate(count);
    Ok(indices)
}
fn draw_four(n: usize, rng: &mut Rng) -> [usize; 4] {
    let mut result = [0; 4];
    for i in 0..4 {
        // Map the i-th draw from n-i choices around previously used indices.
        let mut k = rng.next(n - i);
        let mut used = result[..i].to_vec();
        used.sort_unstable();
        for j in used {
            if j <= k {
                k += 1;
            }
        }
        result[i] = k;
    }
    result
}

// Tiny pivoted linear systems for analytic primitive fitting only. Not a NURBS solver.
#[allow(clippy::needless_range_loop)]
fn solve<const N: usize>(mut a: [[f64; N]; N], mut b: [f64; N]) -> Option<[f64; N]> {
    let scale = a.iter().flatten().map(|x| x.abs()).fold(0., f64::max);
    if !scale.is_finite() || scale == 0. {
        return None;
    }
    for i in 0..N {
        let p = (i..N).max_by(|&j, &k| a[j][i].abs().total_cmp(&a[k][i].abs()))?;
        if a[p][i].abs() <= scale * 1e-10 {
            return None;
        }
        a.swap(i, p);
        b.swap(i, p);
        for j in i + 1..N {
            let factor = a[j][i] / a[i][i];
            for k in i..N {
                a[j][k] -= factor * a[i][k];
            }
            b[j] -= factor * b[i];
        }
    }
    let mut x = [0.; N];
    for i in (0..N).rev() {
        x[i] = (b[i] - (i + 1..N).map(|j| a[i][j] * x[j]).sum::<f64>()) / a[i][i];
    }
    x.iter().all(|x| x.is_finite()).then_some(x)
}

fn sphere_hypothesis(p: [Point; 4]) -> Option<Primitive> {
    let d = [sub(p[1], p[0]), sub(p[2], p[0]), sub(p[3], p[0])];
    let center = solve(d.map(|x| mul(x, 2.)), d.map(|x| dot(x, x)))?;
    Some(Primitive::Sphere {
        center: add(p[0], center),
        radius: norm(center),
    })
}

fn cylinder_hypothesis(p: [Point; 4], normals: [Option<Point>; 2]) -> Option<Primitive> {
    let n = cross(normals[0]?, normals[1]?);
    if norm(n) < 0.15 {
        return None;
    }
    let axis = canonical(unit(n)?);
    let (u, v) = frame(axis);
    let d = [sub(p[1], p[0]), sub(p[2], p[0])];
    let xy = d.map(|q| [dot(q, u), dot(q, v)]);
    let c = solve(
        xy.map(|q| q.map(|x| 2. * x)),
        xy.map(|q| q[0] * q[0] + q[1] * q[1]),
    )?;
    let center = add(p[0], add(mul(u, c[0]), mul(v, c[1])));
    let origin = sub(center, mul(axis, dot(center, axis)));
    let radius = c[0].hypot(c[1]);
    // Prevent inconsistent noisy local normals from defining a cylinder axis.
    for i in 0..2 {
        if dot(unit(radial(p[i], origin, axis))?, normals[i]?).abs() < 0.7 {
            return None;
        }
    }
    Some(Primitive::Cylinder {
        origin,
        axis,
        radius,
    })
}

#[derive(Clone, Copy)]
struct Score {
    count: usize,
    loss: f64,
}
fn score(
    model: Primitive,
    points: &[Point],
    tolerance: f64,
    work: &mut Work,
    stop: Stop<'_>,
) -> R<Score> {
    work.charge(points.len())?;
    let mut result = Score { count: 0, loss: 0. };
    for (i, &p) in points.iter().enumerate() {
        tick(i, stop)?;
        let d = model.residual(p) / tolerance;
        if d <= 1. {
            result.count += 1;
        }
        result.loss += d.min(1.).powi(2);
    }
    Ok(result)
}

fn normal_step<const N: usize>(
    points: &[Point],
    mut row: impl FnMut(Point) -> Option<([f64; N], f64)>,
    work: &mut Work,
    stop: Stop<'_>,
) -> R<Option<[f64; N]>> {
    work.charge(points.len())?;
    let mut a = [[0.; N]; N];
    let mut b = [0.; N];
    for (i, &p) in points.iter().enumerate() {
        tick(i, stop)?;
        let Some((j, residual)) = row(p) else {
            continue;
        };
        for (k, ak) in a.iter_mut().enumerate() {
            for (l, value) in ak.iter_mut().enumerate() {
                *value += j[k] * j[l];
            }
            b[k] -= j[k] * residual;
        }
    }
    Ok(solve(a, b))
}

fn fit_step(
    model: Primitive,
    points: &[Point],
    work: &mut Work,
    stop: Stop<'_>,
) -> R<Option<Primitive>> {
    match model {
        Primitive::Plane { .. } => {
            work.charge(points.len().saturating_mul(3))?;
            let fitted = point_cloud::fit_plane(points, stop).ok();
            tick(0, stop)?;
            Ok(fitted.map(|p| Primitive::Plane {
                origin: p.origin,
                normal: p.normal,
            }))
        }
        Primitive::Sphere { center, radius } => {
            let step = normal_step(
                points,
                |p| {
                    let d = sub(p, center);
                    let u = unit(d)?;
                    Some(([-u[0], -u[1], -u[2], -1.], norm(d) - radius))
                },
                work,
                stop,
            )?;
            Ok(step.map(|s| Primitive::Sphere {
                center: add(center, [s[0], s[1], s[2]]),
                radius: radius + s[3],
            }))
        }
        Primitive::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let (u, v) = frame(axis);
            let step = normal_step(
                points,
                |p| {
                    let d = sub(p, origin);
                    let t = dot(d, axis);
                    let r = sub(d, mul(axis, t));
                    let n = unit(r)?;
                    let (a, b) = (dot(n, u), dot(n, v));
                    Some(([-a, -b, -t * a, -t * b, -1.], norm(r) - radius))
                },
                work,
                stop,
            )?;
            Ok(step.and_then(|s| {
                let new_axis = canonical(unit(add(axis, add(mul(u, s[2]), mul(v, s[3]))))?);
                let center = add(origin, add(mul(u, s[0]), mul(v, s[1])));
                Some(Primitive::Cylinder {
                    origin: sub(center, mul(new_axis, dot(center, new_axis))),
                    axis: new_axis,
                    radius: radius + s[4],
                })
            }))
        }
    }
}

fn refine(
    mut model: Primitive,
    points: &[Point],
    tolerance: f64,
    max_radius: f64,
    work: &mut Work,
    stop: Stop<'_>,
) -> R<Primitive> {
    // The wider gate admits a noisy normal-based starting cylinder. All published
    // inliers and statistics subsequently use the original strict tolerance.
    let gate = 2.5 * tolerance;
    let mut old = score(model, points, gate, work, stop)?;
    for _ in 0..5 {
        work.charge(points.len())?;
        let mut inliers = Vec::with_capacity(old.count);
        for (i, &p) in points.iter().enumerate() {
            tick(i, stop)?;
            if model.residual(p) <= gate {
                inliers.push(p);
            }
        }
        if inliers.len() < 6 {
            break;
        }
        let Some(next) = fit_step(model, &inliers, work, stop)? else {
            break;
        };
        if !next.allowed(tolerance, max_radius) {
            break;
        }
        let s = score(next, points, gate, work, stop)?;
        if s.loss >= old.loss {
            break;
        }
        model = next;
        old = s;
    }
    Ok(model)
}

#[derive(Clone, Debug, PartialEq)]
enum Support {
    Plane {
        u: Point,
        v: Point,
        x: [f64; 2],
        y: [f64; 2],
    },
    Cylinder {
        u: Point,
        v: Point,
        azimuth: [f64; 2],
        height: [f64; 2],
    },
    Sphere {
        u: Point,
        v: Point,
        axis: Point,
        azimuth: [f64; 2],
        latitude: [f64; 2],
    },
}
fn bounds(values: impl Iterator<Item = f64>) -> [f64; 2] {
    values.fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], v| {
        [lo.min(v), hi.max(v)]
    })
}
fn arc_bounds(mut angles: Vec<f64>, stop: Stop<'_>) -> R<[f64; 2]> {
    tick(0, stop)?;
    angles.sort_unstable_by(f64::total_cmp);
    let n = angles.len();
    let mut gap = -1.;
    let mut first = 0.;
    for (i, &a) in angles.iter().enumerate() {
        tick(i, stop)?;
        let b = if i + 1 == n {
            angles[0] + TAU
        } else {
            angles[i + 1]
        };
        if b - a > gap {
            gap = b - a;
            first = b.rem_euclid(TAU);
        }
    }
    Ok([first, first + TAU - gap])
}
fn angle(d: Point, u: Point, v: Point) -> f64 {
    dot(d, v).atan2(dot(d, u)).rem_euclid(TAU)
}
fn angular_coverage(directions: &[Point]) -> f64 {
    let average = directions.iter().copied().fold([0.; 3], add);
    (1. - norm(average) / directions.len() as f64).clamp(0., 1.)
}

fn observed_bounds(
    model: Primitive,
    points: &[Point],
    tolerance: f64,
    scale: f64,
    stop: Stop<'_>,
) -> R<Option<(Support, f64)>> {
    tick(0, stop)?;
    match model {
        Primitive::Plane { origin, normal } => {
            let (u, v) = frame(normal);
            let x = bounds(points.iter().map(|&p| dot(sub(p, origin), u)));
            let y = bounds(points.iter().map(|&p| dot(sub(p, origin), v)));
            if x[1] - x[0] < 4. * tolerance || y[1] - y[0] < 4. * tolerance {
                return Ok(None);
            }
            // A rotated line may have nonzero rectangular extents. Reuse the
            // existing PCA degeneracy check instead of treating it as a face.
            if point_cloud::fit_plane(points, stop).is_err() {
                tick(0, stop)?;
                return Ok(None);
            }
            Ok(Some((
                Support::Plane {
                    u,
                    v,
                    x: x.map(|x| x * scale),
                    y: y.map(|y| y * scale),
                },
                1.,
            )))
        }
        Primitive::Cylinder { origin, axis, .. } => {
            let (u, v) = frame(axis);
            let height = bounds(points.iter().map(|&p| dot(sub(p, origin), axis)));
            let mut directions = Vec::with_capacity(points.len());
            for (i, &p) in points.iter().enumerate() {
                tick(i, stop)?;
                let Some(d) = unit(radial(p, origin, axis)) else {
                    return Ok(None);
                };
                directions.push(d);
            }
            let coverage = angular_coverage(&directions);
            if coverage < 0.03 || height[1] - height[0] < 4. * tolerance {
                return Ok(None);
            }
            let azimuth = arc_bounds(directions.iter().map(|&d| angle(d, u, v)).collect(), stop)?;
            Ok(Some((
                Support::Cylinder {
                    u,
                    v,
                    azimuth,
                    height: height.map(|x| x * scale),
                },
                coverage,
            )))
        }
        Primitive::Sphere { center, .. } => {
            let mut directions = Vec::with_capacity(points.len());
            for (i, &p) in points.iter().enumerate() {
                tick(i, stop)?;
                let Some(d) = unit(sub(p, center)) else {
                    return Ok(None);
                };
                directions.push(d);
            }
            let coverage = angular_coverage(&directions);
            if coverage < 0.03 {
                return Ok(None);
            }
            // Reject ring-like directional support: it cannot constrain a sphere
            // center along the ring axis. Covariance determinant / trace^3 is
            // rotation invariant and dimensionless.
            let mean = mul(
                directions.iter().copied().fold([0.; 3], add),
                1. / directions.len() as f64,
            );
            let mut cov = [[0.; 3]; 3];
            for (i, &d) in directions.iter().enumerate() {
                tick(i, stop)?;
                let d = sub(d, mean);
                for (j, row) in cov.iter_mut().enumerate() {
                    for (k, x) in row.iter_mut().enumerate() {
                        *x += d[j] * d[k] / directions.len() as f64;
                    }
                }
            }
            let trace = cov[0][0] + cov[1][1] + cov[2][2];
            if trace <= 0. || dot(cov[0], cross(cov[1], cov[2])) / trace.powi(3) < 1e-5 {
                return Ok(None);
            }
            // Prefer a chart whose poles are farthest from observed samples.
            let axes = [
                [1., 0., 0.],
                [0., 1., 0.],
                [0., 0., 1.],
                [0.5773502691896258; 3],
                [FRAC_1_SQRT_2, -FRAC_1_SQRT_2, 0.],
            ];
            let mut best = (axes[0], f64::INFINITY);
            for axis in axes {
                tick(0, stop)?;
                let max = directions
                    .iter()
                    .map(|&d| dot(d, axis).abs())
                    .fold(0., f64::max);
                if max < best.1 {
                    best = (axis, max);
                }
            }
            let axis = best.0;
            let (u, v) = frame(axis);
            let latitude = bounds(
                directions
                    .iter()
                    .map(|&d| dot(d, axis).clamp(-1., 1.).asin()),
            );
            let azimuth = arc_bounds(directions.iter().map(|&d| angle(d, u, v)).collect(), stop)?;
            Ok(Some((
                Support::Sphere {
                    u,
                    v,
                    axis,
                    azimuth,
                    latitude,
                },
                coverage,
            )))
        }
    }
}

/// A candidate carries the original scan indices and residuals in matching order.
/// The confidence is a heuristic, not a calibrated probability or uncertainty bound.
#[derive(Clone, Debug, PartialEq)]
pub struct FaceCandidate {
    primitive: Primitive,
    support: Support,
    pub inliers: Vec<usize>,
    pub residuals: Vec<f64>,
    pub deviation: DeviationStats,
    pub support_fraction: f64,
    pub angular_coverage: f64,
    pub confidence: f64,
    pub sample_count: usize,
    pub tolerance: f64,
}
impl FaceCandidate {
    pub fn primitive(&self) -> Primitive {
        self.primitive
    }
    /// Compact numerical report for a caller's panel, logs, or CLI.
    pub fn summary(&self) -> String {
        let kind = ["plane", "cylinder", "sphere"][self.primitive.kind()];
        format!(
            "{kind}: {} points; support {:.1}%; RMS {:.6}; max {:.6}; tolerance {:.6}; coverage {:.3}; heuristic confidence {:.3}",
            self.inliers.len(),
            100. * self.support_fraction,
            self.deviation.rms,
            self.deviation.max,
            self.tolerance,
            self.angular_coverage,
            self.confidence
        )
    }

    /// Editable rectangular/parametric support patch. The observed ranges are
    /// inferred bounding intervals, NOT a recovered boundary, hole, or trim.
    /// A spherical chart touching a pole is refused rather than fabricating a
    /// nondegenerate mesh. A caller can choose completed_curved_solid explicitly.
    pub fn observed_surface(&self, stop: Stop<'_>) -> R<SurfaceValue> {
        tick(0, stop)?;
        let surface = match (self.primitive, &self.support) {
            (Primitive::Plane { origin, .. }, Support::Plane { u, v, x, y }) => {
                let start = add(origin, add(mul(*u, x[0]), mul(*v, y[0])));
                Surface::from_plane(PlaneSurface::new(
                    start,
                    mul(*u, x[1] - x[0]),
                    mul(*v, y[1] - y[0]),
                )?)
            }
            (
                Primitive::Cylinder {
                    origin,
                    axis,
                    radius,
                },
                Support::Cylinder {
                    u,
                    v,
                    azimuth,
                    height,
                },
            ) => {
                let (arc, ku) = rational_arc(*azimuth)?;
                let mut controls = Vec::new();
                let mut weights = Vec::new();
                for [x, y, w] in &arc {
                    for h in height {
                        controls.push(add(
                            origin,
                            add(mul(axis, *h), mul(add(mul(*u, *x), mul(*v, *y)), radius)),
                        ));
                        weights.push(*w);
                    }
                }
                Surface::nurbs(NurbsSurface::new(
                    arc.len(),
                    2,
                    2,
                    1,
                    ku,
                    vec![0., 0., 1., 1.],
                    controls,
                    weights,
                )?)
            }
            (
                Primitive::Sphere { center, radius },
                Support::Sphere {
                    u,
                    v,
                    axis,
                    azimuth,
                    latitude,
                },
            ) => {
                if latitude.iter().any(|a| a.cos() < 1e-6) {
                    return Err("観測球面のパラメータ範囲が極点に接しています。".into());
                }
                let (a, ku) = rational_arc(*azimuth)?;
                let (b, kv) = rational_arc(*latitude)?;
                let mut controls = Vec::new();
                let mut weights = Vec::new();
                for &[x, y, wu] in &a {
                    let dir = add(mul(*u, x), mul(*v, y));
                    for &[c, s, wv] in &b {
                        controls.push(add(center, mul(add(mul(dir, c), mul(*axis, s)), radius)));
                        weights.push(wu * wv);
                    }
                }
                Surface::nurbs(NurbsSurface::new(
                    a.len(),
                    b.len(),
                    2,
                    2,
                    ku,
                    kv,
                    controls,
                    weights,
                )?)
            }
            _ => return Err("認識形状と支持領域が一致しません。".into()),
        };
        SurfaceValue::new(surface, stop)
    }

    /// Explicitly extrapolate a closed analytic cylinder/sphere using the fit.
    /// This fills missing angular regions and adds cylinder caps; neither is a
    /// verified observation. Plane candidates cannot imply a closed solid.
    pub fn completed_curved_solid(&self, stop: Stop<'_>) -> R<BrepValue> {
        match (self.primitive, &self.support) {
            (
                Primitive::Cylinder {
                    origin,
                    axis,
                    radius,
                },
                Support::Cylinder { height, .. },
            ) => kernel_bridge::cylinder(
                add(origin, mul(axis, height[0])),
                axis,
                radius,
                height[1] - height[0],
                stop,
            ),
            (Primitive::Sphere { center, radius }, _) => {
                kernel_bridge::sphere(center, radius, stop)
            }
            _ => Err("平面候補から閉じたソリッドは推定できません。".into()),
        }
    }
}

// Rational quadratic conic segments, each <= 90 degrees, in U-major control order.
fn rational_arc(range: [f64; 2]) -> R<(Vec<[f64; 3]>, Vec<f64>)> {
    let span = range[1] - range[0];
    if !(1e-8..=TAU + 1e-12).contains(&span) {
        return Err("認識曲面の角度範囲が不正です。".into());
    }
    let count = (span / FRAC_PI_2).ceil() as usize;
    let mut controls = Vec::with_capacity(2 * count + 1);
    let mut knots = vec![0.; 3];
    for i in 0..count {
        let a = range[0] + span * i as f64 / count as f64;
        let b = range[0] + span * (i + 1) as f64 / count as f64;
        let m = 0.5 * (a + b);
        let w = (0.5 * (b - a)).cos();
        if i == 0 {
            controls.push([a.cos(), a.sin(), 1.]);
        } else {
            let k = i as f64 / count as f64;
            knots.extend([k, k]);
        }
        controls.push([m.cos() / w, m.sin() / w, w]);
        controls.push([b.cos(), b.sin(), 1.]);
    }
    knots.extend([1.; 3]);
    Ok((controls, knots))
}

struct Ranked {
    face: FaceCandidate,
    loss: f64,
}
fn round(
    points: &[Point],
    active: &[usize],
    opts: RecognitionOptions,
    work: &mut Work,
    stop: Stop<'_>,
) -> R<Vec<Ranked>> {
    let n = active.len();
    if n < opts.min_inliers {
        return Ok(Vec::new());
    }
    let mut lo = points[active[0]];
    let mut hi = lo;
    for (i, &index) in active.iter().enumerate() {
        tick(i, stop)?;
        for j in 0..3 {
            lo[j] = lo[j].min(points[index][j]);
            hi[j] = hi[j].max(points[index][j]);
        }
    }
    let size = sub(hi, lo).into_iter().fold(0., f64::max);
    if size < 4. * opts.tolerance {
        return Ok(Vec::new());
    }
    let origin = add(lo, mul(sub(hi, lo), 0.5));
    let mut local = Vec::with_capacity(n);
    for (i, &index) in active.iter().enumerate() {
        tick(i, stop)?;
        local.push(mul(sub(points[index], origin), 1. / size));
    }
    let tolerance = opts.tolerance / size;
    let max_radius = opts.max_radius / size;
    // Adapt sample size to the shared conservative work bound. Never claim
    // that a million-point scan receives the same hypothesis coverage.
    let count = opts.sample_size.min(n).min((MAX_WORK - work.0) / n / 4);
    if count < 4 {
        return Err("認識のサンプル処理上限に達しました。".into());
    }
    let mut rng = Rng((opts.seed ^ n as u64).max(1));
    let indices = sample_indices(n, count, &mut rng, stop)?;
    let sample: Vec<_> = indices.iter().map(|&i| local[i]).collect();
    let local_info = features(&local, &indices, opts.neighbors.min(n - 1), work, stop)?;
    let normals: Vec<_> = local_info
        .iter()
        .map(|f| {
            f.normal
                .filter(|_| f.relative_plane_error().is_some_and(|e| e <= 0.2))
        })
        .collect();

    let mut best: [Option<(Primitive, Score)>; 3] = [None; 3];
    let gate = 2.5 * tolerance;
    for trial in 0..opts.hypotheses {
        tick(trial, stop)?;
        let ids = draw_four(count, &mut rng);
        let p = ids.map(|i| sample[i]);
        let plane = point_cloud::fit_plane(&p[..3], stop)
            .ok()
            .map(|f| Primitive::Plane {
                origin: f.origin,
                normal: f.normal,
            });
        tick(0, stop)?;
        let candidates = [
            plane,
            cylinder_hypothesis(p, [normals[ids[0]], normals[ids[1]]]),
            sphere_hypothesis(p),
        ];
        for model in candidates.into_iter().flatten() {
            if !model.allowed(tolerance, max_radius) {
                continue;
            }
            let s = score(model, &sample, gate, work, stop)?;
            let slot = &mut best[model.kind()];
            if slot.is_none_or(|(_, old)| s.loss < old.loss) {
                *slot = Some((model, s));
            }
        }
    }

    let mut ranked = Vec::new();
    for (model, _) in best.into_iter().flatten() {
        let model = refine(model, &local, tolerance, max_radius, work, stop)?;
        // Publish residuals against the returned WORLD model, not the internal
        // normalized model: rounding the fitted origin at large coordinates
        // must not silently change which input points meet the tolerance.
        let world = model.world(origin, size);
        work.charge(n)?;
        let mut indices = Vec::new();
        let mut residuals = Vec::new();
        let mut inliers = Vec::new();
        let mut loss = 0.;
        for (i, &p) in local.iter().enumerate() {
            tick(i, stop)?;
            let d = world.residual(points[active[i]]);
            loss += (d / opts.tolerance).min(1.).powi(2);
            if d <= opts.tolerance {
                indices.push(active[i]);
                residuals.push(d);
                inliers.push(p);
            }
        }
        let fraction = indices.len() as f64 / n as f64;
        if indices.len() < opts.min_inliers || fraction < opts.min_fraction {
            continue;
        }
        // Bounds, directional support and statistics each make bounded passes.
        work.charge(inliers.len().saturating_mul(20))?;
        let Some((support, coverage)) = observed_bounds(model, &inliers, tolerance, size, stop)?
        else {
            continue;
        };
        let deviation = point_cloud::deviation_stats(&residuals)?;
        let confidence = fraction
            * (1. - deviation.rms / opts.tolerance).clamp(0., 1.)
            * (coverage / 0.2).min(1.);
        // Truncated squared residual objective with a complexity penalty.
        // Avoid selecting a curved model simply because it has more parameters.
        let loss = loss + model.complexity() * (n as f64).ln();
        ranked.push(Ranked {
            face: FaceCandidate {
                primitive: world,
                support,
                inliers: indices,
                residuals,
                deviation,
                support_fraction: fraction,
                angular_coverage: coverage,
                confidence,
                sample_count: count,
                tolerance: opts.tolerance,
            },
            loss,
        });
    }
    ranked.sort_by(|a, b| {
        a.loss
            .total_cmp(&b.loss)
            .then_with(|| a.face.primitive.kind().cmp(&b.face.primitive.kind()))
    });
    tick(0, stop)?;
    Ok(ranked)
}

/// Classify a supplied region with competing analytic models. Returns at most
/// one candidate per family, ranked by penalized robust loss; empty is unknown.
pub fn classify_patch(
    points: &[Point],
    opts: RecognitionOptions,
    stop: Stop<'_>,
) -> R<Vec<FaceCandidate>> {
    opts.validate()?;
    validate_points(points, stop)?;
    let active: Vec<_> = (0..points.len()).collect();
    Ok(round(points, &active, opts, &mut Work::default(), stop)?
        .into_iter()
        .map(|r| r.face)
        .collect())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Segmentation {
    pub faces: Vec<FaceCandidate>,
    /// Original input order. None is unclassified, not deleted.
    pub labels: Vec<Option<usize>>,
    pub unassigned: Vec<usize>,
}

/// Greedy multi-family extraction. No ICP, cloud mutation, or spatial clustering.
/// Disconnected pieces of the same analytic support may share a label; callers
/// can pass connected regions separately. Failure/cancellation is atomic.
pub fn segment_primitives(
    points: &[Point],
    opts: RecognitionOptions,
    stop: Stop<'_>,
) -> R<Segmentation> {
    opts.validate()?;
    validate_points(points, stop)?;
    let mut active: Vec<_> = (0..points.len()).collect();
    let mut labels = vec![None; points.len()];
    let mut faces = Vec::new();
    let mut work = Work::default();
    for _ in 0..opts.max_faces {
        tick(0, stop)?;
        let Some(best) = round(points, &active, opts, &mut work, stop)?
            .into_iter()
            .next()
        else {
            break;
        };
        for (i, &index) in best.face.inliers.iter().enumerate() {
            tick(i, stop)?;
            labels[index] = Some(faces.len());
        }
        let mut remaining = Vec::with_capacity(active.len() - best.face.inliers.len());
        for (i, index) in active.into_iter().enumerate() {
            tick(i, stop)?;
            if labels[index].is_none() {
                remaining.push(index);
            }
        }
        active = remaining;
        faces.push(best.face);
    }
    Ok(Segmentation {
        faces,
        labels,
        unassigned: active,
    })
}

#[cfg(test)]
mod tests;
