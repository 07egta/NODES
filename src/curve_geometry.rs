//! Independent mathematical curves. No Rhino runtime, third-party geometry code, or mesh
//! approximation is involved in point/derivative evaluation. All coordinates are f64.
//! A CurveGeometry shares its immutable basis and an oriented parameter interval; its
//! normalized parameter is distinct from its arc length. See docs/CURVE_ENGINE.md.
use std::{
    f64::consts::{PI, TAU},
    sync::Arc,
};

mod certified_quadratic_length;
mod evaluation;
mod high_order;
mod scalar_length_fast;
mod scalar_quadratic_length;
mod scalar_rational_length;
mod stationary_length;
pub use high_order::{KnotSide, MAX_CURVE_DERIVATIVE};

pub type Point3 = [f64; 3];
type H = [f64; 4];
type R<T> = Result<T, String>;
pub const MAX_DEGREE: usize = 12;
pub const MAX_CONTROLS: usize = 8193;
pub const MAX_PREVIEW: usize = 4096;
const MAX_QUAD_WORK: usize = 200_000;
const ARC_INVERSE_STEPS: usize = 42;
const DEFAULT_ARC_TOLERANCE: ArcTolerance = ArcTolerance {
    absolute: 1e-9,
    relative: 1e-9,
};
const ARC_NONCONVERGENCE: &str = "弧長計算が収束しません。曲線を分割してください。";
const ARC_BUDGET: &str = "弧長計算の予算を超えました。";

pub mod control_edit;

pub fn add(a: Point3, b: Point3) -> Point3 {
    std::array::from_fn(|i| a[i] + b[i])
}
pub fn sub(a: Point3, b: Point3) -> Point3 {
    std::array::from_fn(|i| a[i] - b[i])
}
pub fn scale(a: Point3, s: f64) -> Point3 {
    a.map(|v| v * s)
}
pub fn dot(a: Point3, b: Point3) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
pub fn cross(a: Point3, b: Point3) -> Point3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub fn norm(a: Point3) -> f64 {
    a[0].hypot(a[1]).hypot(a[2])
}
pub fn unit(a: Point3) -> R<Point3> {
    let d = norm(a);
    if d <= 0. || !d.is_finite() {
        return Err("接線または方向が定義できません。".into());
    }
    Ok(a.map(|x| x / d))
}
fn finite(p: Point3) -> bool {
    p.iter().all(|x| x.is_finite())
}
fn checked(p: Point3) -> R<Point3> {
    if finite(p) {
        Ok(p)
    } else {
        Err("曲線の計算結果が有限ではありません。".into())
    }
}
fn check_t(t: f64, a: f64, b: f64) -> R<()> {
    if t.is_finite() && t >= a && t <= b {
        Ok(())
    } else {
        Err("曲線パラメータが区間外です。".into())
    }
}
fn stopped(cancel: &dyn Fn() -> bool) -> R<()> {
    if cancel() {
        Err("計算を停止しました。".into())
    } else {
        Ok(())
    }
}
fn xyz(v: H) -> Point3 {
    [v[0], v[1], v[2]]
}
fn mix(a: H, b: H, t: f64) -> H {
    std::array::from_fn(|i| (1. - t) * a[i] + t * b[i])
}
fn span(p: usize, count: usize, knots: &[f64], t: f64) -> usize {
    if count == p + 1 || t == knots[count] {
        count - 1
    } else {
        (knots.partition_point(|x| *x <= t) - 1).clamp(p, count - 1)
    }
}
// Locally evaluate a homogeneous B-spline. Repeated knots are handled by taking the
// right-hand span, except at the final endpoint. The triangular recurrence is de Boor.
fn deboor_in_span(p: usize, s: usize, k: &[f64], t: f64, control: impl Fn(usize) -> H) -> H {
    let mut d = [[0.; 4]; MAX_DEGREE + 1];
    for (j, v) in d.iter_mut().take(p + 1).enumerate() {
        *v = control(s - p + j);
    }
    for r in 1..=p {
        for j in (r..=p).rev() {
            let i = s - p + j;
            let den = k[i + p - r + 1] - k[i];
            let alpha = if den == 0. { 0. } else { (t - k[i]) / den };
            d[j] = mix(d[j - 1], d[j], alpha);
        }
    }
    d[p]
}
fn clamped_knots(count: usize, p: usize) -> Vec<f64> {
    (0..count + p + 1)
        .map(|j| {
            if j <= p {
                0.
            } else if j >= count {
                1.
            } else {
                (j - p) as f64 / (count - p) as f64
            }
        })
        .collect()
}

/// Parameter spacing of the interpolation sites, before averaged knots are built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterpolationParameterization {
    Uniform,
    ChordLength,
    Centripetal,
}

/// Non-uniform rational B-spline with a complete knot vector (count + degree + 1).
/// Homogeneous coordinates are retained internally; exported weights are normalized by a
/// common factor (which does not change the locus). Only positive weights are supported.
#[derive(Clone, Debug, PartialEq)]
pub struct NurbsCurve {
    degree: usize,
    knots: Vec<f64>,
    h: Vec<H>,
    periodic: bool,
}
impl NurbsCurve {
    pub fn new(degree: usize, points: Vec<Point3>, weights: Vec<f64>, knots: Vec<f64>) -> R<Self> {
        let n = points.len();
        if degree == 0
            || degree > MAX_DEGREE
            || n <= degree
            || n > MAX_CONTROLS
            || weights.len() != n
            || knots.len() != n + degree + 1
            || points.iter().any(|p| !finite(*p))
            || weights.iter().any(|w| !w.is_finite() || *w <= 0.)
            || knots.iter().any(|u| !u.is_finite())
            || knots.windows(2).any(|w| w[0] > w[1])
            || !((knots[n] - knots[degree]).is_finite() && knots[n] > knots[degree])
            || knots[degree] >= knots[degree + 1]
            || knots[n - 1] >= knots[n]
        {
            return Err("NURBS の次数・制御点・重み・ノット区間が無効です。".into());
        }
        let mut i = 0;
        while i < knots.len() {
            let mut j = i + 1;
            while j < knots.len() && knots[j] == knots[i] {
                j += 1;
            }
            let inner = knots[i] > knots[degree] && knots[i] < knots[n];
            if j - i > degree + usize::from(!inner) {
                return Err("ノットの多重度が次数の上限を超えています。".into());
            }
            i = j;
        }
        let max = weights.iter().copied().fold(0., f64::max);
        let mut h = Vec::with_capacity(n);
        for (p, w) in points.into_iter().zip(weights) {
            let w = w / max;
            if w < 1e-12 {
                return Err("NURBS の重みの比が大きすぎます。".into());
            }
            h.push([p[0] * w, p[1] * w, p[2] * w, w]);
        }
        Ok(Self {
            degree,
            knots,
            h,
            periodic: false,
        })
    }
    pub fn uniform(points: Vec<Point3>, degree: usize, periodic: bool) -> R<Self> {
        let n = points.len();
        if degree == 0 || degree > MAX_DEGREE {
            return Err(format!(
                "NURBS の次数は 1 から {MAX_DEGREE} にしてください。"
            ));
        }
        if n <= degree {
            return Err("制御点数は次数より多くしてください。".into());
        }
        if n > MAX_CONTROLS || (periodic && n + degree > MAX_CONTROLS) {
            return Err(format!("制御点数が多すぎます（最大 {MAX_CONTROLS} 点）。"));
        }
        if periodic {
            let mut p = points;
            p.extend_from_within(..degree);
            let count = p.len();
            let k = (0..count + degree + 1)
                .map(|i| (i as f64 - degree as f64) / n as f64)
                .collect();
            let mut c = Self::new(degree, p, vec![1.; count], k)?;
            c.periodic = true;
            Ok(c)
        } else {
            Self::new(degree, points, vec![1.; n], clamped_knots(n, degree))
        }
    }
    pub fn bezier(points: Vec<Point3>) -> R<Self> {
        let p = points.len().checked_sub(1).ok_or("制御点がありません。")?;
        Self::uniform(points, p, false)
    }
    pub fn polyline(mut points: Vec<Point3>, closed: bool) -> R<Self> {
        if closed
            && points.first() != points.last()
            && let Some(p) = points.first().copied()
        {
            points.push(p);
        }
        Self::uniform(points, 1, false)
    }
    pub fn degree(&self) -> usize {
        self.degree
    }
    pub fn knots(&self) -> &[f64] {
        &self.knots
    }
    pub fn weights(&self) -> Vec<f64> {
        self.h.iter().map(|h| h[3]).collect()
    }
    pub fn control_points(&self) -> Vec<Point3> {
        self.h.iter().map(|h| xyz(*h).map(|x| x / h[3])).collect()
    }
    pub fn periodic(&self) -> bool {
        self.periodic
    }
    pub fn domain(&self) -> [f64; 2] {
        [self.knots[self.degree], self.knots[self.h.len()]]
    }
    fn homogeneous(&self, t: f64) -> H {
        self.homogeneous_in_span(t, span(self.degree, self.h.len(), &self.knots, t))
    }
    fn first_control(&self, j: usize) -> H {
        let p = self.degree;
        let d = self.knots[j + p + 1] - self.knots[j + 1];
        if d == 0. {
            [0.; 4]
        } else {
            std::array::from_fn(|i| (self.h[j + 1][i] - self.h[j][i]) * (p as f64 / d))
        }
    }
    fn second_control(&self, j: usize) -> H {
        let p = self.degree;
        let d = self.knots[j + p + 1] - self.knots[j + 2];
        if d == 0. {
            [0.; 4]
        } else {
            let a = self.first_control(j);
            let b = self.first_control(j + 1);
            std::array::from_fn(|i| (b[i] - a[i]) * ((p - 1) as f64 / d))
        }
    }
    pub fn point(&self, t: f64) -> R<Point3> {
        let [a, b] = self.domain();
        check_t(t, a, b)?;
        let h = self.homogeneous(t);
        checked(xyz(h).map(|x| x / h[3]))
    }
    /// Returns C, C', C'' with respect to the native knot parameter (one-sided at knots).
    pub fn derivatives(&self, t: f64) -> R<[Point3; 3]> {
        let [a, b] = self.domain();
        check_t(t, a, b)?;
        self.derivatives_in_span(t, span(self.degree, self.h.len(), &self.knots, t))
    }
    /// Single interior knot insertion in homogeneous coordinates, preserving the locus.
    /// Periodic knot insertion needs a separate periodic representation and is rejected.
    pub fn insert_knot(&self, t: f64) -> R<Self> {
        let [a, b] = self.domain();
        let p = self.degree;
        let n = self.h.len();
        if self.periodic || !t.is_finite() || t <= a || t >= b || n == MAX_CONTROLS {
            return Err("内部ノットのみ挿入できます（周期曲線は未対応）。".into());
        }
        let s = self.knots.iter().filter(|u| **u == t).count();
        if s >= p {
            return Err("ノットの多重度が上限です。".into());
        }
        let k = span(p, n, &self.knots, t);
        let mut h = Vec::with_capacity(n + 1);
        for i in 0..=n {
            h.push(if i <= k - p {
                self.h[i]
            } else if i > k - s {
                self.h[i - 1]
            } else {
                let alpha = (t - self.knots[i]) / (self.knots[i + p] - self.knots[i]);
                mix(self.h[i - 1], self.h[i], alpha)
            });
        }
        let mut knots = self.knots.clone();
        knots.insert(k + 1, t);
        Ok(Self {
            degree: p,
            knots,
            h,
            periodic: false,
        })
    }
    // In a clamped, unweighted cubic with exactly one interior knot, an
    // exact floating-point Boehm insertion witness can distinguish a smooth
    // subdivided cubic from an actual third-derivative break. Comparing jets
    // alone amplifies control rounding by the inverse cube of a short span.
    // Never relax the jet tolerance: accept this fallback only when a single
    // cubic regenerates all three interior controls by the same insert mix.
    fn cubic_insertion_witness(&self, k: f64) -> Option<Self> {
        let [a, b] = self.domain();
        if self.periodic
            || self.degree != 3
            || self.h.len() != 5
            || self.knots[..4] != [a; 4]
            || self.knots[4] != k
            || self.knots[5..] != [b; 4]
            || self.h.iter().any(|h| h[3] != 1.)
        {
            return None;
        }
        let t = (k - a) / (b - a);
        if !(t > 0. && t < 1.) {
            return None;
        }
        let s = 1. - t;
        // Inversion can land a few representable values away due to rounding.
        // The search is bounded, and a candidate always needs exact replay.
        let near = |x: f64| {
            let mut low = x;
            let mut high = x;
            std::iter::once(x).chain((0..4).flat_map(move |_| {
                low = low.next_down();
                high = high.next_up();
                [low, high]
            }))
        };
        let mut h = [self.h[0], [0., 0., 0., 1.], [0., 0., 0., 1.], self.h[4]];
        for axis in [0, 1, 2] {
            let [p0, q1, q2, q3, p3] = std::array::from_fn(|i| self.h[i][axis]);
            let blend = |x, y| mix([x; 4], [y; 4], t)[0];
            let matches = |x, y, expected: f64| blend(x, y).to_bits() == expected.to_bits();
            let solve = if t >= s {
                near((q1 - s * p0) / t).find_map(|x| {
                    (x.is_finite() && matches(p0, x, q1)).then_some(())?;
                    near((q2 - s * x) / t)
                        .find(|&y| y.is_finite() && matches(x, y, q2) && matches(y, p3, q3))
                        .map(|y| (x, y))
                })
            } else {
                near((q3 - t * p3) / s).find_map(|y| {
                    (y.is_finite() && matches(y, p3, q3)).then_some(())?;
                    near((q2 - t * y) / s)
                        .find(|&x| x.is_finite() && matches(p0, x, q1) && matches(x, y, q2))
                        .map(|x| (x, y))
                })
            }?;
            (h[1][axis], h[2][axis]) = solve;
        }
        Some(Self {
            degree: 3,
            knots: [a; 4].into_iter().chain([b; 4]).collect(),
            h: Vec::from(h),
            periodic: false,
        })
    }

    /// Global chord-length interpolation (legacy entry point).
    pub fn interpolate(points: &[Point3], degree: usize, cancel: &dyn Fn() -> bool) -> R<Self> {
        Self::interpolate_with_parameterization(
            points,
            degree,
            InterpolationParameterization::ChordLength,
            cancel,
        )
    }

