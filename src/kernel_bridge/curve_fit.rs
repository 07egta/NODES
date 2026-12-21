//! Bounded least-squares curve approximation, separate from interpolation and evaluation.
//! Samples are ordered, chord-parameterized, and fitted with unit rational weights.
//! The reported deviations are pointwise sample residuals, not a Hausdorff certificate.

use super::{R, Stop, limits, stopped};
use crate::curve_geometry::{CurveGeometry, MAX_DEGREE, NurbsCurve, Point3, norm, sub};
use solidcraft_geom::bspline::find_span;

const MAX_CONTROLS: usize = 128;

#[derive(Clone, Copy, Debug)]
pub struct FitOptions {
    /// Unique control count (periodic curves repeat the first degree controls internally).
    pub count: usize,
    pub degree: usize,
    pub periodic: bool,
    /// Dimensionless weight on the second differences of the control polygon.
    pub smoothing: f64,
    /// Weight samples by their adjacent chord lengths instead of by their count.
    pub arc_length_weights: bool,
    /// Optional maximum observed pointwise deviation in model units.
    pub max_error: Option<f64>,
}

#[derive(Debug)]
pub struct FitResult {
    pub curve: NurbsCurve,
    pub rms_error: f64,
    pub max_error: f64,
    pub sample_count: usize,
}

fn validate(options: FitOptions) -> R<()> {
    if !(2..=MAX_CONTROLS).contains(&options.count)
        || !(1..=MAX_DEGREE).contains(&options.degree)
        || options.degree >= options.count
        || !options.smoothing.is_finite()
        || !(0. ..=1e6).contains(&options.smoothing)
        || options.max_error.is_some_and(|e| !e.is_finite() || e < 0.)
    {
        return Err("近似の制御点数・次数・平滑化・許容誤差が無効です。".into());
    }
    Ok(())
}

// QR is updated by Givens rotations for each observation (three right-hand sides).
// No normal equations or M×N dense design matrix. The triangular state is O(N²).
struct Qr {
    n: usize,
    upper: Vec<f64>,
    rhs: Vec<Point3>,
    // Exclusive right edge of each triangular row's structural support.
    ends: Vec<usize>,
}

impl Qr {
    fn new(n: usize) -> Self {
        Self {
            n,
            upper: vec![0.; n * n],
            rhs: vec![[0.; 3]; n],
            ends: vec![0; n],
        }
    }

    fn push(&mut self, row: &mut [f64], mut rhs: Point3) {
        if self.n == 0 {
            return;
        }
        let mut end = row.iter().rposition(|&v| v != 0.).map_or(0, |i| i + 1);
        for (j, ((r, z), row_end)) in self
            .upper
            .chunks_exact_mut(self.n)
            .zip(&mut self.rhs)
            .zip(&mut self.ends)
            .enumerate()
        {
            if j >= end {
                break;
            }
            let b = row[j];
            if b == 0. {
                continue;
            }
            let a = r[j];
            let h = a.hypot(b);
            let (c, s) = (a / h, b / h);
            r[j] = h;
            // For open B-splines the design row has local support. Do not
            // rotate zero tails; periodic seam rows may legitimately fill in.
            end = end.max(*row_end);
            *row_end = end;
            for (u, v) in r[j + 1..end].iter_mut().zip(&mut row[j + 1..end]) {
                let old = *u;
                *u = c * old + s * *v;
                *v = c * *v - s * old;
            }
            for (u, v) in z.iter_mut().zip(&mut rhs) {
                let old = *u;
                *u = c * old + s * *v;
                *v = c * *v - s * old;
            }
        }
    }

    fn solve(&self) -> R<Vec<Point3>> {
        let largest = (0..self.n)
            .map(|j| self.upper[j * self.n + j])
            .fold(0., f64::max);
        let mut x = vec![[0.; 3]; self.n];
        for j in (0..self.n).rev() {
            let diag = self.upper[j * self.n + j];
            // Conservative rank/conditioning guard, not a singular-value estimate.
            if !diag.is_finite() || diag <= largest * 1e-12 || diag <= 0. {
                return Err(
                    "近似方程式が特異または悪条件です。制御点数を減らしてください。".into(),
                );
            }
            let mut v = self.rhs[j];
            for (&a, p) in self.upper[j * self.n + j + 1..(j + 1) * self.n]
                .iter()
                .zip(&x[j + 1..])
            {
                for (q, b) in v.iter_mut().zip(p) {
                    *q -= a * b;
                }
            }
            x[j] = v.map(|q| q / diag);
            if x[j].iter().any(|v| !v.is_finite()) {
                return Err("近似の制御点が有限ではありません。".into());
            }
        }
        Ok(x)
    }
}

