//! Bounded, opt-in reconstruction from ordered 2D strokes and organized XYZ scans.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//! No camera calibration, topology inference, or arbitrary single-image depth recovery.
use crate::curve_geometry::{CurveGeometry, NurbsCurve, add, dot, norm, scale, sub};
use crate::model::Curve;
use crate::point_cloud::{self, DeviationStats, Point};
use crate::surface_kernel::{NurbsSurface, Surface, SurfaceValue};

const MAX_STROKE: usize = 8192;
const MAX_STROKE_WORK: usize = 2_000_000;
const MAX_GRID_AXIS: usize = 256;
const MAX_CONTROL_AXIS: usize = 32;

type R<T> = Result<T, String>;

fn cancel(stop: &dyn Fn() -> bool) -> R<()> {
    if stop() {
        Err("復元を中断しました。".into())
    } else {
        Ok(())
    }
}

fn valid(p: Point) -> bool {
    p.iter().all(|v| v.is_finite() && v.abs() <= 1e9)
}

fn valid_tolerance(t: f64) -> bool {
    (0. ..=1e9).contains(&t)
}

/// Explicit model-space frame. For raster row-down coordinates use a
/// downward y axis; no origin, scale, or camera calibration is inferred.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokeFrame {
    pub origin: Point,
    pub x: Point,
    pub y: Point,
    pub units_per_sample: f64,
}

impl StrokeFrame {
    fn check(self) -> R<()> {
        if !valid(self.origin)
            || !valid(self.x)
            || !valid(self.y)
            || !(1e-9..=1e9).contains(&self.units_per_sample)
            || (norm(self.x) - 1.).abs() > 1e-10
            || (norm(self.y) - 1.).abs() > 1e-10
            || dot(self.x, self.y).abs() > 1e-10
        {
            return Err("原点・直交単位軸・尺度を明示してください。".into());
        }
        Ok(())
    }