    /// Global open interpolation using averaged clamped knots and partial pivoting.
    /// Bounded dense solve; no implicit degree reduction or periodic interpolation.
    pub fn interpolate_with_parameterization(
        points: &[Point3],
        degree: usize,
        parameterization: InterpolationParameterization,
        cancel: &dyn Fn() -> bool,
    ) -> R<Self> {
        let n = points.len();
        if n > 128
            || degree == 0
            || degree > MAX_DEGREE
            || n <= degree
            || points.iter().any(|p| !finite(*p))
        {
            return Err("補間は 2〜128 点、点数未満の次数に対応します。".into());
        }
        let mut u = vec![0.; n];
        for i in 1..n {
            let d = norm(sub(points[i], points[i - 1]));
            if d == 0. || !d.is_finite() {
                return Err("隣り合う補間点が同じか無効です。".into());
            }
            let step = match parameterization {
                InterpolationParameterization::Uniform => 1.,
                InterpolationParameterization::ChordLength => d,
                InterpolationParameterization::Centripetal => d.sqrt(),
            };
            u[i] = u[i - 1] + step;
        }
        let len = u[n - 1];
        if !len.is_finite() {
            return Err("補間点間の距離が大きすぎます。".into());
        }
        for v in &mut u {
            *v /= len;
        }
        if u.windows(2).any(|w| w[0] >= w[1]) {
            return Err("補間パラメータを区別できません。".into());
        }
        let p = degree;
        let mut k = clamped_knots(n, p);
        for j in 1..n - p {
            k[j + p] = u[j..j + p].iter().sum::<f64>() / p as f64;
        }
        let mut m = vec![vec![0.; n + 3]; n];
        for i in 0..n {
            let t = u[i];
            let s = span(p, n, &k, t);
            // Local nonzero basis functions via the Cox-de Boor recurrence.
            let mut basis = [0.; MAX_DEGREE + 1];
            let mut left = [0.; MAX_DEGREE + 1];
            let mut right = left;
            basis[0] = 1.;
            for j in 1..=p {
                left[j] = t - k[s + 1 - j];
                right[j] = k[s + j] - t;
                let mut saved = 0.;
                for r in 0..j {
                    let den = right[r + 1] + left[j - r];
                    let tmp = if den == 0. { 0. } else { basis[r] / den };
                    basis[r] = saved + right[r + 1] * tmp;
                    saved = left[j - r] * tmp;
                }
                basis[j] = saved;
            }
            m[i][s - p..=s].copy_from_slice(&basis[..=p]);
            m[i][n..n + 3].copy_from_slice(&points[i]);
        }
        for j in 0..n {
            stopped(cancel)?;
            let pivot = (j..n)
                .max_by(|&a, &b| m[a][j].abs().total_cmp(&m[b][j].abs()))
                .unwrap();
            m.swap(j, pivot);
            let d = m[j][j];
            if d.abs() < 1e-13 || !d.is_finite() {
                return Err("補間方程式が特異または悪条件です。".into());
            }
            for v in &mut m[j][j..] {
                *v /= d;
            }
            let row = m[j].clone();
            for (i, r) in m.iter_mut().enumerate() {
                if i == j {
                    continue;
                }
                let f = r[j];
                for k in j..n + 3 {
                    r[k] -= f * row[k];
                }
            }
        }
        let c = Self::new(
            p,
            m.into_iter().map(|r| [r[n], r[n + 1], r[n + 2]]).collect(),
            vec![1.; n],
            k,
        )?;
        // Reject ill-conditioned systems rather than outputting a visibly wrong interpolant.
        let scale = points.iter().map(|p| norm(*p)).fold(1., f64::max);
        for (&t, &pt) in u.iter().zip(points) {
            if norm(sub(c.point(t)?, pt)) > 1e-9 * scale {
                return Err("補間精度を満たせません。".into());
            }
        }
        Ok(c)
    }
    fn affine(&self, f: &impl Fn(Point3) -> Point3) -> R<Self> {
        let points = self.control_points().into_iter().map(f).collect();
        let mut c = Self::new(self.degree, points, self.weights(), self.knots.clone())?;
        c.periodic = self.periodic;
        Ok(c)
    }
}

/// Analytic spiral/helix data; x and y are radial axes, rise is the total axial displacement.
/// The linear radius factor is 1 + radial_change*t, not a polyline approximation.
#[derive(Clone, Debug, PartialEq)]
enum Basis {
    Nurbs(NurbsCurve),
    Helix {
        origin: Point3,
        x: Point3,
        y: Point3,
        rise: Point3,
        turns: f64,
        radial_change: f64,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub struct CurveGeometry {
    basis: Arc<Basis>,
    interval: [f64; 2],
}
// Exact addition via an error-free transform with finite binary64 operations.
fn exact_reparam_sum(a: f64, b: f64) -> Option<f64> {
    let s = a + b;
    if !s.is_finite() {
        return None;
    }
    let a_virtual = s - b;
    let b_virtual = s - a_virtual;
    let residual = (a - a_virtual) + (b - b_virtual);
    (residual == 0.).then_some(s)
}

// Exact odd significand and power-of-two exponent of finite binary64,
// including subnormals. Composing two values uses at most 106 mantissa bits.
fn reparam_dyadic_parts(x: f64) -> Option<(bool, u64, i32)> {
    if !x.is_finite() || x == 0. {
        return None;
    }
    let bits = x.to_bits();
    let exp = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1_u64 << 52) - 1);
    let (mantissa, exponent) = if exp == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1_u64 << 52), exp - 1075)
    };
    let shift = mantissa.trailing_zeros();
    Some((bits >> 63 != 0, mantissa >> shift, exponent + shift as i32))
}

struct ExactReparamDivisor {
    span: f64,
    mantissa: u64,
    exponent: i32,
    power_of_two_scale: Option<f64>,
}

impl ExactReparamDivisor {
    fn new(span: f64) -> Option<Self> {
        let (negative, mantissa, exponent) = reparam_dyadic_parts(span)?;
        if negative {
            return None;
        }
        // Keep the previous inexpensive path for the ordinary normal
        // power-of-two reciprocal; the integer proof handles other spans.
        let scale = (mantissa == 1).then(|| 1. / span);
        let power_of_two_scale = scale.filter(|s| s.is_normal());
        Some(Self {
            span,
            mantissa,
            exponent,
            power_of_two_scale,
        })
    }

    fn quotient(&self, offset: f64) -> Option<f64> {
        if offset == 0. {
            return Some(offset);
        }
        if let Some(scale) = self.power_of_two_scale {
            let quotient = offset * scale;
            return (quotient.is_finite() && quotient / scale == offset).then_some(quotient);
        }
        let quotient = offset / self.span;
        let (an, am, ae) = reparam_dyadic_parts(offset)?;
        let (bn, bm, be) = reparam_dyadic_parts(quotient)?;
        // Prove q * span == offset without using a rounded floating product
        // or a floating residual that could underflow to zero.
        (an == bn
            && u128::from(am) == u128::from(bm) * u128::from(self.mantissa)
            && ae == be + self.exponent)
            .then_some(quotient)
    }
}

impl CurveGeometry {
    pub fn nurbs(nurbs: NurbsCurve) -> Self {
        let interval = nurbs.domain();
        Self {
            basis: Arc::new(Basis::Nurbs(nurbs)),
            interval,
        }
    }
    pub fn as_nurbs(&self) -> Option<&NurbsCurve> {
        match self.basis.as_ref() {
            Basis::Nurbs(c) => Some(c),
            _ => None,
        }
    }
    /// Simplify a clamped NURBS and bound its total position change in model
    /// units, at the same native parameter. Keep the oriented trim interval.
    pub fn reduce_knots(&self, tolerance: f64, cancel: &dyn Fn() -> bool) -> R<(Self, f64)> {
        use solidcraft_geom::bspline::{HPoint, MAX_SPLINE_DEGREE};
        use solidcraft_geom::spline_reduction::reduce_curve_knots;

        stopped(cancel)?;
        if !tolerance.is_finite() || tolerance < 0. {
            return Err("許容差は 0 以上の有限な値にしてください。".into());
        }
        let n = self.as_nurbs().ok_or("NURBS 曲線を接続してください。")?;
        if n.periodic || n.degree > MAX_SPLINE_DEGREE {
            return Err(format!(
                "両端をクランプした非周期の 1〜{MAX_SPLINE_DEGREE} 次 NURBS 曲線に対応しています。"
            ));
        }
        // Pass the stored homogeneous bits in both directions. Projecting,
        // normalizing and multiplying again would invalidate a tight bound.
        let controls: Vec<_> =
            n.h.iter()
                .map(|&[x, y, z, w]| HPoint { x, y, z, w })
                .collect();
        let reduction = reduce_curve_knots(n.degree, &n.knots, &controls, tolerance, cancel)
            .map_err(|_| "曲線の両端のノットをクランプしてから単純化してください。")?
            .ok_or("計算を停止しました。")?;
        let (knots, points) = reduction.value;
        if points.len() == controls.len() {
            return Ok((self.clone(), 0.));
        }
        let min = points.iter().map(|p| p.w).fold(f64::INFINITY, f64::min);
        let max = points.iter().map(|p| p.w).fold(0., f64::max);
        if min / max < 1e-12 {
            return Ok((self.clone(), 0.));
        }
        let reduced = NurbsCurve {
            degree: n.degree,
            knots,
            h: points.into_iter().map(|p| [p.x, p.y, p.z, p.w]).collect(),
            periodic: false,
        };
        let closed = self.closed()?;
        if closed {
            // Endpoint coincidence alone also accepts a collapsed point or
            // a segment traced twice. With a loose tolerance keep the input
            // if the active control hull has lost its second dimension.
            let [a, b] = self.interval;
            let active = reduced.h.iter().enumerate().filter(|(i, _)| {
                reduced.knots[*i] < a.max(b) && reduced.knots[*i + reduced.degree + 1] > a.min(b)
            });
            let origin = reduced.point(a)?;
            let mut axis = None;
            let has_width = active
                .filter_map(|(_, h)| {
                    let d = sub(xyz(*h).map(|x| x / h[3]), origin);
                    let scale = d.into_iter().map(f64::abs).fold(0., f64::max);
                    (scale > 0. && scale.is_finite()).then(|| d.map(|x| x / scale))
                })
                .any(|d| norm(cross(*axis.get_or_insert(d), d)) > 64. * f64::EPSILON);
            if reduced.h.len() < 4 || !has_width {
                return Ok((self.clone(), 0.));
            }
        }
        let result = Self::nurbs_on_interval(reduced, self.interval)?;
        if closed != result.closed()? {
            return Ok((self.clone(), 0.));
        }
        Ok((result, reduction.position_error_bound))
    }
    /// Rebuilds a NURBS geometry on the parameter interval it had when it was fixed
    /// (「値として固定」, see `baked.rs`). The interval must lie inside the curve's domain.
    pub fn nurbs_on_interval(nurbs: NurbsCurve, interval: [f64; 2]) -> R<Self> {
        let d = nurbs.domain();
        let (lo, hi) = (d[0].min(d[1]), d[0].max(d[1]));
        let inside = interval
            .iter()
            .all(|t| t.is_finite() && *t >= lo - 1e-12 && *t <= hi + 1e-12);
        if !inside || interval[0] == interval[1] {
            return Err("固定した曲線の範囲が無効です。".into());
        }
        Ok(Self {
            basis: Arc::new(Basis::Nurbs(nurbs)),
            interval,
        })
    }
    pub fn domain(&self) -> [f64; 2] {
        self.interval
    }
    pub fn periodic(&self) -> bool {
        self.as_nurbs().is_some_and(|c| {
            c.periodic()
                && (self.interval == c.domain() || self.interval == [c.domain()[1], c.domain()[0]])
        })
    }
    /// Exact rational conic arc from center and two radial axes; sweep radians, <= one turn.
    pub fn arc(center: Point3, x: Point3, y: Point3, start: f64, sweep: f64) -> R<Self> {
        // Compare unit axes: a cross product of tiny radii underflows to zero.
        let degenerate_axes = match (unit(x), unit(y)) {
            (Ok(ux), Ok(uy)) => norm(cross(ux, uy)) <= 1e-12,
            _ => true,
        };
        if !finite(center)
            || !finite(x)
            || !finite(y)
            || degenerate_axes
            || !start.is_finite()
            || !sweep.is_finite()
            || sweep == 0.
            || sweep.abs() > TAU
        {
            return Err("円弧・楕円の軸または角度が無効です。".into());
        }
        // A large start angle swallows a small sweep (start + step rounds to start).
        // Reduce it to one turn first; sin/cos are unchanged mathematically, and a
        // start inside one turn is left exactly as given.
        let start = if start.abs() >= TAU {
            start.rem_euclid(TAU)
        } else {
            start
        };
        let count = (sweep.abs() / (PI / 2.)).ceil() as usize;
        let step = sweep / count as f64;
        let mut points = Vec::with_capacity(2 * count + 1);
        let mut weights = Vec::with_capacity(2 * count + 1);
        let at = |t: f64, r: f64| add(center, scale(add(scale(x, t.cos()), scale(y, t.sin())), r));
        points.push(at(start, 1.));
        weights.push(1.);
        for j in 0..count {
            let mid = start + (j as f64 + 0.5) * step;
            let w = (step / 2.).cos();
            points.push(at(mid, 1. / w));
            weights.push(w);
            points.push(at(start + (j + 1) as f64 * step, 1.));
            weights.push(1.);
        }
        if sweep.abs() == TAU {
            let last = points.len() - 1;
            points[last] = points[0];
        }
        let mut knots = vec![0.; 3];
        for j in 1..count {
            knots.extend([j as f64 / count as f64; 2]);
        }
        knots.extend([1.; 3]);
        Ok(Self::nurbs(NurbsCurve::new(2, points, weights, knots)?))
    }
    pub fn circle(center: Point3, normal: Point3, radius: f64) -> R<Self> {
        if !radius.is_finite() || radius <= 0. {
            return Err("半径は正の値にしてください。".into());
        }
        let z = unit(normal)?;
        let helper = if z[0].abs() < 0.9 {
            [1., 0., 0.]
        } else {
            [0., 1., 0.]
        };
        let x = unit(sub(helper, scale(z, dot(helper, z))))?;
        Self::arc(
            center,
            scale(x, radius),
            scale(cross(z, x), radius),
            0.,
            TAU,
        )
    }
    /// Exact circle/arc through three ordered, non-collinear points.
    pub fn through_three(a: Point3, b: Point3, c: Point3, closed: bool) -> R<Self> {
        // Normalise by the largest coordinate difference first, so the area and
        // squared terms cannot overflow for huge inputs or underflow for tiny ones.
        let (du, dv) = (sub(b, a), sub(c, a));
        let scale_by = du
            .iter()
            .chain(dv.iter())
            .fold(0_f64, |m, x| m.max(x.abs()));
        if !scale_by.is_finite() || scale_by == 0. {
            return Err("3 点が重複またはほぼ一直線です。".into());
        }
        let u = du.map(|x| x / scale_by);
        let v = dv.map(|x| x / scale_by);
        let w = cross(u, v);
        let area = norm(w);
        if !area.is_finite() || area <= 1e-12 * norm(u) * norm(v) || norm(u) == 0. || norm(v) == 0.
        {
            return Err("3 点が重複またはほぼ一直線です。".into());
        }
        let z = unit(w)?;
        // Solve center in a local orthonormal frame, avoiding squared world coordinates.
        let ex = unit(u)?;
        let ey = cross(z, ex);
        let bx = norm(u);
        let cx = dot(v, ex);
        let cy = dot(v, ey);
        let ox = bx / 2.;
        let oy = (cx * (cx - bx) + cy * cy) / (2. * cy);
        let local = add(scale(ex, ox), scale(ey, oy));
        let center = checked(add(a, scale(local, scale_by)))?;
        let x = sub(a, center);
        let y = cross(z, x);
        // Angles from `a`, in the same normalised frame: products of world
        // coordinates overflow (or vanish) long before the arc itself does.
        let angle = |px: f64, py: f64| {
            let (dx, dy) = (px - ox, py - oy);
            (oy * dx - ox * dy)
                .atan2(-(ox * dx + oy * dy))
                .rem_euclid(TAU)
        };
        let end = angle(cx, cy);
        let middle = angle(bx, 0.);
        let sweep = if closed {
            TAU
        } else if middle < end {
            end
        } else {
            end - TAU
        };
        Self::arc(center, x, y, 0., sweep)
    }
    pub fn helix(
        origin: Point3,
        x: Point3,
        y: Point3,
        rise: Point3,
        turns: f64,
        radial_change: f64,
    ) -> R<Self> {
        if [origin, x, y, rise].iter().any(|p| !finite(*p))
            || !turns.is_finite()
            || turns.abs() > 100.
            || !radial_change.is_finite()
            || !(-1. ..=100.).contains(&radial_change)
        {
            return Err("らせんのパラメータが無効です。".into());
        }
        Ok(Self {
            basis: Arc::new(Basis::Helix {
                origin,
                x,
                y,
                rise,
                turns,
                radial_change,
            }),
            interval: [0., 1.],
        })
    }
    fn full_quadratic_unit_controls(&self) -> Option<[H; 3]> {
        let curve = self.clamped_quadratic_basis()?;
        let [lo, hi] = curve.domain();
        let [a, b, c] = curve.h.as_slice() else {
            return None;
        };
        let controls = if self.interval == [lo, hi] {
            [*a, *b, *c]
        } else if self.interval == [hi, lo] {
            [*c, *b, *a]
        } else {
            return None;
        };
        // A full clamped quadratic is a rational Bézier on the unit
        // interval. Its normalized evaluation need not round through the
        // native knot coordinates, regardless of the interval width.
        Some(controls)
    }