// Use the existing span search. Only the local collocation row is constructed here;
// unlike the SolidCraft surface-basis API this also supports curve degrees 8–12.
// Neither the shared basis kernel nor the NURBS point evaluator is modified.
fn basis_row(
    knots: &[f64],
    degree: usize,
    count: usize,
    t: f64,
) -> R<(usize, [f64; MAX_DEGREE + 1])> {
    let span = find_span(knots, degree, count, t).ok_or("近似パラメータが区間外です。")?;
    let mut basis = [0.; MAX_DEGREE + 1];
    let mut left = [0.; MAX_DEGREE + 1];
    let mut right = left;
    basis[0] = 1.;
    for j in 1..=degree {
        left[j] = t - knots[span + 1 - j];
        right[j] = knots[span + j] - t;
        let mut saved = 0.;
        for r in 0..j {
            let den = right[r + 1] + left[j - r];
            let tmp = if den > 0. { basis[r] / den } else { 0. };
            basis[r] = saved + right[r + 1] * tmp;
            saved = left[j - r] * tmp;
        }
        basis[j] = saved;
    }
    Ok((span - degree, basis))
}

fn knots(params: &[f64], options: FitOptions) -> Vec<f64> {
    let (n, p) = (options.count, options.degree);
    if options.periodic {
        // Match NurbsCurve::uniform's periodic extension exactly.
        return (0..n + 2 * p + 1)
            .map(|i| (i as f64 - p as f64) / n as f64)
            .collect();
    }
    let mut k = vec![0.; p + 1];
    for j in 1..n - p {
        let fraction = j as f64 / (n - p) as f64;
        let sample = fraction * (params.len() - 1) as f64;
        let i = (sample.floor() as usize).min(params.len() - 2);
        let q = params[i] + (params[i + 1] - params[i]) * (sample - i as f64);
        // Blend a sample quantile with uniform chord spacing: strictly increasing
        // even when many samples cluster in one region.
        k.push(if options.arc_length_weights {
            fraction
        } else {
            0.5 * fraction + 0.5 * q
        });
    }
    k.extend(std::iter::repeat_n(1., p + 1));
    k
}

// Eliminate fixed endpoint controls exactly instead of adding large penalty rows.
fn term(
    row: &mut [f64],
    rhs: &mut Point3,
    ends: [Point3; 2],
    periodic: bool,
    index: usize,
    value: f64,
) {
    if periodic {
        let i = index % row.len();
        row[i] += value;
    } else if index == 0 || index == row.len() + 1 {
        let p = ends[usize::from(index != 0)];
        for (r, q) in rhs.iter_mut().zip(p) {
            *r -= value * q;
        }
    } else {
        row[index - 1] += value;
    }
}

fn sample_weight(params: &[f64], i: usize, options: FitOptions) -> f64 {
    let last = params.len() - 1;
    if options.arc_length_weights {
        let a = params[i.saturating_sub(1)];
        let b = params[(i + 1).min(last)];
        0.5 * (b - a)
    } else if options.periodic && i == last {
        0.
    } else {
        1. / (params.len() - usize::from(options.periodic)) as f64
    }
}