    fn map(self, p: [f64; 2]) -> R<Point> {
        let q = add(
            self.origin,
            add(
                scale(self.x, p[0] * self.units_per_sample),
                scale(self.y, p[1] * self.units_per_sample),
            ),
        );
        if p.iter().all(|v| v.is_finite() && v.abs() <= 1e9) && valid(q) {
            Ok(q)
        } else {
            Err("スケッチの座標が範囲外です。".into())
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StrokeFit {
    /// Exact degree-one NURBS of the approximating polyline, not the original ink.
    pub curve: Curve,
    /// Original sample indices retained as editable vertices (including a closed seam).
    pub retained_indices: Vec<usize>,
    /// Distance to the assigned segment, in source order and model units.
    /// Not a symmetric Hausdorff or between-sample guarantee.
    pub residuals: Vec<f64>,
    pub stats: DeviationStats,
}

fn segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let d = sub(b, a);
    let length = dot(d, d);
    if length == 0. {
        return norm(sub(p, a));
    }
    let t = (dot(sub(p, a), d) / length).clamp(0., 1.);
    norm(sub(sub(p, a), scale(d, t)))
}

fn twice_area(samples: &[[f64; 2]], indices: &[usize]) -> f64 {
    let origin = samples[indices[0]];
    indices
        .windows(2)
        .map(|w| {
            let a = samples[w[0]];
            let b = samples[w[1]];
            (a[0] - origin[0]) * (b[1] - origin[1])
                - (a[1] - origin[1]) * (b[0] - origin[0])
        })
        .sum()
}

/// Ordered pen samples or an already traced raster contour. A closed contour
/// must explicitly repeat its first sample; separate loops must be passed
/// separately. Winding is checked, but self-intersection/hole nesting is not
/// certified. A caller must preview and approve any fitted profile.
pub fn fit_ordered_stroke(
    samples: &[[f64; 2]],
    frame: StrokeFrame,
    tolerance: f64,
    closed: bool,
    stop: &dyn Fn() -> bool,
) -> R<StrokeFit> {
    cancel(stop)?;
    frame.check()?;
    if !(2..=MAX_STROKE).contains(&samples.len())
        || !valid_tolerance(tolerance)
        || closed != (samples.first() == samples.last())
        || (closed && samples.len() < 4)
    {
        return Err("点数・許容誤差・明示的な閉鎖条件が不正です。".into());
    }
    let mut points = Vec::with_capacity(samples.len());
    for &p in samples {
        cancel(stop)?;
        points.push(frame.map(p)?);
    }
    if points
        .windows(2)
        .zip(samples.windows(2))
        .any(|(p, s)| p[0] == p[1] && s[0] != s[1])
    {
        return Err("尺度または原点の丸めで異なる標本が同一点になりました。".into());
    }
    let last = points.len() - 1;
    let mut stack = vec![(0, last)];
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[last] = true;
    if closed {
        let pivot = (1..last)
            .max_by(|&a, &b| {
                norm(sub(points[a], points[0])).total_cmp(&norm(sub(points[b], points[0])))
            })
            .ok_or("閉輪郭の基準点がありません。")?;
        keep[pivot] = true;
        stack = vec![(0, pivot), (pivot, last)];
    }
    let mut work = 0_usize;
    while let Some((a, b)) = stack.pop() {
        cancel(stop)?;
        let mut worst = tolerance;
        let mut split = None;
        for (i, &point) in points.iter().enumerate().take(b).skip(a + 1) {
            work += 1;
            if work > MAX_STROKE_WORK {
                return Err("輪郭近似の計算上限です。短い線に分割してください。".into());
            }
            if work.is_multiple_of(256) {
                cancel(stop)?;
            }
            let d = segment_distance(point, points[a], points[b]);
            if d > worst {
                worst = d;
                split = Some(i);
            }
        }
        if let Some(i) = split {
            keep[i] = true;
            stack.push((i, b));
            stack.push((a, i));
        }
    }
    let retained_indices: Vec<_> = keep
        .iter()
        .enumerate()
        .filter_map(|(i, &on)| on.then_some(i))
        .collect();
    if closed {
        let original: Vec<_> = (0..points.len()).collect();
        let before = twice_area(samples, &original);
        let after = twice_area(samples, &retained_indices);
        if retained_indices.len() < 4
            || before == 0.
            || after == 0.
            || before.is_sign_positive() != after.is_sign_positive()
        {
            return Err("閉輪郭が退化または反転します。許容誤差を下げてください。".into());
        }
    }
    let controls: Vec<_> = retained_indices.iter().map(|&i| points[i]).collect();
    if controls.windows(2).any(|p| p[0] == p[1]) {
        return Err("復元曲線に長さゼロの辺があります。".into());
    }
    let mut residuals = vec![0.; points.len()];
    for w in retained_indices.windows(2) {
        let (a, b) = (w[0], w[1]);
        cancel(stop)?;
        for (residual, &point) in residuals.iter_mut().zip(&points).take(b).skip(a + 1) {
            cancel(stop)?;
            *residual = segment_distance(point, points[a], points[b]);
        }
    }
    let stats = point_cloud::deviation_stats(&residuals)?;
    if stats.max > tolerance {
        return Err("輪郭の許容誤差を満たせません。".into());
    }
    let exact = CurveGeometry::nurbs(NurbsCurve::polyline(controls, closed)?);
    let curve = crate::kernel_bridge::curve_value(exact, stop)?;
    if curve.closed != closed {
        return Err("幾何カーネルで閉鎖条件が変化しました。".into());
    }
    Ok(StrokeFit {
        curve,
        retained_indices,
        residuals,
        stats,
    })
}

/// Explicit preprocessing of an unorganized scan. No registration is inferred.
#[derive(Clone, Debug, PartialEq)]
pub struct PreparedScan {
    pub input_count: usize,
    pub points: Vec<Point>,
    /// In the returned point order; canonical sign, not scanner orientation.
    pub normals: Vec<Point>,
}

/// Reuses the current point-cloud implementation. Optional voxel centroids
/// cannot carry original attributes or indices; filter removal is explicit
/// in the output count. After #1310/#1316 integration this automatically uses
/// the improved algorithms through the unchanged public functions.
pub fn prepare_unorganized_scan(
    points: &[Point],
    voxel_size: Option<f64>,
    outlier_filter: Option<(usize, f64)>,
    normal_neighbors: usize,
    stop: &dyn Fn() -> bool,
) -> R<PreparedScan> {
    cancel(stop)?;
    if points.is_empty() || points.len() > point_cloud::MAX_POINTS {
        return Err("点群の点数が上限外です。".into());
    }
    let mut prepared = match voxel_size {
        Some(size) => point_cloud::voxel_centroids(points, size, stop)?,
        None => {
            let mut result = Vec::with_capacity(points.len());
            for &p in points {
                cancel(stop)?;
                if !valid(p) {
                    return Err("点群の座標が不正です。".into());
                }
                result.push(p);
            }
            result
        }
    };
    if let Some((k, sigma)) = outlier_filter {
        prepared = point_cloud::statistical_outliers(&prepared, k, sigma, stop)?;
    }
    let normals = point_cloud::estimate_normals(&prepared, normal_neighbors, stop)?;
    cancel(stop)?;
    Ok(PreparedScan {
        input_count: points.len(),
        points: prepared,
        normals,
    })
}

/// The degree-one hat basis is fixed by control stations on the sample grid.
/// Its Gram matrix is tridiagonal and positive definite: every control station
/// is itself a sample. Precompute elimination factors once per axis.
struct AxisFit {
    knots: Vec<f64>,
    supports: Vec<(usize, f64)>,
    pivots: Vec<f64>,
    off: Vec<f64>,
    lower: Vec<f64>,
}

impl AxisFit {
    fn new(samples: usize, controls: usize) -> R<Self> {
        let stations: Vec<_> = (0..controls)
            .map(|i| i * (samples - 1) / (controls - 1))
            .collect();
        let knots = std::iter::once(0.)
            .chain(stations.iter().map(|&i| i as f64 / (samples - 1) as f64))
            .chain(std::iter::once(1.))
            .collect();
        let mut pivots = vec![0.; controls];
        let mut off = vec![0.; controls - 1];
        let mut supports = Vec::with_capacity(samples);
        let mut j = 0;
        for i in 0..samples {
            while j + 2 < controls && i >= stations[j + 1] {
                j += 1;
            }
            let t = (i - stations[j]) as f64 / (stations[j + 1] - stations[j]) as f64;
            let a = 1. - t;
            pivots[j] += a * a;
            pivots[j + 1] += t * t;
            off[j] += a * t;
            supports.push((j, t));
        }
        let mut lower = Vec::with_capacity(controls - 1);
        for (i, &v) in off.iter().enumerate() {
            if !pivots[i].is_finite() || pivots[i] <= 0. {
                return Err("曲面近似の軸が特異です。".into());
            }
            let factor = v / pivots[i];
            lower.push(factor);
            pivots[i + 1] -= factor * v;
        }
        if !pivots[controls - 1].is_finite() || pivots[controls - 1] <= 0. {
            return Err("曲面近似の軸が特異です。".into());
        }
        Ok(Self {
            knots,
            supports,
            pivots,
            off,
            lower,
        })
    }

    fn solve(&self, samples: &[Point]) -> Vec<Point> {
        let mut rhs = vec![[0.; 3]; self.pivots.len()];
        for (&(j, t), &p) in self.supports.iter().zip(samples) {
            rhs[j] = add(rhs[j], scale(p, 1. - t));
            rhs[j + 1] = add(rhs[j + 1], scale(p, t));
        }
        for (i, &factor) in self.lower.iter().enumerate() {
            rhs[i + 1] = sub(rhs[i + 1], scale(rhs[i], factor));
        }
        let last = rhs.len() - 1;
        rhs[last] = scale(rhs[last], 1. / self.pivots[last]);
        for (i, &v) in self.off.iter().enumerate().rev() {
            rhs[i] = scale(sub(rhs[i], scale(rhs[i + 1], v)), 1. / self.pivots[i]);
        }
        rhs
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum GridRecovery {
    /// No patch: missing samples are not interpolated across unseen areas.
    Missing {
        missing_indices: Vec<usize>,
        unassigned_indices: Vec<usize>,
    },
    /// Editable approximate support, not a certified trimmed B-rep.
    Candidate {
        surface: Box<SurfaceValue>,
        /// Distance at the supplied UV, NOT a nearest-surface distance.
        residuals: Vec<f64>,
        stats: DeviationStats,
        /// Original sample indices above the caller's tolerance.
        outside_tolerance: Vec<usize>,
    },
}

/// Fit a nonperiodic tensor-product degree-one NURBS to a complete organized
/// scan. U-major samples (index = u * nv + v), uniform sample UV. Separable
/// least squares minimizes the sum of squared XYZ residuals at those UVs;
/// this is not a closest-point fit, smooth high-degree fit, or topology recovery.
/// Missing samples require caller-selected complete subregions; no hole fill.
pub fn fit_organized_grid(
    samples: &[Option<Point>],
    dimensions: [usize; 2],
    controls: [usize; 2],
    tolerance: f64,
    stop: &dyn Fn() -> bool,
) -> R<GridRecovery> {
    cancel(stop)?;
    let [nu, nv] = dimensions;
    let [cu, cv] = controls;
    if !(2..=MAX_GRID_AXIS).contains(&nu)
        || !(2..=MAX_GRID_AXIS).contains(&nv)
        || !(2..=nu.min(MAX_CONTROL_AXIS)).contains(&cu)
        || !(2..=nv.min(MAX_CONTROL_AXIS)).contains(&cv)
        || samples.len() != nu * nv
        || !valid_tolerance(tolerance)
    {
        return Err("スキャンの格子寸法・制御点数・許容誤差が不正です。".into());
    }
    let mut missing_indices = Vec::new();
    let mut unassigned_indices = Vec::new();
    let mut points = Vec::with_capacity(samples.len());
    for (i, p) in samples.iter().enumerate() {
        cancel(stop)?;
        match p {
            Some(p) if valid(*p) => {
                unassigned_indices.push(i);
                points.push(*p);
            }
            Some(_) => return Err("スキャンの座標が不正です。".into()),
            None => missing_indices.push(i),
        }
    }
    if !missing_indices.is_empty() {
        return Ok(GridRecovery::Missing {
            missing_indices,
            unassigned_indices,
        });
    }
    let origin = points[0];
    let uf = AxisFit::new(nu, cu)?;
    let vf = AxisFit::new(nv, cv)?;
    let mut intermediate = vec![[0.; 3]; cu * nv];
    for v in 0..nv {
        cancel(stop)?;
        let line: Vec<_> = (0..nu).map(|u| sub(points[u * nv + v], origin)).collect();
        for (u, p) in uf.solve(&line).into_iter().enumerate() {
            intermediate[u * nv + v] = p;
        }
    }
    let mut control_points = Vec::with_capacity(cu * cv);
    for row in intermediate.chunks_exact(nv) {
        cancel(stop)?;
        control_points.extend(vf.solve(row).into_iter().map(|p| add(p, origin)));
    }
    let nurbs = NurbsSurface::new(
        cu,
        cv,
        1,
        1,
        uf.knots,
        vf.knots,
        control_points,
        vec![1.; cu * cv],
    )?;
    let mut residuals = Vec::with_capacity(points.len());
    let mut outside_tolerance = Vec::new();
    for (i, &p) in points.iter().enumerate() {
        cancel(stop)?;
        let u = (i / nv) as f64 / (nu - 1) as f64;
        let v = (i % nv) as f64 / (nv - 1) as f64;
        let sample = nurbs.evaluate(u, v)?;
        sample.normal()?;
        let d = norm(sub(sample.point, p));
        if d > tolerance {
            outside_tolerance.push(i);
        }
        residuals.push(d);
    }
    let stats = point_cloud::deviation_stats(&residuals)?;
    let surface = Box::new(SurfaceValue::new(Surface::nurbs(nurbs), stop)?);
    cancel(stop)?;
    Ok(GridRecovery::Candidate {
        surface,
        residuals,
        stats,
        outside_tolerance,
    })
}