    fn full_quadratic_unit_jet(
        &self,
        t: f64,
        order: usize,
    ) -> Option<R<[Point3; MAX_CURVE_DERIVATIVE + 1]>> {
        let controls = self.full_quadratic_unit_controls()?;
        // Reorient controls, not t, to avoid a second round trip by 1 - t.
        // The native basis and its serialized clock are not changed.
        let side = if t == 1. {
            KnotSide::Left
        } else {
            KnotSide::Right
        };
        let jet = high_order::rational_jet(2, &[0., 0., 0., 1., 1., 1.], &controls, t, order, side);
        // The jet may center on a heavier control for its derivative rows. Keep
        // the point row bit-identical to the prepared closest-point evaluator,
        // which centers on the first control.
        Some(jet.map(|mut jet| {
            if let Ok(point) =
                high_order::UnitQuadraticPoint::new(controls).and_then(|prepared| prepared.point(t))
            {
                jet[0] = point;
            }
            jet
        }))
    }

    fn native(&self, t: f64) -> R<f64> {
        check_t(t, 0., 1.)?;
        Ok(if t == 0. {
            self.interval[0]
        } else if t == 1. {
            self.interval[1]
        } else {
            (1. - t) * self.interval[0] + t * self.interval[1]
        })
    }
    // A complete clamped degree-one span has its own normalized chart even
    // when rounding the stored native clock would collapse interior samples.
    fn full_clamped_line_controls(&self) -> Option<(H, H)> {
        let Basis::Nurbs(c) = self.basis.as_ref() else {
            return None;
        };
        if c.degree != 1 || c.periodic {
            return None;
        }
        let [first, last] = c.h.as_slice() else {
            return None;
        };
        let [lo0, lo1, hi0, hi1] = c.knots.as_slice() else {
            return None;
        };
        if lo0 != lo1 || hi0 != hi1 {
            return None;
        }
        if self.interval == [*lo0, *hi0] {
            Some((*first, *last))
        } else if self.interval == [*hi0, *lo0] {
            Some((*last, *first))
        } else {
            None
        }
    }
    pub fn point(&self, t: f64) -> R<Point3> {
        if let Some((start, end)) = self.full_clamped_line_controls() {
            check_t(t, 0., 1.)?;
            let h = mix(start, end, t);
            return checked(xyz(h).map(|x| x / h[3]));
        }
        if let Some(jet) = self.full_quadratic_unit_jet(t, 0) {
            return Ok(jet?[0]);
        }
        let u = self.native(t)?;
        match self.basis.as_ref() {
            Basis::Nurbs(c) => c.point(u),
            Basis::Helix {
                origin,
                x,
                y,
                rise,
                turns,
                radial_change,
            } => {
                let (s, c) = (TAU * turns * u).sin_cos();
                checked(add(
                    add(*origin, scale(*rise, u)),
                    scale(add(scale(*x, c), scale(*y, s)), 1. + radial_change * u),
                ))
            }
        }
    }
    /// Derivatives with respect to normalized parameter, including reversed intervals.
    pub fn derivatives(&self, t: f64) -> R<[Point3; 3]> {
        if let Some(jet) = self.full_quadratic_unit_jet(t, 2) {
            let [point, first, second, ..] = jet?;
            return Ok([point, first, second]);
        }
        self.derivatives_native_clock(t)
    }

    fn derivatives_native_clock(&self, t: f64) -> R<[Point3; 3]> {
        // The degree-one chart is exact on every clock, so arc-length
        // quadrature keeps it as well.
        if let Some((start, end)) = self.full_clamped_line_controls() {
            check_t(t, 0., 1.)?;
            let h = mix(start, end, t);
            let w = h[3];
            // For p = start + (end - start) * t*w1/W, differentiate
            // the scalar blend in normalized time before scaling geometry.
            let speed = (start[3] / w) * (end[3] / w);
            let acceleration = speed * (-2. * (end[3] - start[3]) / w);
            let a = xyz(start).map(|x| x / start[3]);
            let b = xyz(end).map(|x| x / end[3]);
            let scaled_delta = |factor: f64| {
                std::array::from_fn(|i| {
                    let d = b[i] - a[i];
                    if d.is_finite() {
                        d * factor
                    } else {
                        // Opposite-sign endpoints can overflow before a small
                        // factor makes their scaled difference representable.
                        b[i] * factor - a[i] * factor
                    }
                })
            };
            return Ok([
                checked(xyz(h).map(|x| x / w))?,
                checked(scaled_delta(speed))?,
                checked(scaled_delta(acceleration))?,
            ]);
        }
        let u = self.native(t)?;
        let [p, d, dd] = match self.basis.as_ref() {
            Basis::Nurbs(c) => c.derivatives(u)?,
            Basis::Helix {
                origin,
                x,
                y,
                rise,
                turns,
                radial_change,
            } => {
                let w = TAU * turns;
                let (s, c) = (w * u).sin_cos();
                let r = 1. + radial_change * u;
                let q = add(scale(*x, c), scale(*y, s));
                let q1 = scale(add(scale(*x, -s), scale(*y, c)), w);
                [
                    add(add(*origin, scale(*rise, u)), scale(q, r)),
                    add(*rise, add(scale(q, *radial_change), scale(q1, r))),
                    add(scale(q1, 2. * radial_change), scale(q, -r * w * w)),
                ]
            }
        };
        let d_u = self.interval[1] - self.interval[0];
        Ok([
            checked(p)?,
            checked(scale(d, d_u))?,
            checked(scale(dd, d_u * d_u))?,
        ])
    }
    pub fn tangent(&self, t: f64) -> R<Point3> {
        if let Some(jet) = self.full_quadratic_unit_jet(t, 1) {
            return unit(jet?[1]);
        }
        // A tangent only needs the first derivative. Do not let an unrelated
        // second-derivative overflow preempt the stable NURBS evaluation.
        if let Basis::Nurbs(curve) = self.basis.as_ref() {
            // Evaluate the tangent in local homogeneous coordinates. The native
            // right side deliberately matches the existing trimmed-knot convention.
            let native = self.native(t)?;
            let span = self.interval[1] - self.interval[0];
            if let Ok(jet) = curve.derivative_jet(native, 1, KnotSide::Right)
                && let Some(d) = jet.get(1)
                && let Ok(scaled) = checked(scale(*d, span))
            {
                return unit(scaled);
            }
        }
        unit(self.derivatives(t)?[1])
    }
    pub fn curvature(&self, t: f64) -> R<f64> {
        let (d, dd) = if let Some(jet) = self.full_quadratic_unit_jet(t, 2) {
            let [_, d, dd, ..] = jet?;
            (d, dd)
        } else {
            match self.basis.as_ref() {
                Basis::Nurbs(curve) => {
                    // Differentiate in local homogeneous coordinates before dividing
                    // by the weights so translation cannot dominate a small feature.
                    // Curvature is invariant under our affine parameter mapping;
                    // preserve the native right-hand knot convention.
                    let jet = curve.derivative_jet(self.native(t)?, 2, KnotSide::Right)?;
                    let [_, d, dd] = jet.as_slice() else {
                        return Err("曲率に必要な導関数がありません。".into());
                    };
                    (*d, *dd)
                }
                Basis::Helix { .. } => {
                    let [_, d, dd] = self.derivatives(t)?;
                    (d, dd)
                }
            }
        };
        let speed = norm(d);
        if speed == 0. || !speed.is_finite() {
            return Err("停留点の曲率は定義できません。".into());
        }
        let k = norm(cross(unit(d)?, scale(dd, 1. / speed))) / speed;
        if k.is_finite() {
            Ok(k)
        } else {
            Err("曲率が有限ではありません。".into())
        }
    }
    // Recognize an exact native hit or an exact normalized knot whose
    // native round trip misses. No fuzzy tolerance is applied; adjacent
    // parameters follow their actual native mapping otherwise.
    fn torsion_native_knot(&self, t: f64, u: f64, curve: &NurbsCurve) -> R<Option<f64>> {
        const AMBIGUOUS: &str =
            "異なるノットが同じ正規化位置に丸められ、ねじれを一意に定義できません。";
        if !(0. < t && t < 1.) {
            return Ok(None);
        }
        let [a, b] = self.interval;
        let step = b - a;
        if step == 0. {
            return Ok(None);
        }
        let knots = curve.knots();
        let start = knots.partition_point(|&k| k <= a.min(b));
        let end = knots.partition_point(|&k| k < a.max(b));
        let active = &knots[start..end];
        let project = |k| (k - a) / step;
        let (first, past) = if step > 0. {
            (
                active.partition_point(|&k| project(k) < t),
                active.partition_point(|&k| project(k) <= t),
            )
        } else {
            (
                active.partition_point(|&k| project(k) > t),
                active.partition_point(|&k| project(k) >= t),
            )
        };
        let projected = if first < past {
            let k = active[first];
            if k != active[past - 1] {
                return Err(AMBIGUOUS.into());
            }
            Some(k)
        } else {
            None
        };
        let exact = active
            .get(active.partition_point(|&k| k < u))
            .copied()
            .filter(|&k| k == u);
        if let (Some(left), Some(right)) = (projected, exact)
            && left != right
        {
            return Err(AMBIGUOUS.into());
        }
        Ok(projected.or(exact))
    }

    /// Frenet torsion from the exact curve derivatives, without sampling across knots.
    ///
    /// At a trimmed endpoint use the inward limit. At an interior knot the two-sided
    /// derivatives through order three must agree (within arithmetic rounding).
    pub fn torsion(&self, t: f64) -> R<f64> {
        if let Some(jet) = self.full_quadratic_unit_jet(t, 3) {
            return Self::torsion_from_jet(&jet?);
        }
        let u = self.native(t)?;
        let knot = self
            .as_nurbs()
            .map(|curve| {
                self.torsion_native_knot(t, u, curve)
                    .map(|k| k.map(|k| (curve, k)))
            })
            .transpose()?
            .flatten();
        let jet = if let Some((curve, k)) = knot {
            let step = self.interval[1] - self.interval[0];
            let normalized_jet = |curve: &NurbsCurve, side, step| -> R<Vec<Point3>> {
                let mut values = curve.derivative_jet(k, 3, side)?;
                for (order, value) in values.iter_mut().enumerate().skip(1) {
                    for _ in 0..order {
                        *value = checked(scale(*value, step))?;
                    }
                }
                Ok(values)
            };
            let (before, after) = if step < 0. {
                (KnotSide::Right, KnotSide::Left)
            } else {
                (KnotSide::Left, KnotSide::Right)
            };
            let left = normalized_jet(curve, before, step)?;
            let right = normalized_jet(curve, after, step)?;
            let continuous = left.iter().zip(&right).skip(1).all(|(a, b)| {
                let magnitude = a.iter().chain(b).fold(0.0_f64, |m, v| m.max(v.abs()));
                a.iter()
                    .zip(b)
                    .all(|(x, y)| (x - y).abs() <= 256.0 * f64::EPSILON * magnitude)
            });
            if continuous {
                right
            } else if let Some(witness) = curve.cubic_insertion_witness(k) {
                // The replay can have multiple representable preimages. Near
                // zero speed or curvature, one of them can turn control-point
                // roundoff into a finite but meaningless torsion. In full knot
                // domain units the guard is independent of trim and direction.
                let [a, b] = witness.domain();
                let jet = normalized_jet(&witness, after, b - a)?;
                let extent = curve
                    .h
                    .iter()
                    .chain(&witness.h)
                    .flat_map(|h| h[..3].iter())
                    .fold(0.0_f64, |m, x| m.max(x.abs()));
                let next = extent.next_up();
                let ulp = if next.is_finite() {
                    next - extent
                } else {
                    extent - extent.next_down()
                };
                // A cubic's first and second derivative amplify individual
                // control errors by at most 6 and 24, respectively. Use a
                // conservative margin for several ULPs and jet arithmetic;
                // this is not an interval certificate for arbitrary inputs.
                let noise = 2048.0 * ulp;
                let speed = norm(jet[1]);
                if !speed.is_finite()
                    || speed <= noise
                    || norm(cross(jet[1].map(|x| x / speed), jet[2])) <= noise
                {
                    return Err(
                        "ノット近傍の曲率を十分な精度で確認できないため、ねじれを定義できません。"
                            .into(),
                    );
                }
                jet
            } else {
                return Err(
                    "ノットで3階までの導関数の連続性を確認できないため、ねじれを定義できません。"
                        .into(),
                );
            }
        } else {
            // A representable interior t can round to the exact end of a
            // trim. In that case use its inward jet, not a span outside it.
            let jet_t = if u == self.interval[0] {
                0.
            } else if u == self.interval[1] {
                1.
            } else {
                t
            };
            self.derivative_jet(jet_t, 3, KnotSide::Right)?
        };
        Self::torsion_from_jet(&jet)
    }