/// Fit an ordered sequence. Adjacent identical points are collapsed; a periodic
/// sequence gets a closing chord if needed. Open endpoints are fixed exactly.
/// Cancellation is checked during input preparation, QR and residual measurement.
pub fn fit(points: &[Point3], options: FitOptions, stop: Stop) -> R<FitResult> {
    validate(options)?;
    stopped(stop)?;
    if !(2..=limits::MAX_SAMPLES).contains(&points.len()) {
        return Err("近似点数が範囲外です。".into());
    }
    let mut samples = Vec::with_capacity(points.len());
    for &p in points {
        stopped(stop)?;
        if p.iter().any(|v| !v.is_finite()) {
            return Err("近似点に無効な座標があります。".into());
        }
        if samples.last() != Some(&p) {
            samples.push(p);
        }
    }
    if options.periodic && samples.first() != samples.last() {
        if samples.len() == limits::MAX_SAMPLES {
            return Err("閉曲線の近似点数が上限を超えます。".into());
        }
        samples.push(samples[0]);
    }
    let unique = samples.len().saturating_sub(usize::from(options.periodic));
    if unique < 2 || (unique < options.count && options.smoothing == 0.) {
        return Err("近似点が不足しています。制御点数を減らしてください。".into());
    }

    // Solve in a translated, dimensionless frame, then restore model coordinates.
    let origin = samples[0];
    let mut local: Vec<_> = samples.iter().map(|&p| sub(p, origin)).collect();
    if local.iter().flatten().any(|v| !v.is_finite()) {
        return Err("近似点の座標範囲が大きすぎます。".into());
    }
    let scale = local.iter().flatten().fold(0.0_f64, |a, b| a.max(b.abs()));
    if scale <= 0. {
        return Err("近似する曲線に長さがありません。".into());
    }
    for p in &mut local {
        *p = p.map(|v| v / scale);
    }
    let mut params = Vec::with_capacity(local.len());
    params.push(0.);
    let mut length = 0.;
    for w in local.windows(2) {
        length += norm(sub(w[1], w[0]));
        params.push(length);
    }
    if !length.is_finite() || length <= 0. {
        return Err("近似点の弦長が無効です。".into());
    }
    for u in &mut params {
        *u /= length;
    }

    let n = options.count;
    let p = options.degree;
    let k = knots(&params, options);
    let actual = n + if options.periodic { p } else { 0 };
    let unknowns = if options.periodic { n } else { n - 2 };
    let ends = [local[0], local[local.len() - 1]];
    let mut qr = Qr::new(unknowns);
    let mut row = vec![0.; unknowns];
    for (i, (&u, &point)) in params.iter().zip(&local).enumerate() {
        stopped(stop)?;
        let weight = sample_weight(&params, i, options).sqrt();
        if weight == 0. {
            continue;
        }
        row.fill(0.);
        let mut rhs = point;
        let (first, basis) = basis_row(&k, p, actual, u)?;
        for (j, &b) in basis.iter().take(p + 1).enumerate() {
            term(&mut row, &mut rhs, ends, options.periodic, first + j, b);
        }
        for b in &mut row {
            *b *= weight;
        }
        qr.push(&mut row, rhs.map(|v| v * weight));
    }

    let differences = if options.periodic { n } else { n - 2 };
    if options.smoothing > 0. && differences > 0 {
        let w = (options.smoothing / differences as f64).sqrt();
        for i in 0..differences {
            stopped(stop)?;
            row.fill(0.);
            let mut rhs = [0.; 3];
            for (j, coefficient) in [w, -2. * w, w].into_iter().enumerate() {
                term(
                    &mut row,
                    &mut rhs,
                    ends,
                    options.periodic,
                    i + j,
                    coefficient,
                );
            }
            qr.push(&mut row, rhs);
        }
    }

    stopped(stop)?;
    let mut controls = qr.solve()?;
    if !options.periodic {
        controls.insert(0, ends[0]);
        controls.push(ends[1]);
    }
    for point in &mut controls {
        for (v, o) in point.iter_mut().zip(origin) {
            *v = v.mul_add(scale, o);
        }
    }
    let curve = if options.periodic {
        NurbsCurve::uniform(controls, p, true)?
    } else {
        controls[0] = samples[0];
        controls[n - 1] = samples[samples.len() - 1];
        NurbsCurve::new(p, controls, vec![1.; n], k)?
    };

    let mut max_error = 0.0_f64;
    let mut rms_error = 0.0_f64;
    for (i, (&u, &point)) in params.iter().zip(&samples).enumerate() {
        stopped(stop)?;
        let error = norm(sub(curve.point(u)?, point));
        if !error.is_finite() {
            return Err("近似誤差が有限ではありません。".into());
        }
        max_error = max_error.max(error);
        rms_error = rms_error.hypot(error * sample_weight(&params, i, options).sqrt());
    }
    if options.max_error.is_some_and(|limit| max_error > limit) {
        return Err(format!("近似誤差 {max_error:.6e} が許容誤差を超えました。"));
    }
    Ok(FitResult {
        curve,
        rms_error,
        max_error,
        sample_count: samples.len(),
    })
}

/// Try a bounded increasing sequence of control counts, returning the first fit
/// meeting the sampled tolerance. Not a search for the globally minimal count.
pub fn fit_to_tolerance(
    points: &[Point3],
    mut options: FitOptions,
    max_count: usize,
    stop: Stop,
) -> R<FitResult> {
    validate(options)?;
    let tolerance = options
        .max_error
        .ok_or("近似の許容誤差を指定してください。")?;
    if !(options.count..=MAX_CONTROLS).contains(&max_count) {
        return Err("近似の最大制御点数が無効です。".into());
    }
    options.max_error = None;
    loop {
        let result = fit(points, options, stop)?;
        if result.max_error <= tolerance {
            return Ok(result);
        }
        if options.count == max_count {
            return Err(format!(
                "最大制御点数でも近似誤差 {:.6e} が許容誤差を超えました。",
                result.max_error
            ));
        }
        options.count = (options.count * 2).min(max_count);
    }
}