    fn torsion_from_jet(jet: &[Point3]) -> R<f64> {
        let cr = cross(jet[1], jet[2]);
        let denom = dot(cr, cr);
        if denom <= f64::MIN_POSITIVE || !denom.is_finite() {
            return Err("曲率が0の点ではねじれを定義できません。".into());
        }
        let tau = dot(cr, jet[3]) / denom;
        if tau.is_finite() {
            Ok(tau)
        } else {
            Err("ねじれが有限ではありません。".into())
        }
    }
    pub fn closed(&self) -> R<bool> {
        let a = self.point(0.)?;
        let b = self.point(1.)?;
        if a == b {
            return Ok(true);
        }
        let gap = norm(sub(a, b));
        // Parameter speed is not a geometric tolerance: a short knot span can
        // make an ordinary open curve's end derivative arbitrarily large.
        // Estimate the active interval's geometric extent instead. Bound the
        // probes independently of the number of controls; an underestimated
        // extent conservatively reports "open", never widens the tolerance.
        // A tiny trim uses its own extent, not the extent of its whole basis.
        let mut extent = gap;
        let mut probe = |t| -> R<()> {
            extent = extent.max(norm(sub(self.point(t)?, a)));
            Ok(())
        };
        for t in [0.25, 0.5, 0.75] {
            probe(t)?;
        }
        let [lo, hi] = self.interval;
        match self.basis.as_ref() {
            Basis::Nurbs(c) => {
                let first = c.knots.partition_point(|k| *k <= lo.min(hi));
                let end = c.knots.partition_point(|k| *k < lo.max(hi));
                let count = end.saturating_sub(first);
                let samples = count.min(16);
                for j in 0..samples {
                    let index = first + j * (count - 1) / samples.saturating_sub(1).max(1);
                    probe((c.knots[index] - lo) / (hi - lo))?;
                }
            }
            Basis::Helix { turns, .. } => {
                // Uniform quarter points can all coincide on a many-turn helix.
                // An eighth-turn probe avoids that alias without visiting every turn.
                let turns = (turns * (hi - lo)).abs();
                if turns > 0. {
                    probe((0.125 / turns).min(0.5))?;
                }
            }
        }
        Ok(extent.is_finite() && extent > 0. && gap <= 1e-12 * extent)
    }
    pub fn subcurve(&self, start: f64, end: f64) -> R<Self> {
        let a = self.native(start)?;
        let b = self.native(end)?;
        if a == b {
            return Err("切り出し区間の長さがゼロです。".into());
        }
        Ok(Self {
            basis: self.basis.clone(),
            interval: [a, b],
        })
    }
    pub fn reversed(&self) -> Self {
        Self {
            basis: self.basis.clone(),
            interval: [self.interval[1], self.interval[0]],
        }
    }
    /// Normalize the actual NURBS clock so exact consumers and legacy saves use
    /// the same basis. Refuse a remap that cannot preserve all distinct knots.
    pub fn unit_domain(&self) -> R<Self> {
        const REFUSED: &str = "この曲線の形状を保ったままパラメータを 0〜1 にできません。";
        if self.interval == [0., 1.] || self.interval == [1., 0.] {
            return Ok(self.clone());
        }
        let n = self.as_nurbs().ok_or(REFUSED)?;
        if n.periodic() {
            return Err(REFUSED.into());
        }
        let [start, end] = self.interval;
        let (lo, hi) = (start.min(end), start.max(end));
        let [basis_lo, basis_hi] = n.domain();
        if !(lo < hi && basis_lo <= lo && hi <= basis_hi) {
            return Err(REFUSED.into());
        }
        let old = n.knots();
        // de Boor can subtract outer knots, not just the active basis limits.
        let span_is_finite = |knots: &[f64]| {
            knots
                .first()
                .zip(knots.last())
                .is_some_and(|(&a, &b)| (b - a).is_finite())
        };
        if !span_is_finite(old) {
            return Err(REFUSED.into());
        }
        let mapped: Vec<f64> = if old.iter().all(|&k| k == lo || k == hi) {
            // A two-endpoint basis needs only the two exact images, even when
            // the slope itself would overflow binary64.
            old.iter().map(|&k| if k == lo { 0. } else { 1. }).collect()
        } else {
            let span = exact_reparam_sum(hi, -lo).ok_or(REFUSED)?;
            let divisor = ExactReparamDivisor::new(span).ok_or(REFUSED)?;
            old.iter()
                .map(|&k| {
                    let shifted = exact_reparam_sum(k, -lo).ok_or(REFUSED)?;
                    divisor.quotient(shifted).ok_or(REFUSED)
                })
                .collect::<Result<_, _>>()?
        };
        if !span_is_finite(&mapped)
            || old
                .windows(2)
                .zip(mapped.windows(2))
                .any(|(a, b)| b[0] > b[1] || (a[0] < a[1]) != (b[0] < b[1]))
        {
            return Err(REFUSED.into());
        }
        let rebuilt = NurbsCurve::new(n.degree(), n.control_points(), n.weights(), mapped)
            .map_err(|_| REFUSED)?;
        if rebuilt.h != n.h {
            return Err(REFUSED.into());
        }
        // Exact knot coordinates are not enough if the existing derivative
        // evaluator would overflow while building its control polygons.
        let bad_first = (0..rebuilt.h.len() - 1).any(|i| {
            rebuilt
                .first_control(i)
                .iter()
                .any(|value| !value.is_finite())
        });
        let bad_second = rebuilt.degree() >= 2
            && (0..rebuilt.h.len() - 2).any(|i| {
                rebuilt
                    .second_control(i)
                    .iter()
                    .any(|value| !value.is_finite())
            });
        if bad_first || bad_second {
            return Err(REFUSED.into());
        }
        let interval = if start < end { [0., 1.] } else { [1., 0.] };
        Self::nurbs_on_interval(rebuilt, interval).map_err(|_| REFUSED.into())
    }
    pub fn affine(&self, f: impl Fn(Point3) -> Point3) -> R<Self> {
        let basis = match self.basis.as_ref() {
            Basis::Nurbs(n) => Basis::Nurbs(n.affine(&f)?),
            Basis::Helix {
                origin,
                x,
                y,
                rise,
                turns,
                radial_change,
            } => {
                let o = checked(f(*origin))?;
                Basis::Helix {
                    origin: o,
                    x: checked(sub(f(add(*origin, *x)), o))?,
                    y: checked(sub(f(add(*origin, *y)), o))?,
                    rise: checked(sub(f(add(*origin, *rise)), o))?,
                    turns: *turns,
                    radial_change: *radial_change,
                }
            }
        };
        Ok(Self {
            basis: Arc::new(basis),
            interval: self.interval,
        })
    }
    pub fn weight(&self) -> usize {
        match self.basis.as_ref() {
            Basis::Nurbs(n) => n.h.len() * 5 + n.knots.len(),
            _ => 16,
        }
    }
    /// Mandatory sampling breakpoints, including all active knot spans and sufficiently short
    /// helix intervals. The returned numbers are in normalized, increasing traversal order.
    pub fn breaks(&self) -> Vec<f64> {
        let [a, b] = self.interval;
        let mut out = vec![0., 1.];
        match self.basis.as_ref() {
            Basis::Nurbs(c) => {
                for &k in c.knots() {
                    if k > a.min(b) && k < a.max(b) {
                        out.push((k - a) / (b - a));
                    }
                }
            }
            Basis::Helix { turns, .. } => {
                let n = (turns.abs() * (b - a).abs() * 8.).ceil().max(1.) as usize;
                out.extend((1..n).map(|i| i as f64 / n as f64));
            }
        }
        out.sort_by(f64::total_cmp);
        out.dedup();
        out
    }
    /// Bounded display sampling, not a certified chord-error bound. Knots are included so
    /// degree-one corners are never rounded off. Closed output omits the duplicate seam.
    pub fn preview(&self, segments: usize, cancel: &dyn Fn() -> bool) -> R<Vec<Point3>> {
        if !(1..=MAX_PREVIEW).contains(&segments) {
            return Err("表示分割数が範囲外です。".into());
        }
        let mut t = self.breaks();
        t.extend((0..=segments).map(|i| i as f64 / segments as f64));
        t.sort_by(f64::total_cmp);
        t.dedup();
        if t.len() > MAX_CONTROLS + MAX_PREVIEW {
            return Err("表示点が多すぎます。".into());
        }
        if self.closed()? {
            t.pop();
        }
        t.into_iter()
            .map(|u| {
                stopped(cancel)?;
                self.point(u)
            })
            .collect()
    }
    fn clamped_quadratic_basis(&self) -> Option<&NurbsCurve> {
        let n = self.as_nurbs()?;
        let [a, b] = n.domain();
        (n.degree == 2
            && !n.periodic
            && n.h.len() == 3
            && a.is_finite()
            && b.is_finite()
            && a < b
            && n.knots == [a, a, a, b, b, b]
            && self
                .interval
                .iter()
                .all(|t| t.is_finite() && *t >= a && *t <= b)
            && self.interval[0] != self.interval[1])
            .then_some(n)
    }

    // The quadrature clocks are f64 values in the original knot domain.
    // With very few distinct floats, nominally different samples can
    // repeatedly evaluate endpoint derivatives. Reject this bounded case
    // before evaluating any derivatives.
    fn has_resolution_limited_quadratic_clock(&self) -> bool {
        if self.clamped_quadratic_basis().is_none() {
            return false;
        }
        let [start, end] = self.interval;
        // Trimmed and reversed geometry still samples the active native clock,
        // even if the original basis has a much wider representable domain.
        let [a, b] = [start.min(end), start.max(end)];
        let mut tick = a;
        for _ in 0..32 {
            tick = tick.next_up();
            if tick >= b {
                return true;
            }
        }
        false
    }

    fn quadratic_polygon_upper(n: &NurbsCurve) -> Option<f64> {
        // C = P0 + (1-R0)(P1-P0) + R2(P2-P1) for positive Bernstein weights.
        // The two coefficients increase from 0 to 1, so the Euclidean curve
        // length is at most the control polygon length, and thus at most the
        // sum of coordinate separations below. Any active trim has at most
        // the full basis length, so this remains a rejection-only bound.
        // It never substitutes the polygon length as the answer.
        let mut upper = 0.0_f64;
        for pair in n.h.windows(2) {
            let [a, b] = pair else { return None };
            if !(a[3] > 0. && b[3] > 0. && a[3].is_finite() && b[3].is_finite()) {
                return None;
            }
            for k in 0..3 {
                let x = a[k] / a[3];
                let y = b[k] / b[3];
                if !x.is_finite() || !y.is_finite() {
                    return None;
                }
                let ab = (x.next_up() - y.next_down()).next_up();
                let ba = (y.next_up() - x.next_down()).next_up();
                upper = (upper + ab.max(ba)).next_up();
            }
        }
        // Leave room for harmless numerical drift in the legacy estimate.
        let slack = 1e-9 + upper * 1e-9;
        let upper = (upper + slack).next_up();
        upper.is_finite().then_some(upper)
    }

    fn above_quadratic_polygon_bound(&self, estimated: f64) -> bool {
        estimated.is_finite()
            && self
                .clamped_quadratic_basis()
                .and_then(Self::quadratic_polygon_upper)
                .is_some_and(|limit| estimated > limit)
    }

    fn short_quadratic_scalar_clock_risk(&self, n: &NurbsCurve) -> bool {
        let [a, b] = self.interval;
        let span = a.max(b) - a.min(b);
        let step = (a.next_up() - a)
            .max(a - a.next_down())
            .max(b.next_up() - b)
            .max(b - b.next_down());
        // Select additional work; only the directed interval certifies length.
        span.is_finite()
            && span > 0.
            && step.is_finite()
            && Self::quadratic_polygon_upper(n).is_some_and(|upper| upper * (step / span) > 1e-9)
    }

    /// Scalar only; parameter lookup and curve division retain their tables.
    pub fn length_value(&self, cancel: &dyn Fn() -> bool) -> R<f64> {
        if let Some(length) = scalar_quadratic_length::try_length(self) {
            stopped(cancel)?;
            return Ok(length);
        }
        // Analytic circular arcs, helices and straight higher-degree Beziers.
        if let Some(value) = scalar_length_fast::try_length(self) {
            stopped(cancel)?;
            return Ok(value);
        }
        if let Some(length) = scalar_rational_length::try_length(self, cancel, &mut 0)? {
            return Ok(length);
        }
        let previous = self.length_table(cancel).map(|table| table.total());
        stopped(cancel)?;
        // Preserve stronger contradictions and the pre-existing short-clock floor.
        if matches!(&previous, Err(error) if error.as_str() != ARC_NONCONVERGENCE) {
            return previous;
        }
        let Some(n) = self.clamped_quadratic_basis() else {
            return previous;
        };
        if n.h[0][3].min(n.h[2][3]) > 1e-6
            || (previous.is_ok() && !self.short_quadratic_scalar_clock_risk(n))
        {
            return previous;
        }
        let [lo, hi] = n.domain();
        let [a, b] = self.interval;
        let h = [n.h[0], n.h[1], n.h[2]];
        let value = certified_quadratic_length::certified_length(
            h,
            [lo, hi],
            [a.min(b), a.max(b)],
            1e-9,
            8192,
            cancel,
        );
        stopped(&|| {
            matches!(
                &value,
                Err(certified_quadratic_length::LengthError::Cancelled)
            ) || cancel()
        })?;
        value.or(previous)
    }

    pub fn length_table(&self, cancel: &dyn Fn() -> bool) -> R<LengthTable> {
        self.length_table_with_tolerance(
            DEFAULT_ARC_TOLERANCE.absolute,
            DEFAULT_ARC_TOLERANCE.relative,
            cancel,
        )
    }

    /// Construct an arc-length estimate with the default or a stricter absolute
    /// (model units) and relative quadrature tolerance. The absolute budget is
    /// distributed over the normalized parameter interval. This is an adaptive
    /// error estimate, not a certified bound. Exhausted work/depth still refuses.
    pub fn length_table_with_tolerance(
        &self,
        absolute: f64,
        relative: f64,
        cancel: &dyn Fn() -> bool,
    ) -> R<LengthTable> {
        stopped(cancel)?;
        if !(0.0..=DEFAULT_ARC_TOLERANCE.absolute).contains(&absolute)
            || !(0.0..=DEFAULT_ARC_TOLERANCE.relative).contains(&relative)
            || (absolute == 0. && relative == 0.)
        {
            return Err("弧長の許容誤差は既定値以下の有限な非負値にしてください。".into());
        }
        let tolerance = ArcTolerance { absolute, relative };
        if self.has_resolution_limited_quadratic_clock() {
            return Err("ノット区間が狭すぎて弧長の精度を確認できません。".into());
        }
        if let Some(n) = self.as_nurbs().filter(|n| n.degree() == 1) {
            return self.linear_length_table(n, tolerance, cancel);
        }
        // Interior cusps become breakpoints so no quadrature interval straddles
        // a kink. If the split integration still cannot converge (pathological
        // weights), keep the legacy span integration and its diagnostics.
        let breaks = self.breaks();
        let split = stationary_length::with_zero_speed_breaks(self, breaks.clone(), cancel)?;
        let table = if split.len() > breaks.len() {
            match self.adaptive_table(&split, tolerance, cancel) {
                Err(e) if e == ARC_NONCONVERGENCE || e == ARC_BUDGET => {
                    self.adaptive_table(&breaks, tolerance, cancel)?
                }
                other => other?,
            }
        } else {
            self.adaptive_table(&breaks, tolerance, cancel)?
        };
        stopped(cancel)?;
        if self
            .as_nurbs()
            .is_some_and(|n| Self::below_clamped_endpoint_chord(n, self.interval, table.total))
        {
            return Err("弧長の推定値が始点と終点の距離より短く、精度を確認できません。".into());
        }
        if self.as_nurbs().is_some_and(|n| {
            Self::below_weighted_quadratic_two_chords(n, self.interval, table.total)
        }) {
            return Err("弧長の推定値が途中の点を通る距離より短く、精度を確認できません。".into());
        }
        if self.above_quadratic_polygon_bound(table.total) {
            return Err("弧長の推定値が制御点を結ぶ距離より長く、精度を確認できません。".into());
        }
        Ok(table)
    }

    fn adaptive_table(
        &self,
        breaks: &[f64],
        tolerance: ArcTolerance,
        cancel: &dyn Fn() -> bool,
    ) -> R<LengthTable> {
        let mut work = 0;
        let mut table = LengthTable::new(breaks.len().saturating_sub(1), tolerance);
        for w in breaks.windows(2) {
            stopped(cancel)?;
            let whole = self.gauss(w[0], w[1], &mut work)?;
            self.refine([w[0], w[1]], whole, 0, &mut work, &mut table, cancel)?;
        }
        Ok(table)
    }

    /// An internal point is a second chord witness, not an arc estimate.
    /// Return false if the directed arithmetic cannot settle the inequality.
    fn below_weighted_quadratic_two_chords(
        n: &NurbsCurve,
        interval: [f64; 2],
        estimate: f64,
    ) -> bool {
        let [lo, hi] = n.domain();
        if n.periodic
            || n.degree != 2
            || n.h.len() != 3
            || n.knots != [lo, lo, lo, hi, hi, hi]
            || interval[0].min(interval[1]) != lo
            || interval[0].max(interval[1]) != hi
            || n.h[0][3].min(n.h[2][3]) > 1e-6
            || !estimate.is_finite()
            || estimate < 0.
        {
            return false;
        }
        type Bound = [f64; 2];
        fn out(lo: f64, hi: f64) -> Option<Bound> {
            let q = [lo.next_down(), hi.next_up()];
            (lo <= hi && q.into_iter().all(f64::is_finite)).then_some(q)
        }
        fn positive_ratio(n: Bound, w: Bound) -> Option<Bound> {
            if w[0] <= 0. {
                return None;
            }
            let q = [n[0] / w[0], n[0] / w[1], n[1] / w[0], n[1] / w[1]];
            if !q.into_iter().all(f64::is_finite) {
                return None;
            }
            out(
                q.into_iter().fold(f64::INFINITY, f64::min),
                q.into_iter().fold(f64::NEG_INFINITY, f64::max),
            )
        }
        fn midpoint_h(h: &[H], k: usize) -> Option<Bound> {
            let a = out(h[0][k] * 0.25, h[0][k] * 0.25)?;
            let b = out(h[1][k] * 0.5, h[1][k] * 0.5)?;
            let c = out(h[2][k] * 0.25, h[2][k] * 0.25)?;
            let d = out(a[0] + b[0], a[1] + b[1])?;
            out(d[0] + c[0], d[1] + c[1])
        }
        let arithmetic = || -> Option<bool> {
            let h = &n.h;
            if !h
                .iter()
                .all(|p| p.iter().all(|x| x.is_finite()) && p[3] > 0.)
            {
                return None;
            }
            // This is the exact relative midpoint of the raw clamped quadratic.
            // Do not form (lo + hi)/2; rounding may collapse a tiny shifted clock.
            let mid_w = midpoint_h(h, 3)?;
            let mut chord_sq = [0_f64; 2];
            for k in 0..3 {
                let middle = positive_ratio(midpoint_h(h, k)?, mid_w)?;
                for (j, i) in [0, 2].into_iter().enumerate() {
                    let x = h[i][k] / h[i][3];
                    let p = out(x, x)?;
                    let sep = (p[0] - middle[1]).max(middle[0] - p[1]).next_down().max(0.);
                    let sep_sq = sep * sep;
                    if !sep_sq.is_finite() {
                        return None;
                    }
                    let sum = chord_sq[j] + sep_sq.next_down().max(0.);
                    if !sum.is_finite() {
                        return None;
                    }
                    chord_sq[j] = sum.next_down().max(0.);
                }
            }
            let [u, v] = chord_sq;
            const SLACK: f64 = 1e-8;
            let allow = (SLACK + (SLACK * estimate).next_up()).next_up();
            let upper = (estimate + allow).next_up();
            let t_sq = (upper * upper).next_up();
            let sum = u + v;
            if !t_sq.is_finite() || !sum.is_finite() {
                return None;
            }
            let sum = sum.next_down().max(0.);
            if sum > t_sq {
                return Some(true);
            }
            // sqrt(u) + sqrt(v) > upper iff
            // 2*sqrt(u*v) > upper²-u-v on the remaining branch.
            let rhs = (t_sq - sum).next_up().max(0.);
            let rhs_sq = (rhs * rhs).next_up();
            let uv = u * v;
            let four = 4. * uv.next_down().max(0.);
            if !uv.is_finite() || !four.is_finite() || !rhs_sq.is_finite() {
                return None;
            }
            Some(four.next_down().max(0.) > rhs_sq)
        };
        arithmetic().unwrap_or(false)
    }

    /// For a full clamped NURBS the exact endpoint positions of its represented
    /// curve are the first and last stored homogeneous controls divided by w.
    /// A chord is a lower bound for length even without monotonicity.
    fn below_clamped_endpoint_chord(n: &NurbsCurve, [a, b]: [f64; 2], estimate: f64) -> bool {
        let [lo, hi] = n.domain();
        if n.periodic
            || a.min(b) != lo
            || a.max(b) != hi
            || n.knots.first() != Some(&lo)
            || n.knots.last() != Some(&hi)
            || !estimate.is_finite()
            || estimate < 0.
        {
            return false;
        }
        let first = n.h[0];
        let last = n.h[n.h.len() - 1];
        let mut lower_sq = 0_f64;
        for i in 0..3 {
            let x = first[i] / first[3];
            let y = last[i] / last[3];
            if !x.is_finite() || !y.is_finite() {
                return false;
            }
            // Enclose each quotient, then round the interval separation and
            // its square down. A large stationary coordinate costs no other axis.
            let sep = (x.next_down() - y.next_up())
                .max(y.next_down() - x.next_up())
                .next_down()
                .max(0.);
            let sep_sq = (sep * sep).next_down().max(0.);
            lower_sq = (lower_sq + sep_sq).next_down().max(0.);
        }
        // Leave normal quadrature noise within an explicit mm/relative margin.
        // Compare squared lengths to avoid relying on libm hypot precision.
        const SLACK: f64 = 1e-8;
        let allowance = (SLACK + (SLACK * estimate).next_up()).next_up();
        let upper = (estimate + allowance).next_up();
        let upper_sq = (upper * upper).next_up();
        lower_sq.is_finite() && upper_sq.is_finite() && lower_sq > upper_sq
    }

    /// Each degree-one rational span is a straight segment, even when the
    /// parameter speed is extremely uneven. Integrating its speed numerically
    /// can miss almost all its length near a tiny endpoint weight.
    fn linear_length_table(
        &self,
        n: &NurbsCurve,
        tolerance: ArcTolerance,
        cancel: &dyn Fn() -> bool,
    ) -> R<LengthTable> {
        let [a, b] = self.interval;
        let mut knots = vec![a, b];
        knots.extend(
            n.knots()
                .iter()
                .copied()
                .filter(|&k| k > a.min(b) && k < a.max(b)),
        );
        knots.sort_by(f64::total_cmp);
        knots.dedup();
        if a > b {
            knots.reverse();
        }
        let mut table = LengthTable::new(knots.len() - 1, tolerance);
        for w in knots.windows(2) {
            stopped(cancel)?;
            let lo = (w[0] - a) / (b - a);
            let hi = (w[1] - a) / (b - a);
            if hi <= lo {
                return Err("曲線のノット間隔が正規化パラメータの精度を超えています。".into());
            }
            let h0 = n.homogeneous(w[0]);
            let h1 = n.homogeneous(w[1]);
            let p0 = checked(xyz(h0).map(|v| v / h0[3]))?;
            let p1 = checked(xyz(h1).map(|v| v / h1[3]))?;
            let len = norm(sub(p1, p0));
            table.push_leaf(lo, hi, len, Some([h0[3], h1[3]]))?;
        }
        Ok(table)
    }
    fn gauss(&self, a: f64, b: f64, work: &mut usize) -> R<f64> {
        *work += 5;
        if *work > MAX_QUAD_WORK {
            return Err(ARC_BUDGET.into());
        }
        // Five point Gauss-Legendre quadrature; never evaluates exactly at a kink.
        let mid = (a + b) / 2.;
        let half = (b - a) / 2.;
        let mut result = 0.;
        for (x, w) in [
            (0., 0.5688888888888889),
            (-0.5384693101056831, 0.4786286704993665),
            (0.5384693101056831, 0.4786286704993665),
            (-0.906179845938664, 0.2369268850561891),
            (0.906179845938664, 0.2369268850561891),
        ] {
            // Keep arc-length quadrature on its established native clock.
            result += w * norm(self.derivatives_native_clock(mid + half * x)?[1]);
        }
        let result = result * half;
        if result.is_finite() {
            Ok(result)
        } else {
            Err("弧長が有限ではありません。".into())
        }
    }
    fn refine(
        &self,
        interval: [f64; 2],
        whole: f64,
        depth: usize,
        work: &mut usize,
        table: &mut LengthTable,
        cancel: &dyn Fn() -> bool,
    ) -> R<()> {
        stopped(cancel)?;
        let [a, b] = interval;
        let m = (a + b) / 2.;
        if !(a < m && m < b) {
            return Err(ARC_NONCONVERGENCE.into());
        }
        let left = self.gauss(a, m, work)?;
        let right = self.gauss(m, b, work)?;
        let sum = left + right;
        if !sum.is_finite() {
            return Err("弧長が大きすぎます。".into());
        }
        let tolerance = table.tolerance.absolute * (b - a) + table.tolerance.relative * sum;
        if (sum - whole).abs() <= tolerance {
            for (lo, hi, len) in [(a, m, left), (m, b, right)] {
                table.push_leaf(lo, hi, len, None)?;
            }
            Ok(())
        } else if depth == 12 {
            Err(ARC_NONCONVERGENCE.into())
        } else {
            self.refine([a, m], left, depth + 1, work, table, cancel)?;
            self.refine([m, b], right, depth + 1, work, table, cancel)
        }
    }
    fn closest_linear_parameter(
        &self,
        curve: &NurbsCurve,
        point: Point3,
        cancel: &dyn Fn() -> bool,
    ) -> R<f64> {
        stopped(cancel)?;
        let [a, b] = self.interval;
        let mut knots = vec![a, b];
        knots.extend(
            curve
                .knots()
                .iter()
                .copied()
                .filter(|&k| k > a.min(b) && k < a.max(b)),
        );
        knots.sort_by(f64::total_cmp);
        knots.dedup();
        if a > b {
            knots.reverse();
        }

        let mut best = (0., f64::INFINITY);
        let mut start = curve.homogeneous(a);
        for span in knots.windows(2) {
            stopped(cancel)?;
            let end = curve.homogeneous(span[1]);
            let origin = checked(xyz(start).map(|v| v / start[3]))?;
            let target = checked(xyz(end).map(|v| v / end[3]))?;
            let direction = sub(target, origin);
            let length = norm(direction);
            if !length.is_finite() {
                return Err("最近接点の計算範囲を超えました。".into());
            }
            let fraction = if length == 0. {
                0.
            } else {
                (dot(sub(point, origin), direction.map(|x| x / length)) / length).clamp(0., 1.)
            };
            if !fraction.is_finite() {
                return Err("最近接点の計算範囲を超えました。".into());
            }
            let lo = (span[0] - a) / (b - a);
            let hi = (span[1] - a) / (b - a);
            // Project on the straight locus, then invert the rational parameter.
            // A parameter-space sampling step can skip almost the entire locus
            // if either endpoint of a span has a small positive weight.
            let parameter = if fraction == 0. {
                lo
            } else if fraction == 1. {
                hi
            } else {
                let t = fraction * start[3] / ((1. - fraction) * end[3] + fraction * start[3]);
                (hi - lo).mul_add(t, lo).clamp(lo, hi)
            };
            // Near a knot or an endpoint with uneven weights, the adjacent
            // representable parameter can give the closer point on the curve.
            for t in [parameter, parameter.next_down(), parameter.next_up()] {
                if (lo..=hi).contains(&t) {
                    let distance = norm(sub(self.point(t)?, point));
                    if distance < best.1 {
                        best = (t, distance);
                    }
                }
            }
            start = end;
        }
        stopped(cancel)?;
        if best.1.is_finite() {
            Ok(best.0)
        } else {
            Err("最近接点の計算範囲を超えました。".into())
        }
    }

    /// Closest normalized parameter. Degree-one spans are projected directly; higher
    /// degrees sample and refine local minima and are not certified global solutions.
    pub fn closest_parameter(&self, p: Point3, cancel: &dyn Fn() -> bool) -> R<f64> {
        if !finite(p) {
            return Err("点の座標が無効です。".into());
        }
        let controls = self.full_quadratic_unit_controls();
        if controls.is_none() && self.has_resolution_limited_quadratic_clock() {
            stopped(cancel)?;
            return Err("ノット区間が狭すぎて最近点の精度を確認できません。".into());
        }
        if let Some(curve) = self.as_nurbs().filter(|curve| curve.degree() == 1) {
            return self.closest_linear_parameter(curve, p, cancel);
        }
        let mut ts = self.breaks();
        // Keep all legacy samples. A short knot span may contain no interior
        // uniform sample at all, even when its spatial extent is large.
        // Add a degree-dependent local grid only to undersampled NURBS spans.
        if let Some(curve) = self.as_nurbs() {
            let subdivisions = 2 * curve.degree();
            let mut extra = Vec::new();
            for span in ts.windows(2) {
                let [lo, hi] = [span[0], span[1]];
                let width = hi - lo;
                if width < subdivisions as f64 / 128. {
                    // A short quadratic can have two nearby distance minima.
                    // Three interior seeds can bracket only the worse basin.
                    // Add four more only when even one global grid interval
                    // is wider than this span; other degrees retain their grid.
                    let local_subdivisions = if subdivisions == 4 && width < 1. / 128. {
                        8
                    } else {
                        subdivisions
                    };
                    for i in 1..local_subdivisions {
                        let t = lo + width * (i as f64 / local_subdivisions as f64);
                        if lo < t && t < hi {
                            extra.push(t);
                        }
                    }
                }
            }
            ts.extend(extra);
        }
        ts.extend((0..=128).map(|i| i as f64 / 128.));
        let mut clustered = false;
        if let Some(curve) = self.clamped_quadratic_basis() {
            let [lo, hi] = curve.domain();
            let [start, end] = self.interval;
            if start.min(end) == lo && start.max(end) == hi {
                // Small end weights can compress millimetres of geometry
                // into a fraction of the first or last uniform sample.
                let ends = if start < end {
                    [curve.h[0][3], curve.h[2][3]]
                } else {
                    [curve.h[2][3], curve.h[0][3]]
                };
                for (side, weight) in ends.into_iter().enumerate() {
                    if weight < 1. / 128. {
                        clustered = true;
                        ts.extend((8..=52).map(|power| {
                            let offset = 2.0_f64.powi(-power);
                            if side == 0 { offset } else { 1. - offset }
                        }));
                    }
                }
            }
        }
        ts.sort_by(f64::total_cmp);
        ts.dedup();
        let prepared = controls.map(high_order::UnitQuadraticPoint::new);
        let dist = |t| -> R<f64> {
            stopped(cancel)?;
            let q = match &prepared {
                Some(Ok(quadratic)) => quadratic.point(t)?,
                Some(Err(error)) => return Err(error.clone()),
                None => self.point(t)?,
            };
            Ok(norm(sub(q, p)))
        };
        let ds = ts.iter().map(|&t| dist(t)).collect::<R<Vec<_>>>()?;
        let mut best = (ts[0], ds[0]);
        for (i, &d) in ds.iter().enumerate() {
            if d < best.1 {
                best = (ts[i], d);
            }
            let left = i.saturating_sub(1);
            let right = (i + 1).min(ts.len() - 1);
            if d > ds[left] || d > ds[right] || d == ds[left] && d == ds[right] {
                continue;
            }
            // Keep every sampled candidate, including the endpoints. Refine
            // each apparent basin, not just the best coarse sample.
            let (mut a, mut b) = (ts[left], ts[right]);
            let mut probe = |t| -> R<f64> {
                let d = dist(t)?;
                if d < best.1 {
                    best = (t, d);
                }
                Ok(d)
            };
            const GOLDEN: f64 = 0.618_033_988_749_894_9;
            let mut x = b - (b - a) * GOLDEN;
            let mut y = a + (b - a) * GOLDEN;
            if a < x && x < y && y < b {
                let (mut dx, mut dy) = (probe(x)?, probe(y)?);
                // Golden-section search reuses one distance per iteration.
                // 34 steps contract more than the old 36 ternary steps; a
                // small-weight quadratic endpoint layer needs the deeper
                // search until the bracket reaches adjacent floats.
                let iterations = if clustered { 80 } else { 34 };
                for _ in 0..iterations {
                    if dx < dy {
                        b = y;
                        y = x;
                        dy = dx;
                        x = b - (b - a) * GOLDEN;
                        if !(a < x && x < y) {
                            break;
                        }
                        dx = probe(x)?;
                    } else {
                        a = x;
                        x = y;
                        dx = dy;
                        y = a + (b - a) * GOLDEN;
                        if !(x < y && y < b) {
                            break;
                        }
                        dy = probe(y)?;
                    }
                }
            }
            // Retain the best evaluated point even if the remaining bracket
            // collapses to adjacent representable floating-point parameters.
            let (lo, hi) = (ts[left], ts[right]);
            let t = a + (b - a) * 0.5;
            probe(t)?;
            if clustered {
                for t in [t.next_down(), t.next_up()] {
                    if (lo..=hi).contains(&t) {
                        probe(t)?;
                    }
                }
            }
        }
        if best.1.is_finite() {
            Ok(best.0)
        } else {
            Err("最近接点の計算範囲を超えました。".into())
        }
    }
}