/// Sample existing mathematical geometry at its true points, including every
/// active knot boundary. The extra grid avoids underdetermined fits of lines.
pub fn fit_geometry(g: &CurveGeometry, options: FitOptions, stop: Stop) -> R<FitResult> {
    validate(options)?;
    stopped(stop)?;
    let breaks = g.breaks();
    let spans = breaks.len().saturating_sub(1);
    let uniform = options.count * 8;
    let available = limits::MAX_SAMPLES - uniform - 3;
    if spans == 0 || spans > available {
        return Err("近似する曲線の区間数が上限を超えます。".into());
    }
    let subdiv = (available / spans).clamp(1, 16);
    let mut params = Vec::with_capacity(spans * subdiv + uniform + 2);
    for w in breaks.windows(2) {
        stopped(stop)?;
        for i in 0..subdiv {
            let t = i as f64 / subdiv as f64;
            params.push(w[0] + (w[1] - w[0]) * t);
        }
    }
    params.extend((0..=uniform).map(|i| i as f64 / uniform as f64));
    params.sort_by(f64::total_cmp);
    params.dedup();
    let mut points = Vec::with_capacity(params.len());
    for t in params {
        stopped(stop)?;
        points.push(g.point(t)?);
    }
    fit(&points, options, stop)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(count: usize) -> FitOptions {
        FitOptions {
            count,
            degree: 3,
            periodic: false,
            smoothing: 0.,
            arc_length_weights: false,
            max_error: None,
        }
    }

    fn wave(n: usize) -> Vec<Point3> {
        (0..n)
            .map(|i| {
                let t = i as f64 / (n - 1) as f64;
                [t * 20., (t * 9.).sin(), (t * 4.).cos()]
            })
            .collect()
    }

    #[test]
    fn line_endpoints_and_large_translation() {
        for origin in [0., 1e12] {
            let points: Vec<_> = (0..=100)
                .map(|i| [origin + i as f64 * 0.25, origin, -origin])
                .collect();
            let mut opts = options(12);
            opts.max_error = Some(0.002);
            let result = fit(&points, opts, &|| false).unwrap();
            assert_eq!(result.curve.point(0.).unwrap(), points[0]);
            assert_eq!(result.curve.point(1.).unwrap(), points[100]);
            assert!(result.max_error < if origin == 0. { 1e-10 } else { 0.002 });
            assert_eq!(result.curve.control_points().len(), 12);
        }
    }

    #[test]
    fn qr_matches_independent_two_variable_solution() {
        let mut qr = Qr::new(2);
        for (mut row, y) in [([1., 0.], 1.), ([1., 1.], 2.), ([1., 2.], 4.)] {
            qr.push(&mut row, [y; 3]);
        }
        let x = qr.solve().unwrap();
        // Normal-equation analytic oracle: intercept 5/6, slope 3/2.
        assert!((x[0][0] - 5. / 6.).abs() < 1e-12);
        assert!((x[1][0] - 1.5).abs() < 1e-12);
        let mut singular = Qr::new(2);
        singular.push(&mut [1., 1.], [1.; 3]);
        assert!(singular.solve().is_err());
    }

    #[test]
    fn tolerance_and_more_controls() {
        let points = wave(1001);
        let coarse = fit(&points, options(4), &|| false).unwrap();
        let fine = fit(&points, options(32), &|| false).unwrap();
        assert!(fine.rms_error < coarse.rms_error * 0.1);
        assert!(fine.max_error < 0.01);
        let mut opts = options(4);
        opts.max_error = Some(0.01);
        assert!(fit(&points, opts, &|| false).is_err());
        let adaptive = fit_to_tolerance(&points, opts, 32, &|| false).unwrap();
        assert!(adaptive.max_error <= 0.01);
        assert!(adaptive.curve.control_points().len() > 4);
        assert!(fit_to_tolerance(&points, opts, 4, &|| false).is_err());
    }

    #[test]
    fn smoothing_preserves_endpoints_and_reduces_second_differences() {
        let mut points = wave(501);
        for (i, p) in points.iter_mut().enumerate() {
            p[1] += if i % 2 == 0 { 0.1 } else { -0.1 };
        }
        let plain = fit(&points, options(24), &|| false).unwrap();
        let mut opts = options(24);
        opts.smoothing = 0.1;
        let smooth = fit(&points, opts, &|| false).unwrap();
        let roughness = |c: &NurbsCurve| {
            c.control_points()
                .windows(3)
                .map(|w| norm(sub(sub(w[2], w[1]), sub(w[1], w[0]))).powi(2))
                .sum::<f64>()
        };
        assert!(roughness(&smooth.curve) < roughness(&plain.curve));
        assert_eq!(smooth.curve.point(0.).unwrap(), points[0]);
        assert_eq!(smooth.curve.point(1.).unwrap(), points[500]);
    }

    #[test]
    fn periodic_seam_and_degree_range() {
        let circle: Vec<_> = (0..720)
            .map(|i| {
                let t = std::f64::consts::TAU * i as f64 / 720.;
                [t.cos(), t.sin(), 0.]
            })
            .collect();
        let mut opts = options(24);
        opts.periodic = true;
        let result = fit(&circle, opts, &|| false).unwrap();
        assert!(result.curve.periodic());
        assert!(
            norm(sub(
                result.curve.point(0.).unwrap(),
                result.curve.point(1.).unwrap()
            )) < 1e-12
        );
        assert!(result.max_error < 1e-3);
        for degree in 1..=MAX_DEGREE {
            let mut opts = options(degree + 3);
            opts.degree = degree;
            let result = fit(&wave(301), opts, &|| false).unwrap();
            assert_eq!(result.curve.degree(), degree);
            assert!(result.max_error.is_finite());
        }
    }

    #[test]
    fn invalid_and_cancelled_and_sparse_geometry() {
        let opts = options(8);
        assert!(fit(&[[0.; 3]; 10], opts, &|| false).is_err());
        assert!(fit(&[[f64::NAN; 3]; 10], opts, &|| false).is_err());
        assert!(fit(&wave(100), opts, &|| true).is_err());
        let line = CurveGeometry::nurbs(
            NurbsCurve::polyline(vec![[0.; 3], [10., 0., 0.]], false).unwrap(),
        );
        let result = fit_geometry(&line, opts, &|| false).unwrap();
        assert!(result.max_error < 1e-10);
    }

    #[test]
    fn rebuild_adapter_preserves_source_orientation_and_legacy_lines() {
        use crate::model::Curve;

        let source = CurveGeometry::nurbs(
            NurbsCurve::bezier(vec![
                [0., 0., 0.],
                [3., 4., 0.],
                [8., 2., 1.],
                [10., 0., 0.],
            ])
            .unwrap(),
        )
        .reversed();
        let input = Curve {
            points: vec![],
            closed: false,
            geometry: Some(source.clone()),
        };
        let result = super::super::rebuild_curve(&input, 16, 3, &|| false).unwrap();
        let g = result.geometry.unwrap();
        assert_eq!(g.point(0.).unwrap(), source.point(0.).unwrap());
        assert_eq!(g.point(1.).unwrap(), source.point(1.).unwrap());
        assert!(!result.closed);
        assert_eq!(g.as_nurbs().unwrap().control_points().len(), 16);

        let input = Curve {
            points: vec![[1., 2., 3.], [11., 2., 3.]],
            closed: false,
            geometry: None,
        };
        let result = super::super::rebuild_curve(&input, 8, 3, &|| false).unwrap();
        let g = result.geometry.unwrap();
        for i in 0..=100 {
            let t = i as f64 / 100.;
            assert!(norm(sub(g.point(t).unwrap(), [1. + 10. * t, 2., 3.])) < 1e-10);
        }
    }

    #[test]
    fn cancellation_during_large_fit_and_invalid_options() {
        let points = wave(1000);
        let calls = std::cell::Cell::new(0);
        let stop = || {
            calls.set(calls.get() + 1);
            calls.get() > 1100
        };
        assert_eq!(
            fit(&points, options(32), &stop).unwrap_err(),
            super::super::STOPPED
        );
        let mut opts = options(32);
        opts.smoothing = f64::INFINITY;
        assert!(fit(&points, opts, &|| false).is_err());
        opts.smoothing = 0.;
        opts.max_error = Some(-1.);
        assert!(fit(&points, opts, &|| false).is_err());
    }

    #[test]
    #[ignore = "release timing probe; run explicitly"]
    fn fit_20k_timing() {
        let points = wave(limits::MAX_SAMPLES);
        for count in [16, 64, 128] {
            let start = std::time::Instant::now();
            let result = fit(&points, options(count), &|| false).unwrap();
            eprintln!(
                "samples={} controls={count} elapsed={:?} rms={:.6e} max={:.6e}",
                result.sample_count,
                start.elapsed(),
                result.rms_error,
                result.max_error
            );
            assert!(result.max_error < 0.1);
        }
    }
}