#[derive(Clone, Debug)]
struct LengthLeaf {
    lo: f64,
    hi: f64,
    len: f64,
    end: f64,
    // Degree-one spans have a closed-form arc-length inverse. Other spans use quadrature.
    linear_weights: Option<[f64; 2]>,
}
#[derive(Clone, Copy, Debug)]
struct ArcTolerance {
    absolute: f64,
    relative: f64,
}

#[derive(Clone, Debug)]
pub struct LengthTable {
    leaves: Vec<LengthLeaf>,
    total: f64,
    sum: f64,
    correction: f64,
    tolerance: ArcTolerance,
}

/// Per-traversal scratch, never shared between geometries or global caches.
/// A bisection midpoint at a given depth can be reused by the next target
/// whenever it belongs to the same leaf and has the identical parameter bits.
type ArcMidpoints = [Option<(u64, f64)>; ARC_INVERSE_STEPS];

struct ArcInverseScratch {
    leaf: Option<usize>,
    midpoints: ArcMidpoints,
}

impl Default for ArcInverseScratch {
    fn default() -> Self {
        Self {
            leaf: None,
            midpoints: [None; ARC_INVERSE_STEPS],
        }
    }
}

pub(crate) struct LengthCursor<'a> {
    table: &'a LengthTable,
    curve: &'a CurveGeometry,
    scratch: ArcInverseScratch,
}

impl LengthCursor<'_> {
    pub(crate) fn parameter(&mut self, s: f64, cancel: &dyn Fn() -> bool) -> R<f64> {
        self.table
            .parameter_inner(self.curve, s, cancel, Some(&mut self.scratch))
    }
}

impl LengthTable {
    fn new(capacity: usize, tolerance: ArcTolerance) -> Self {
        Self {
            leaves: Vec::with_capacity(capacity),
            total: 0.,
            sum: 0.,
            correction: 0.,
            tolerance,
        }
    }

    fn push_leaf(&mut self, lo: f64, hi: f64, len: f64, linear_weights: Option<[f64; 2]>) -> R<()> {
        // Neumaier compensation: small positive spans are not repeatedly lost
        // when the cumulative length has already become much larger than them.
        let sum = self.sum + len;
        let residual = if self.sum >= len {
            (self.sum - sum) + len
        } else {
            (len - sum) + self.sum
        };
        let correction = self.correction + residual;
        let total = sum + correction;
        if !total.is_finite() || total < self.total {
            return Err("弧長が大きすぎます。".into());
        }
        self.sum = sum;
        self.correction = correction;
        self.total = total;
        self.leaves.push(LengthLeaf {
            lo,
            hi,
            len,
            end: total,
            linear_weights,
        });
        Ok(())
    }

    pub fn total(&self) -> f64 {
        self.total
    }

    /// Invert arc length using quadrature on the corresponding adaptive interval.
    /// Call with the same geometry used to create this table.
    pub fn parameter(&self, curve: &CurveGeometry, s: f64, cancel: &dyn Fn() -> bool) -> R<f64> {
        self.parameter_inner(curve, s, cancel, None)
    }

    /// Reuse bounded inverse scratch for a sequence of lengths on this curve.
    /// Repeated or unordered queries are also supported.
    pub(crate) fn cursor<'a>(&'a self, curve: &'a CurveGeometry) -> LengthCursor<'a> {
        LengthCursor {
            table: self,
            curve,
            scratch: ArcInverseScratch::default(),
        }
    }

    fn parameter_inner(
        &self,
        curve: &CurveGeometry,
        s: f64,
        cancel: &dyn Fn() -> bool,
        scratch: Option<&mut ArcInverseScratch>,
    ) -> R<f64> {
        check_t(s, 0., self.total)?;
        stopped(cancel)?;
        if s == 0. {
            return Ok(0.);
        }
        if s == self.total {
            return Ok(1.);
        }
        let i = self.leaves.partition_point(|l| l.end < s);
        let leaf = self.leaves.get(i).ok_or("弧長の区間がありません。")?;
        // Use the actual stored prefix instead of subtracting two rounded
        // numbers (end - len). Exact internal boundaries need no quadrature.
        let start = if i == 0 { 0. } else { self.leaves[i - 1].end };
        if s == leaf.end {
            return Ok(leaf.hi);
        }
        let target = (s - start).clamp(0., leaf.len);
        if let Some([w0, w1]) = leaf.linear_weights {
            if leaf.len == 0. {
                return Ok(leaf.lo);
            }
            // The rational linear inverse is a ratio of weighted distances.
            // Computing 1 - (target / len) loses the small remaining distance
            // near the endpoint, and the weight ratio can amplify that error.
            let distance = target.clamp(0., leaf.len);
            let remaining = leaf.len - distance;
            // Scale tiny distances before multiplying by weights; the common
            // power of two preserves their ratio without overflowing.
            let scale = if leaf.len < 1. { 2_f64.powi(512) } else { 1. };
            let weight_scale = w0.max(w1);
            let a = (distance * scale) * (w0 / weight_scale);
            let b = (remaining * scale) * (w1 / weight_scale);
            // Divide by the larger term rather than adding large distances.
            // Form the smaller endpoint complement before subtracting from 1.
            let t = if a <= b {
                let ratio = a / b;
                ratio / (1. + ratio)
            } else {
                let ratio = b / a;
                1. - ratio / (1. + ratio)
            };
            return Ok((leaf.hi - leaf.lo)
                .mul_add(t, leaf.lo)
                .clamp(leaf.lo, leaf.hi));
        }
        // The existing bracket-checked predictor also applies to higher-degree
        // NURBS and analytic helices. Uncertain predictions still bisect.
        if let Some(t) = try_arc_inverse(leaf, curve, target, cancel)? {
            return Ok(t);
        }
        let midpoints = scratch.map(|scratch| {
            if scratch.leaf != Some(i) {
                scratch.leaf = Some(i);
                scratch.midpoints = [None; ARC_INVERSE_STEPS];
            }
            &mut scratch.midpoints
        });
        let mut work = 0;
        bisect_arc_inverse(leaf, curve, target, cancel, &mut work, midpoints)
    }
}

/// Use exactly the original bisection comparisons. Sharing an identical
/// Gauss evaluation changes neither the bracket nor the returned parameter.
fn bisect_arc_inverse(
    leaf: &LengthLeaf,
    curve: &CurveGeometry,
    target: f64,
    cancel: &dyn Fn() -> bool,
    work: &mut usize,
    midpoints: Option<&mut ArcMidpoints>,
) -> R<f64> {
    let mut lo = leaf.lo;
    let mut hi = leaf.hi;
    let mut samples = midpoints.map(|values| values.iter_mut());
    for _ in 0..ARC_INVERSE_STEPS {
        stopped(cancel)?;
        let mid = (lo + hi) / 2.;
        let length = if let Some(sample) = samples.as_mut().and_then(Iterator::next) {
            match *sample {
                Some((bits, length)) if bits == mid.to_bits() => length,
                _ => {
                    let length = curve.gauss(leaf.lo, mid, work)?;
                    *sample = Some((mid.to_bits(), length));
                    length
                }
            }
        } else {
            curve.gauss(leaf.lo, mid, work)?
        };
        if length < target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Ok((lo + hi) / 2.)
}

/// Predict with local speed, but accept only after quadrature brackets the same inverse to
/// the parameter width of the legacy 42-step bisection. Any uncertain case uses that bisection.
fn try_arc_inverse(
    leaf: &LengthLeaf,
    curve: &CurveGeometry,
    target: f64,
    cancel: &dyn Fn() -> bool,
) -> R<Option<f64>> {
    if !(0. < target && target < leaf.len) {
        return Ok(None);
    }
    let span = leaf.hi - leaf.lo;
    let width = span / (1_u64 << ARC_INVERSE_STEPS) as f64;
    let radius = width * 0.25;
    let (mut lo, mut hi) = (leaf.lo, leaf.hi);
    let (mut f_lo, mut f_hi) = (0., leaf.len);
    let mut t = (target / leaf.len).mul_add(span, lo);
    let mut work = 0;
    for _ in 0..8 {
        stopped(cancel)?;
        if !(lo < t && t < hi) {
            return Ok(None);
        }
        let Ok(f) = curve.gauss(leaf.lo, t, &mut work) else {
            return Ok(None);
        };
        if !(f_lo <= f && f <= f_hi) {
            return Ok(None);
        }
        let Ok(d) = curve.derivatives(t) else {
            return Ok(None);
        };
        let speed = norm(d[1]);
        let correction = (f - target) / speed;
        if !correction.is_finite() || !speed.is_finite() || speed <= 0. {
            return Ok(None);
        }
        if f < target {
            (lo, f_lo) = (t, f);
        } else {
            (hi, f_hi) = (t, f);
        }
        let next = t - correction;
        if correction.abs() <= radius && next.is_finite() {
            let a = (next - radius).max(lo);
            let b = (next + radius).min(hi);
            if !(a < b && b - a <= width) {
                return Ok(None);
            }
            stopped(cancel)?;
            let Ok(fa) = curve.gauss(leaf.lo, a, &mut work) else {
                return Ok(None);
            };
            stopped(cancel)?;
            let Ok(fb) = curve.gauss(leaf.lo, b, &mut work) else {
                return Ok(None);
            };
            if f_lo <= fa && fa < target && target <= fb && fb <= f_hi {
                return Ok(Some((a + b) / 2.));
            }
            return Ok(None);
        }
        t = if lo < next && next < hi {
            next
        } else {
            (lo + hi) / 2.
        };
    }
    Ok(None)
}

#[cfg(test)]
mod closest_parameter_tests {
    use super::*;

    #[test]
    fn closest_parameter_resolves_the_endpoint_layer_of_a_weighted_quadratic() {
        for (weight, reverse_tolerance) in [(1.0, 1.0e-7), (1.0e-9, 1.0e-5), (1.0e-12, 1.0e-3)] {
            let t = weight / 4.0_f64;
            let a = weight * (1.0 - t).powi(2);
            let b = 2.0 * (1.0 - t) * t;
            let c = t * t;
            let target = [
                (12.0 * b + 24.0 * c) / (a + b + c),
                5.0 * b / (a + b + c),
                0.0,
            ];
            let basis = NurbsCurve::new(
                2,
                vec![[0.0, 0.0, 0.0], [12.0, 5.0, 0.0], [24.0, 0.0, 0.0]],
                vec![weight, 1.0, 1.0],
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap();
            let forward = CurveGeometry::nurbs(basis);
            let reversed = forward.reversed();
            for (curve, tolerance) in [(forward, 1.0e-7), (reversed, reverse_tolerance)] {
                let t = curve.closest_parameter(target, &|| false).unwrap();
                let error = norm(sub(curve.point(t).unwrap(), target));
                assert!(error < tolerance, "weight={weight}, t={t}, error={error}");
            }
        }
    }
}

#[cfg(test)]
mod line_clock_point_tests {
    use super::*;

    #[test]
    fn full_rational_line_point_does_not_round_to_a_native_clock_endpoint() {
        for (start, end) in [
            (0., 1.),
            (0., 1e-160),
            (2_f64.powi(40), 2_f64.powi(40).next_up()),
            (2_f64.powi(52), 2_f64.powi(52).next_up()),
        ] {
            let knots = vec![start, start, end, end];
            for (weights, expected) in [([1., 1.], [3., 9.]), ([1., 3.], [6., 10.8])] {
                let curve = NurbsCurve::new(
                    1,
                    vec![[0., 0., 0.], [12., 0., 0.]],
                    weights.to_vec(),
                    knots.clone(),
                )
                .unwrap();
                for (interval, x) in [([start, end], expected[0]), ([end, start], expected[1])] {
                    let view = CurveGeometry::nurbs_on_interval(curve.clone(), interval).unwrap();
                    assert_eq!(view.domain(), interval);
                    let point = view.point(0.25).unwrap();
                    assert!((point[0] - x).abs() <= 1e-12);
                    let jet = view.derivatives(0.25).unwrap();
                    assert_eq!(jet[0], point);
                    let (d, dd) = match (weights[1] == 1., interval[0] == start) {
                        (true, true) => (12., 0.),
                        (true, false) => (-12., 0.),
                        (false, true) => (16., -128. / 3.),
                        (false, false) => (-5.76, -9.216),
                    };
                    assert!((jet[1][0] - d).abs() <= 1e-12);
                    assert!((jet[2][0] - dd).abs() <= 1e-12);
                    for p in jet {
                        assert_eq!([p[1], p[2]], [0., 0.]);
                    }
                    for t in [0., 1.] {
                        assert_eq!(view.derivatives(t).unwrap()[0], view.point(t).unwrap());
                    }
                    assert!(view.derivatives(f64::NAN).is_err());
                    assert!(view.point(-0.25).is_err());
                    assert!(view.point(f64::NAN).is_err());
                }
            }
        }
    }

    #[test]
    fn cropped_line_point_keeps_its_parameter_subinterval() {
        let curve = NurbsCurve::new(
            1,
            vec![[0., 0., 0.], [12., 0., 0.]],
            vec![1., 1.],
            vec![100., 100., 104., 104.],
        )
        .unwrap();
        let view = CurveGeometry::nurbs_on_interval(curve, [101., 103.]).unwrap();
        assert_eq!(
            view.derivatives(0.25).unwrap(),
            [[4.5, 0., 0.], [6., 0., 0.], [0.; 3]]
        );
        assert_eq!(view.point(0.25).unwrap(), [4.5, 0., 0.]);
    }
}

#[cfg(test)]
mod arc_inverse_tests {
    use super::*;

    #[test]
    fn bracketed_inverse_finds_equal_quarter_circle_arcs() {
        let radius = 24.;
        for k in [1., 32.] {
            let curve = CurveGeometry::nurbs(
                NurbsCurve::new(
                    2,
                    vec![[radius, 0., 0.], [radius, radius, 0.], [0., radius, 0.]],
                    vec![1. / (k * k), 0.5_f64.sqrt() / k, 1.],
                    vec![0., 0., 0., 1., 1., 1.],
                )
                .unwrap(),
            );
            let table = curve.length_table(&|| false).unwrap();
            let mut fast = 0;
            for i in 1..512 {
                let f = i as f64 / 512.;
                let length = f * table.total();
                let index = table.leaves.partition_point(|leaf| leaf.end < length);
                let leaf = &table.leaves[index];
                let target = length - (leaf.end - leaf.len);
                let expected_angle = f * std::f64::consts::FRAC_PI_2;
                let expected = [
                    radius * expected_angle.cos(),
                    radius * expected_angle.sin(),
                    0.,
                ];
                if let Some(t) = try_arc_inverse(leaf, &curve, target, &|| false).unwrap() {
                    assert!(norm(sub(curve.point(t).unwrap(), expected)) < 1e-7);
                    fast += 1;
                }
                let t = table.parameter(&curve, length, &|| false).unwrap();
                assert!(norm(sub(curve.point(t).unwrap(), expected)) < 1e-7);
            }
            assert!(
                fast >= 256,
                "fast path only accepted {fast} targets for weight clock {k}"
            );
            assert!(
                table
                    .parameter(&curve, table.total() * 0.31, &|| true)
                    .is_err()
            );
        }
    }
}

#[cfg(test)]
mod curvature_tests {
    use super::*;

    #[test]
    fn tangent_does_not_require_a_finite_second_derivative() {
        for width in [1.0, 1.0e-154, 1.0e-160] {
            let basis = NurbsCurve::new(
                2,
                vec![[0., 0., 0.], [4., 3., 0.], [12., 0., 0.]],
                vec![1.; 3],
                vec![0., 0., 0., width, width, width],
            )
            .unwrap();
            let curve = CurveGeometry::nurbs(basis);
            let forward = curve.tangent(0.5).unwrap();
            let backward = curve.reversed().tangent(0.5).unwrap();
            assert!(norm(sub(forward, [1., 0., 0.])) < 1e-12);
            assert!(norm(sub(backward, [-1., 0., 0.])) < 1e-12);
        }
        let stationary =
            CurveGeometry::nurbs(NurbsCurve::bezier(vec![[0.; 3], [0.; 3], [1., 0., 0.]]).unwrap());
        assert!(stationary.tangent(0.).is_err());
    }

    #[test]
    fn rational_quadratic_curvature_is_translation_invariant() {
        let s = 2_f64.powi(-10);
        let r = 9. / 8.;
        // In local coordinates, C(t) = s * (t, r*t*t, 0) / (1-t+t*t).
        // At t=1/2 this has curvature 2*r/(s*(1+r*r)^(3/2)).
        let expected = 2. * r / (s * (1_f64 + r * r).powf(1.5));
        for a in [0., 2_f64.powi(20), -2_f64.powi(27), 2_f64.powi(29)] {
            let c = NurbsCurve::new(
                2,
                vec![[a, -a, a], [a + s, -a, a], [a + s, -a + r * s, a]],
                vec![1., 0.5, 1.],
                vec![0., 0., 0., 1., 1., 1.],
            )
            .unwrap();
            let g = CurveGeometry::nurbs(c);
            for crv in [g.clone(), g.reversed(), g.subcurve(0.25, 0.75).unwrap()] {
                let actual = crv.curvature(0.5).unwrap();
                assert!(
                    (actual - expected).abs() < 1e-10,
                    "origin {a}: {actual} != {expected}"
                );
            }
        }
    }

    #[test]
    fn curvature_retains_the_native_right_hand_value_at_a_knot() {
        let c = NurbsCurve::new(
            2,
            vec![
                [0., 0., 0.],
                [1., 0., 0.],
                [2., 0., 0.],
                [3., 0., 0.],
                [3., 1., 0.],
            ],
            vec![1.; 5],
            vec![0., 0., 0., 0.5, 0.5, 1., 1., 1.],
        )
        .unwrap();
        let g = CurveGeometry::nurbs(c);
        assert_eq!(g.curvature(0.25).unwrap(), 0.);
        // At the repeated 0.5, right has tangent (4,0,0), acceleration (-8,8,0).
        assert!((g.curvature(0.5).unwrap() - 0.5).abs() < 1e-14);
        assert!((g.reversed().curvature(0.5).unwrap() - 0.5).abs() < 1e-14);
        assert!((g.subcurve(0., 0.5).unwrap().curvature(1.).unwrap() - 0.5).abs() < 1e-14);
        assert!(g.curvature(-0.01).is_err() && g.curvature(f64::NAN).is_err());

        let stationary =
            CurveGeometry::nurbs(NurbsCurve::bezier(vec![[0.; 3], [0.; 3], [1., 0., 0.]]).unwrap());
        assert!(stationary.curvature(0.).is_err());
    }
}

#[cfg(test)]
mod checked_arc_estimate_tests {
    use super::*;

    #[test]
    fn closed_turn_witness_catches_wrong_estimate_without_choosing_a_length() {
        let n = NurbsCurve::new(
            2,
            vec![[0., 0., 0.], [12., 0., 0.], [0., 0., 0.]],
            vec![2_f64.powi(-38), 1., 1.],
            vec![0., 0., 0., 1., 1., 1.],
        )
        .unwrap();
        let exact = 24. / (1. + 2_f64.powi(-19));
        for range in [[0., 1.], [1., 0.]] {
            assert!(!CurveGeometry::below_clamped_endpoint_chord(&n, range, 12.));
            assert!(CurveGeometry::below_weighted_quadratic_two_chords(
                &n, range, 12.
            ));
            assert!(!CurveGeometry::below_weighted_quadratic_two_chords(
                &n, range, exact
            ));
        }
        assert!(!CurveGeometry::below_weighted_quadratic_two_chords(
            &n,
            [0.25, 1.],
            12.
        ));
    }

    #[test]
    fn almost_closed_turn_never_returns_the_shorter_leg_as_length() {
        for shift in [0., 65_536.] {
            let n = NurbsCurve::new(
                2,
                vec![[shift, 0., 0.], [shift, 7.2, 9.6], [shift, 0.006, 0.008]],
                vec![2_f64.powi(-38), 1., 1.],
                vec![0., 0., 0., 1., 1., 1.],
            )
            .unwrap();
            let g = CurveGeometry::nurbs(n.clone());
            let diagnostic = "途中の点を通る距離";
            for c in [g.clone(), g.reversed()] {
                let failure = match c.length_table(&|| false) {
                    Err(e) => e,
                    Ok(t) => panic!("one-leg total was accepted: {}", t.total),
                };
                assert!(failure.contains(diagnostic), "{failure}");
            }
        }
    }

    #[test]
    fn severe_endpoint_weight_but_monotonic_or_overlapping_bounds_remain_supported() {
        let n = NurbsCurve::new(
            2,
            vec![[0., 0., 0.], [6., 0., 0.], [12., 0., 0.]],
            vec![2_f64.powi(-38), 1., 1.],
            vec![0., 0., 0., 1., 1., 1.],
        )
        .unwrap();
        for interval in [[0., 1.], [1., 0.]] {
            let witness = CurveGeometry::below_weighted_quadratic_two_chords;
            assert!(!witness(&n, interval, 12.));
            assert!(!witness(&n, interval, 12. - 1e-9));
        }
    }
    #[test]
    fn exact_collinear_arc_is_never_rejected_by_midpoint_witness() {
        // Monotone cases have total |c-a|. If b is outside both endpoints,
        // v=t/(1-t) yields one positive root of
        // (c-b)*v^2 + w*(c-a)*v + w*(b-a)=0.
        for w in [
            2_f64.powi(-20),
            2_f64.powi(-24),
            2_f64.powi(-31),
            2_f64.powi(-36),
            2_f64.powi(-38),
            2_f64.powi(-39),
            1e-12,
        ] {
            for a in [-100_f64, -2., 0., 1., 32.] {
                for b in [-125_f64, -9., -1., 0.5, 12., 120.] {
                    for c in [-47_f64, -1.5, 0.01, 2., 91.] {
                        let total = if b < a.min(c) || b > a.max(c) {
                            let aa = c - b;
                            let bb = w * (c - a);
                            let cc = w * (b - a);
                            let r = (bb * bb - 4. * aa * cc).sqrt();
                            let v = if aa.is_sign_positive() {
                                (-bb + r) / (2. * aa)
                            } else {
                                (-bb - r) / (2. * aa)
                            };
                            let x = (a * w + 2. * b * v + c * v * v) / (w + 2. * v + v * v);
                            (x - a).abs() + (c - x).abs()
                        } else {
                            (c - a).abs()
                        };
                        assert!(total.is_finite());
                        let n = NurbsCurve::new(
                            2,
                            vec![[a, 0., 0.], [b, 0., 0.], [c, 0., 0.]],
                            vec![w, 1., 1.],
                            vec![0., 0., 0., 1., 1., 1.],
                        )
                        .unwrap();
                        assert!(!CurveGeometry::below_weighted_quadratic_two_chords(
                            &n,
                            [0., 1.],
                            total
                        ));
                        assert!(!CurveGeometry::below_weighted_quadratic_two_chords(
                            &n,
                            [1., 0.],
                            total
                        ));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn accepted_short_clock_uses_scalar_certificate_but_honors_optional_cancellation() {
    let a = 2f64.powi(-19);
    let span = 2f64.powi(-8);
    let [lo, hi] = [1. - span, 1.];
    let n = NurbsCurve::new(
        2,
        vec![[25., 0., 0.], [25., 18.75, 0.], [7., 24., 0.]],
        vec![5., 4. * a, 5. * a * a],
        vec![lo, lo, lo, hi, hi, hi],
    )
    .unwrap();
    let g =
        CurveGeometry::nurbs_on_interval(n.clone(), [1. - a * span, 1. - a * span / 16.]).unwrap();
    let expected = 14.302_587_777_974_363;
    let calls = std::cell::Cell::new(0usize);
    let table = g
        .length_table(&|| {
            calls.set(calls.get() + 1);
            false
        })
        .unwrap()
        .total();
    assert!(table.is_finite() && g.short_quadratic_scalar_clock_risk(g.as_nurbs().unwrap()));
    let scalar = g.length_value(&|| false).unwrap();
    assert!((scalar - expected).abs() < 5.1e-10, "{scalar:.16}");
    assert_eq!(
        scalar.to_bits(),
        g.reversed().length_value(&|| false).unwrap().to_bits()
    );
    let abort = calls.get() + 2;
    calls.set(0);
    assert_eq!(
        g.length_value(&|| {
            calls.set(calls.get() + 1);
            calls.get() == abort
        })
        .unwrap_err(),
        "計算を停止しました。"
    );
    let ordinary = CurveGeometry::nurbs(n).subcurve(0.25, 0.75).unwrap();
    assert!(!ordinary.short_quadratic_scalar_clock_risk(ordinary.as_nurbs().unwrap()));
    assert_eq!(
        ordinary.length_value(&|| false).unwrap().to_bits(),
        ordinary.length_table(&|| false).unwrap().total().to_bits()
    );
}

#[cfg(test)]
mod narrow_quadratic_closest_tests {
    use super::*;

    fn make_curve(lo: f64, hi: f64, offset: Point3, middle_weight: f64) -> NurbsCurve {
        let controls = [[0., 0., 0.], [4., 3., 0.], [12., 0., 0.]];
        NurbsCurve::new(
            2,
            controls
                .into_iter()
                .map(|point| add(point, offset))
                .collect(),
            vec![1., middle_weight, 1.],
            vec![lo, lo, lo, hi, hi, hi],
        )
        .unwrap()
    }

    #[test]
    fn narrow_full_quadratic_evaluates_points_jets_and_nearest_consistently() {
        let q = [3., 27. / 14., 0.];
        let first = [48. / 7., 144. / 49., 0.];
        let second = [-768. / 49., -6336. / 343., 0.];
        for (lo, hi) in [
            (0., 1.),
            (2_f64.powi(52), 2_f64.powi(52).next_up()),
            (-2_f64.powi(52), (-2_f64.powi(52)).next_up()),
        ] {
            let curve = CurveGeometry::nurbs(make_curve(lo, hi, [0.; 3], 3.));
            let reversed = curve.reversed();
            for (g, dom, t, sign) in [(curve, [lo, hi], 0.25, 1.), (reversed, [hi, lo], 0.75, -1.)]
            {
                assert_eq!(g.domain(), dom);
                let actual = g.point(t).unwrap();
                assert!(norm(sub(actual, q)) <= 2e-14);
                let o = g.derivative_jet(t, 2, KnotSide::Left).unwrap();
                let [p, d, dd] = g.derivatives(t).unwrap();
                assert!(norm(sub(p, actual)) <= 2e-14);
                assert!(norm(sub(o[0], actual)) <= 2e-14);
                assert!(norm(sub(o[1], d)) <= 2e-13);
                assert!(norm(sub(o[2], dd)) <= 2e-13);
                assert!(norm(sub(d, scale(first, sign))) <= 2e-13);
                assert!(norm(sub(dd, second)) <= 2e-13);
                let direction = scale(unit(first).unwrap(), sign);
                assert!(norm(sub(g.tangent(t).unwrap(), direction)) <= 2e-14);
                let curvature = norm(cross(first, second)) / norm(first).powi(3);
                assert!((g.curvature(t).unwrap() - curvature).abs() <= 2e-14);
                assert_eq!(g.torsion(t).unwrap(), 0.);
                let nearest = g.closest_parameter(q, &|| false).unwrap();
                assert!((nearest - t).abs() <= 1e-9);
                assert!(norm(sub(g.point(nearest).unwrap(), actual)) <= 1e-8);
            }
        }
    }

    #[test]
    fn narrow_quadratic_chart_keeps_local_jets_after_spatial_translation() {
        let lo = 2_f64.powi(52);
        let hi = lo.next_up();
        let offset = [2_f64.powi(40), -2_f64.powi(41), 2_f64.powi(42)];
        let q = add(offset, [30. / 11., 18. / 11., 0.]);
        let first = [992. / 121., 384. / 121., 0.];
        let second = [-13056. / 1331., -23040. / 1331., 0.];
        let curve = CurveGeometry::nurbs(make_curve(lo, hi, offset, 2.));
        for (g, t, sign) in [(curve.clone(), 0.25, 1.), (curve.reversed(), 0.75, -1.)] {
            let [p, d, dd] = g.derivatives(t).unwrap();
            assert_eq!(p, g.point(t).unwrap());
            for (a, b) in p.into_iter().zip(q) {
                assert!((a - b).abs() <= (b.next_up() - b).max(b - b.next_down()));
            }
            assert!(norm(sub(d, scale(first, sign))) <= 2e-13);
            assert!(norm(sub(dd, second)) <= 2e-13);
        }
    }

    #[test]
    fn prepared_quadratic_points_are_bit_identical_to_the_generic_unit_jet() {
        let large_clock = 2_f64.powi(52);
        for [lo, hi] in [[-2., 7.], [large_clock, large_clock + 65.]] {
            for offset in [[0.; 3], [2_f64.powi(48), -2_f64.powi(50), 2_f64.powi(49)]] {
                for weight in [1e-12, 1., 3., 1e12] {
                    let curve = CurveGeometry::nurbs(make_curve(lo, hi, offset, weight));
                    for g in [curve.clone(), curve.reversed()] {
                        let controls = g.full_quadratic_unit_controls().unwrap();
                        let prepared = high_order::UnitQuadraticPoint::new(controls).unwrap();
                        let samples = (0..=1024).map(|i| f64::from(i) / 1024.);
                        for t in samples.chain([0_f64.next_up(), 1_f64.next_down()]) {
                            assert_eq!(
                                prepared.point(t).unwrap().map(f64::to_bits),
                                g.point(t).unwrap().map(f64::to_bits)
                            );
                        }
                        for t in [f64::NAN, -0.1, 1.1] {
                            assert_eq!(prepared.point(t).unwrap_err(), g.point(t).unwrap_err());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn full_chart_crosses_the_old_tick_limit_but_still_refuses_underresolved_crops() {
        let lo = 2_f64.powi(52);
        let hi = lo.next_up();
        let q = [3., 27. / 14., 0.];
        for [a, b] in [
            [0., 1.],
            [lo, lo + 32.],
            [lo, lo + 33.],
            [lo, lo + 65.],
            [lo, lo + 1024.],
        ] {
            let curve = CurveGeometry::nurbs(make_curve(a, b, [0.; 3], 3.));
            for (view, t) in [(curve.clone(), 0.25), (curve.reversed(), 0.75)] {
                assert!(norm(sub(view.point(t).unwrap(), q)) < 1e-10);
                assert!((view.closest_parameter(q, &|| false).unwrap() - t).abs() < 1e-8);
            }
        }
        let trimmed = CurveGeometry::nurbs_on_interval(
            make_curve(lo, lo + 128., [0.; 3], 3.),
            [hi, hi.next_up()],
        )
        .unwrap();
        for curve in [trimmed.clone(), trimmed.reversed()] {
            assert_eq!(
                curve.closest_parameter(q, &|| false).unwrap_err(),
                "ノット区間が狭すぎて最近点の精度を確認できません。"
            );
        }
    }
}

#[cfg(test)]
mod exact_reparam_divisor_tests {
    use super::ExactReparamDivisor;

    #[test]
    fn quotient_requires_exact_dyadic_identity() {
        let three = ExactReparamDivisor::new(3.).unwrap();
        assert_eq!(three.quotient(-1.5), Some(-0.5));
        assert_eq!(three.quotient(0.75), Some(0.25));
        assert_eq!(three.quotient(1.), None);
        assert_eq!(three.quotient(f64::INFINITY), None);
        assert!(ExactReparamDivisor::new(0.).is_none());
        assert!(ExactReparamDivisor::new(-3.).is_none());
        let tiny = f64::from_bits(1);
        let two = ExactReparamDivisor::new(2.).unwrap();
        assert_eq!(two.quotient(tiny), None);
        assert_eq!(two.quotient(2. * tiny), Some(tiny));
        let half = ExactReparamDivisor::new(0.5).unwrap();
        assert_eq!(half.quotient(f64::MAX), None);
        assert_eq!(half.quotient(-0.).unwrap().to_bits(), (-0_f64).to_bits());
    }
}

#[cfg(test)]
mod arc_length_batch_tests {
    use super::*;

    // Degree-elevated parabola C(v) = (v, a*(v-1/2)^2, 0), with a
    // positive rational clock v = k*t/(1-t+k*t). Both locus and primitive
    // are independent of the production NURBS derivative implementation.
    fn parabola(a: f64, k: f64) -> CurveGeometry {
        CurveGeometry::nurbs(
            NurbsCurve::new(
                3,
                vec![
                    [0., a / 4., 0.],
                    [1. / 3., -a / 12., 0.],
                    [2. / 3., -a / 12., 0.],
                    [1., a / 4., 0.],
                ],
                vec![1., k, k * k, k * k * k],
                vec![0., 0., 0., 0., 1., 1., 1., 1.],
            )
            .unwrap(),
        )
    }

    fn primitive(a: f64, k: f64, t: f64) -> f64 {
        let v = k * t / (1. - t + k * t);
        let x = v - 0.5;
        let u = 2. * a * x;
        0.5 * x * u.hypot(1.) + u.asinh() / (4. * a)
    }

    #[test]
    fn cubic_arc_length_and_division_match_analytic_primitive() {
        for (a, k) in [(1., 1.), (32., 4.), (32., 0.25)] {
            let basis = parabola(a, k);
            for [start, end] in [[0., 1.], [1., 0.], [0.83, 0.17]] {
                let curve = basis.subcurve(start, end).unwrap();
                let table = curve.length_table(&|| false).unwrap();
                let expected = (primitive(a, k, end) - primitive(a, k, start)).abs();
                let tolerance = 2e-8 * expected.max(1.);
                assert!((table.total() - expected).abs() <= tolerance);
                let mut cursor = table.cursor(&curve);
                let mut previous = 0.;
                for i in 0..=512 {
                    let s = if i == 512 {
                        table.total()
                    } else {
                        table.total() * (i as f64 / 512.)
                    };
                    let t = cursor.parameter(s, &|| false).unwrap();
                    let scalar = table.parameter(&curve, s, &|| false).unwrap();
                    assert_eq!(t.to_bits(), scalar.to_bits());
                    assert!(t >= previous && t <= 1.);
                    previous = t;
                    let native = start + (end - start) * t;
                    let actual = (primitive(a, k, native) - primitive(a, k, start)).abs();
                    assert!(
                        (actual - expected * (i as f64 / 512.)).abs() <= tolerance,
                        "a={a}, k={k}, interval={start}..{end}, sample={i}: {actual}"
                    );
                }
                assert!(cursor.parameter(table.total() * 0.3, &|| true).is_err());
                assert!(cursor.parameter(f64::NAN, &|| false).is_err());
                assert!(cursor.parameter(-1., &|| false).is_err());
            }
        }
    }

    #[test]
    fn straight_rational_curve_and_circular_arc_keep_exact_locus() {
        let line = CurveGeometry::nurbs(
            NurbsCurve::new(
                1,
                vec![[0., 0., 0.], [3., 4., 0.]],
                vec![1., 4.],
                vec![0., 0., 1., 1.],
            )
            .unwrap(),
        );
        let table = line.length_table(&|| false).unwrap();
        assert_eq!(table.total(), 5.);
        let mut cursor = table.cursor(&line);
        for i in 0..=512 {
            let f = i as f64 / 512.;
            let t = cursor.parameter(5. * f, &|| false).unwrap();
            assert!(norm(sub(line.point(t).unwrap(), [3. * f, 4. * f, 0.])) < 1e-12);
        }

        let radius = 24.;
        let arc =
            CurveGeometry::arc([0.; 3], [radius, 0., 0.], [0., radius, 0.], 0., PI / 2.).unwrap();
        let table = arc.length_table(&|| false).unwrap();
        assert!((table.total() - radius * PI / 2.).abs() < 1e-8);
        let mut cursor = table.cursor(&arc);
        for i in (0..=512).rev() {
            let f = i as f64 / 512.;
            let t = cursor.parameter(table.total() * f, &|| false).unwrap();
            let angle = f * PI / 2.;
            let expected = [radius * angle.cos(), radius * angle.sin(), 0.];
            assert!(norm(sub(arc.point(t).unwrap(), expected)) < 1e-7);
        }
    }

    #[test]
    fn multi_span_rational_curve_respects_knot_boundaries() {
        // Two rational cubic Bezier spans with distinct clocks and a repeated
        // interior knot. The curve is continuous but its tangent has a kink.
        let a = 1.;
        let b = 16.;
        let k = 4.;
        let q = 0.5;
        let join = 0.2;
        let offset = (a - b) / 4.;
        let w = k * k * k;
        let curve = CurveGeometry::nurbs(
            NurbsCurve::new(
                3,
                vec![
                    [0., a / 4., 0.],
                    [1. / 3., -a / 12., 0.],
                    [2. / 3., -a / 12., 0.],
                    [1., a / 4., 0.],
                    [1. + 1. / 3., offset - b / 12., 0.],
                    [1. + 2. / 3., offset - b / 12., 0.],
                    [2., a / 4., 0.],
                ],
                vec![1., k, k * k, w, w * q, w * q * q, w * q * q * q],
                vec![0., 0., 0., 0., join, join, join, 1., 1., 1., 1.],
            )
            .unwrap(),
        );
        let first = primitive(a, k, 1.) - primitive(a, k, 0.);
        let second = primitive(b, q, 1.) - primitive(b, q, 0.);
        let table = curve.length_table(&|| false).unwrap();
        assert!((table.total() - (first + second)).abs() < 1e-7);
        let at_join = table.leaves.iter().find(|leaf| leaf.hi == join).unwrap();
        assert!((at_join.end - first).abs() < 1e-8);
        assert_eq!(
            table.parameter(&curve, at_join.end, &|| false).unwrap(),
            join
        );
        let mut cursor = table.cursor(&curve);
        let mut previous = 0.;
        for i in 0..=512 {
            let fraction = i as f64 / 512.;
            let t = cursor
                .parameter(table.total() * fraction, &|| false)
                .unwrap();
            assert!(previous <= t);
            previous = t;
            let length = if t <= join {
                primitive(a, k, t / join) - primitive(a, k, 0.)
            } else {
                first + primitive(b, q, (t - join) / (1. - join)) - primitive(b, q, 0.)
            };
            assert!((length - (first + second) * fraction).abs() < 1e-7);
        }
    }

    #[test]
    fn analytic_helix_has_constant_speed_in_both_directions() {
        let radius = 3.;
        let turns = 4.;
        let rise = 5.;
        let curve = CurveGeometry::helix(
            [0.; 3],
            [radius, 0., 0.],
            [0., radius, 0.],
            [0., 0., rise],
            turns,
            0.,
        )
        .unwrap();
        let exact = (radius * TAU * turns).hypot(rise);
        for g in [curve.clone(), curve.reversed()] {
            let table = g.length_table(&|| false).unwrap();
            assert!((table.total() - exact).abs() < 1e-10);
            let mut cursor = table.cursor(&g);
            for i in 0..=512 {
                let f = i as f64 / 512.;
                let t = cursor.parameter(table.total() * f, &|| false).unwrap();
                assert!((t - f).abs() < 1e-11);
            }
        }
    }

    #[test]
    fn stationary_cubic_retains_monotone_inverse() {
        // x(t)=(t-1/2)^3+1/8. Its derivative vanishes at the middle,
        // but it is monotone and its arc length is exactly x(t).
        let curve = CurveGeometry::nurbs(
            NurbsCurve::bezier(vec![
                [0., 0., 0.],
                [0.25, 0., 0.],
                [0., 0., 0.],
                [0.25, 0., 0.],
            ])
            .unwrap(),
        );
        let table = curve.length_table(&|| false).unwrap();
        assert!((table.total() - 0.25).abs() < 1e-14);
        let mut cursor = table.cursor(&curve);
        for i in 0..=512 {
            let s = table.total() * (i as f64 / 512.);
            let t = cursor.parameter(s, &|| false).unwrap();
            assert!((curve.point(t).unwrap()[0] - s).abs() < 1e-12);
        }
    }

    #[test]
    fn tighter_tolerance_and_compensated_prefix() {
        let curve = parabola(1., 1.);
        let normal = curve.length_table(&|| false).unwrap();
        let tight = curve
            .length_table_with_tolerance(1e-12, 1e-12, &|| false)
            .unwrap();
        let exact = primitive(1., 1., 1.) - primitive(1., 1., 0.);
        assert!(tight.leaves.len() >= normal.leaves.len());
        assert!((tight.total() - exact).abs() < 2e-11);
        for [a, r] in [[0., 0.], [f64::NAN, 1e-9], [-1., 1e-9], [1., 1e-9]] {
            assert!(curve.length_table_with_tolerance(a, r, &|| false).is_err());
        }
        assert!(
            curve
                .length_table_with_tolerance(1e-12, 1e-12, &|| true)
                .is_err()
        );

        let mut table = LengthTable::new(9, DEFAULT_ARC_TOLERANCE);
        let big = 2_f64.powi(53);
        table.push_leaf(0., 1. / 9., big, None).unwrap();
        for i in 1..9 {
            table
                .push_leaf(i as f64 / 9., (i + 1) as f64 / 9., 1., None)
                .unwrap();
        }
        assert_eq!(table.total(), big + 8.);
        assert!(table.leaves.windows(2).all(|w| w[0].end <= w[1].end));
    }

    #[test]
    fn cached_bisection_reuses_samples_without_changing_any_bits() {
        let curve = parabola(1., 1.);
        let table = curve.length_table(&|| false).unwrap();
        let leaf = &table.leaves[0];
        let mut samples = [None; ARC_INVERSE_STEPS];
        let mut cached_work = 0;
        let mut plain_work = 0;
        for i in 1..512 {
            let target = leaf.len * i as f64 / 512.;
            let mut work = 0;
            let a = bisect_arc_inverse(leaf, &curve, target, &|| false, &mut work, None).unwrap();
            plain_work += work;
            work = 0;
            let b = bisect_arc_inverse(
                leaf,
                &curve,
                target,
                &|| false,
                &mut work,
                Some(&mut samples),
            )
            .unwrap();
            cached_work += work;
            assert_eq!(a.to_bits(), b.to_bits());
        }
        assert!(
            cached_work * 100 < plain_work * 85,
            "cached {cached_work}, baseline {plain_work}"
        );
    }

    #[test]
    fn higher_degree_predictor_is_useful_and_bracket_checked() {
        let curve = parabola(1., 1.);
        let table = curve.length_table(&|| false).unwrap();
        let mut accepted = 0;
        for i in 1..512 {
            let s = table.total() * i as f64 / 512.;
            let j = table.leaves.partition_point(|leaf| leaf.end < s);
            let leaf = &table.leaves[j];
            let start = if j == 0 { 0. } else { table.leaves[j - 1].end };
            let target = s - start;
            if let Some(t) = try_arc_inverse(leaf, &curve, target, &|| false).unwrap() {
                let mut work = 0;
                let reference =
                    bisect_arc_inverse(leaf, &curve, target, &|| false, &mut work, None).unwrap();
                assert!((t - reference).abs() <= (leaf.hi - leaf.lo) / 2_f64.powi(41));
                accepted += 1;
            }
        }
        assert!(accepted >= 256, "accepted {accepted} of 511");
    }

    // Run explicitly in release mode; timing is diagnostic, never a flaky CI gate.
    #[test]
    #[ignore = "release-mode diagnostic benchmark"]
    fn benchmark_cubic_arc_inverse_4096() {
        use std::{hint::black_box, time::Instant};

        let curve = parabola(32., 4.);
        let start = Instant::now();
        let table = curve.length_table(&|| false).unwrap();
        eprintln!(
            "arc table: {:?}, {} leaves",
            start.elapsed(),
            table.leaves.len()
        );

        let start = Instant::now();
        for i in 1..4096 {
            let s = table.total() * i as f64 / 4096.;
            let j = table.leaves.partition_point(|leaf| leaf.end < s);
            let leaf = &table.leaves[j];
            let prefix = if j == 0 { 0. } else { table.leaves[j - 1].end };
            let mut work = 0;
            black_box(
                bisect_arc_inverse(leaf, &curve, s - prefix, &|| false, &mut work, None).unwrap(),
            );
        }
        let baseline = start.elapsed();
        let start = Instant::now();
        let mut cursor = table.cursor(&curve);
        for i in 1..4096 {
            black_box(
                cursor
                    .parameter(table.total() * i as f64 / 4096., &|| false)
                    .unwrap(),
            );
        }
        eprintln!(
            "fixed bisection: {baseline:?}; checked batch: {:?}",
            start.elapsed()
        );
    }
}
