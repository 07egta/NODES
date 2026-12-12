//! Mathematical surfaces and a deliberately restricted, planar B-rep.
//! No external kernel. A tessellation is a derived Mesh, not a solid.
use crate::curve_geometry::{CurveGeometry, NurbsCurve};
use crate::model::{Curve, Mesh};
use crate::surface_curvature::{Curvature, SurfaceJet2};
use std::collections::BTreeMap;
use std::f64::consts::{PI, TAU};
use std::sync::Arc;

mod adaptive;
pub mod certified_intersection;
#[path = "surface_projection.rs"]
mod projection;
pub use adaptive::AdaptiveMesh;

pub type Point3 = [f64; 3];
type R<T> = Result<T, String>;
const MAX_CONTROL: usize = 32;
const MAX_DEGREE: usize = 8;
const MIN_SIZE: f64 = 1e-3;
const MAX_SIZE: f64 = 1e6;

fn fail<T>(msg: &str) -> R<T> {
    Err(msg.into())
}
fn finite(p: Point3) -> bool {
    p.iter().all(|x| x.is_finite() && x.abs() <= 1e9)
}
fn add(a: Point3, b: Point3) -> Point3 {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: Point3, b: Point3) -> Point3 {
    std::array::from_fn(|i| a[i] - b[i])
}
fn mul(a: Point3, t: f64) -> Point3 {
    a.map(|x| x * t)
}
fn dot(a: Point3, b: Point3) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
fn difference_of_products(a: f64, b: f64, c: f64, d: f64) -> f64 {
    let product = c * d;
    // Recover the rounding error of c*d, then form a*b-product with one
    // rounding. Subtracting two separately rounded products can erase a small
    // plane normal even when all input coordinates are exactly representable.
    let correction = (-c).mul_add(d, product);
    a.mul_add(b, -product) + correction
}
fn cross(a: Point3, b: Point3) -> Point3 {
    [
        difference_of_products(a[1], b[2], a[2], b[1]),
        difference_of_products(a[2], b[0], a[0], b[2]),
        difference_of_products(a[0], b[1], a[1], b[0]),
    ]
}
fn norm(a: Point3) -> f64 {
    dot(a, a).sqrt()
}
fn size(x: f64) -> R<f64> {
    if (MIN_SIZE..=MAX_SIZE).contains(&x) {
        Ok(x)
    } else {
        fail("寸法は 0.001〜1000000 の有限値にしてください。")
    }
}
fn uv(t: f64) -> R<f64> {
    if (0.0..=1.0).contains(&t) {
        Ok(t)
    } else {
        fail("U/V は 0〜1 の範囲です。")
    }
}
fn check_cancel(stop: &dyn Fn() -> bool) -> R<()> {
    if stop() {
        fail("計算を停止しました。")
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub point: Point3,
    pub du: Point3,
    pub dv: Point3,
}
impl Sample {
    pub fn normal(self) -> R<Point3> {
        let n = cross(self.du, self.dv);
        let len = norm(n);
        let scale = norm(self.du) * norm(self.dv);
        if !len.is_finite() || !scale.is_finite() || scale == 0. || len <= scale * 1e-12 {
            return fail("曲面の接線が特異なため法線を決定できません。");
        }
        Ok(mul(n, 1. / len))
    }
    fn checked(self) -> R<Self> {
        if finite(self.point) && self.du.iter().chain(&self.dv).all(|x| x.is_finite()) {
            Ok(self)
        } else {
            fail("曲面評価が有限値になりません。")
        }
    }
}

/// Clamped nonperiodic tensor-product NURBS. U-major grid: index = i * nv + j.
/// Knot domains are native; public evaluation uses normalized UV [0,1].
/// Positive rational weights only. Inner knot multiplicity <= degree.
#[derive(Clone, Debug, PartialEq)]
pub struct NurbsSurface {
    nu: usize,
    nv: usize,
    pu: usize,
    pv: usize,
    ku: Vec<f64>,
    kv: Vec<f64>,
    points: Vec<Point3>,
    weights: Vec<f64>,
    closed_u: bool,
}
fn check_knots(n: usize, p: usize, k: &[f64]) -> R<()> {
    if p == 0
        || p > MAX_DEGREE
        || n <= p
        || n > MAX_CONTROL
        || k.len() != n + p + 1
        || k.iter().any(|x| !x.is_finite() || x.abs() > 1e9)
        || k.windows(2).any(|x| x[0] > x[1])
    {
        return fail("NURBS の次数・節点・制御点数が無効です。");
    }
    let a = k[p];
    let b = k[n];
    if b - a < 1e-9
        || k[..=p].iter().any(|x| *x != a)
        || k[n..].iter().any(|x| *x != b)
        || k[p + 1] <= a
        || k[n - 1] >= b
    {
        return fail("クランプされた非周期節点ベクトルが必要です。");
    }
    let mut run = 1;
    for i in p + 2..n {
        run = if k[i] == k[i - 1] { run + 1 } else { 1 };
        if run > p {
            return fail("内部節点の多重度が次数を超えています。");
        }
    }
    Ok(())
}

/// The same one-sided span selects basis values and their local support.
fn knot_span(k: &[f64], n: usize, p: usize, t: f64) -> usize {
    if t == k[n] {
        n - 1
    } else {
        (p..n).find(|&i| k[i] <= t && t < k[i + 1]).unwrap_or(p)
    }
}

/// Cox-de Boor basis and analytical first derivative. At the right endpoint use
/// the interval on its left. At an interior knot choose the right-hand derivative.
// Bounded by check_knots. The extra slot is the degree-zero right neighbor.
// Keep full indices and arithmetic order, but avoid repeated heap allocation.
type BasisBuffer = [f64; MAX_CONTROL + MAX_DEGREE + 1];

#[derive(Clone, Copy)]
struct AxisChart<'a> {
    knots: &'a [f64],
    t: f64,
    scale: f64,
    selected_span: Option<usize>,
}

impl AxisChart<'_> {
    fn span(&self, n: usize, p: usize) -> usize {
        match self.selected_span {
            Some(span) => span,
            None => knot_span(self.knots, n, p, self.t),
        }
    }
}

/// Compare t*width with the exact native offset in a same-sign chart.
/// A power-of-two scale makes even the smallest input width safe for FMA.
fn translated_knot_side(t: f64, width: f64, offset: f64) -> f64 {
    const SCALE: f64 = f64::from_bits((1023_u64 + 512) << 52);
    let s = if width < 1. { SCALE } else { 1. };
    (width * s).mul_add(t, -(offset * s))
}

fn borrowed_axis_chart(k: &[f64], n: usize, p: usize, t: f64) -> Option<AxisChart<'_>> {
    // The clamped full linear and quadratic spans have Bernstein bases
    // in normalized coordinates. Do not round t through a distant native knot.
    let bezier_knots: Option<&[f64]> = match (n, p) {
        (2, 1) => Some(&[0., 0., 1., 1.]),
        (3, 2) => Some(&[0., 0., 0., 1., 1., 1.]),
        _ => None,
    };
    if let Some(knots) = bezier_knots {
        return Some(AxisChart {
            knots,
            t,
            scale: 1.,
            selected_span: None,
        });
    }
    let (a, b) = (k[p], k[n]);
    let width = b - a;
    let native = if t == 1. { b } else { a + width * t };
    // A short internal span can also occur in a much wider domain. If mapping
    // t rounded onto an interior knot from either side, keep the requested side.
    // Restrict the translated chart to offsets where subtracting a is exact:
    // the knots have the same sign, and lie within a factor of two of a.
    let inner = &k[p + 1..n];
    let rounded_to_inner_knot = width <= a.abs() * 0.5
        && inner
            .get(inner.partition_point(|&knot| knot < native))
            .is_some_and(|&knot| knot == native)
        && translated_knot_side(t, width, native - a) != 0.;
    if width <= a.abs() / 1_048_576. || rounded_to_inner_knot {
        return None;
    }
    Some(AxisChart {
        knots: k,
        t: native,
        scale: width,
        selected_span: None,
    })
}

fn normalized_axis_chart<'a>(
    k: &'a [f64],
    n: usize,
    p: usize,
    t: f64,
    buffer: &'a mut Option<BasisBuffer>,
) -> R<AxisChart<'a>> {
    if let Some(chart) = borrowed_axis_chart(k, n, p, t) {
        return Ok(chart);
    }
    translated_axis_chart(k, n, p, t, buffer)
}

// Only call this after the borrowed path has declined the axis.
fn translated_axis_chart<'a>(
    k: &'a [f64],
    n: usize,
    p: usize,
    t: f64,
    buffer: &'a mut Option<BasisBuffer>,
) -> R<AxisChart<'a>> {
    let a = k[p];
    let width = k[n] - a;
    let buffer = buffer.insert([0.; MAX_CONTROL + MAX_DEGREE + 1]);
    let local = &mut buffer[..k.len()];
    for (dst, &src) in local.iter_mut().zip(k) {
        *dst = (src - a) / width;
    }
    if local
        .windows(2)
        .zip(k.windows(2))
        .any(|(local, native)| native[0] < native[1] && local[0] >= local[1])
    {
        return fail("U/V の正規化で異なる節点を区別できません。");
    }
    let mut span = knot_span(local, n, p, t);
    if span > p && local[span] == t {
        let first = local.partition_point(|&knot| knot < t);
        // A rounded local knot is not necessarily the same parameter as t.
        // Choose the exact side without moving the evaluation coordinate.
        if first > p && translated_knot_side(t, width, k[first] - a) < 0. {
            span = first - 1;
        }
    }
    Ok(AxisChart {
        knots: local,
        t,
        scale: 1.,
        selected_span: Some(span),
    })
}

fn basis(k: &[f64], p: usize, t: f64, span: usize) -> (BasisBuffer, BasisBuffer) {
    let mut b = [0.; MAX_CONTROL + MAX_DEGREE + 1];
    b[span] = 1.;
    let mut lower = [0.; MAX_CONTROL + MAX_DEGREE + 1];
    for d in 1..=p {
        if d == p {
            lower = b;
        }
        let mut next = [0.; MAX_CONTROL + MAX_DEGREE + 1];
        // From the degree-zero seed at span, each recurrence can extend its
        // support one index to the left. Other full-vector entries stay zero.
        for i in span - d..=span {
            let l = k[i + d] - k[i];
            let r = k[i + d + 1] - k[i + 1];
            if l > 0. {
                next[i] += (t - k[i]) * b[i] / l;
            }
            if r > 0. {
                next[i] += (k[i + d + 1] - t) * b[i + 1] / r;
            }
        }
        b = next;
    }
    let mut d = [0.; MAX_CONTROL + MAX_DEGREE + 1];
    for i in span - p..=span {
        let l = k[i + p] - k[i];
        let r = k[i + p + 1] - k[i + 1];
        let a = if l > 0. { p as f64 * lower[i] / l } else { 0. };
        let z = if r > 0. {
            p as f64 * lower[i + 1] / r
        } else {
            0.
        };
        d[i] = a - z;
    }
    (b, d)
}
/// Values and exact first/second derivatives of the B-spline basis.
/// Recurrence: N'_(i,p)=p*N_(i,p-1)/(k[i+p]-k[i]) -
/// p*N_(i+1,p-1)/(k[i+p+1]-k[i+1]); differentiate once more for N''.
fn basis_second(k: &[f64], p: usize, t: f64, span: usize) -> [BasisBuffer; 3] {
    let mut b = [0.; MAX_CONTROL + MAX_DEGREE + 1];
    b[span] = 1.;
    let mut d = [0.; MAX_CONTROL + MAX_DEGREE + 1];
    let mut dd = d;
    for degree in 1..=p {
        let mut next = [0.; MAX_CONTROL + MAX_DEGREE + 1];
        let mut nd = next;
        let mut ndd = next;
        // Values and both derivatives share this support. Keep endpoint terms
        // even when their basis value alone is zero.
        for i in span - degree..=span {
            let l = k[i + degree] - k[i];
            let r = k[i + degree + 1] - k[i + 1];
            if l > 0. {
                next[i] += (t - k[i]) * b[i] / l;
                nd[i] += degree as f64 * b[i] / l;
                ndd[i] += degree as f64 * d[i] / l;
            }
            if r > 0. {
                next[i] += (k[i + degree + 1] - t) * b[i + 1] / r;
                nd[i] -= degree as f64 * b[i + 1] / r;
                ndd[i] -= degree as f64 * d[i + 1] / r;
            }
        }
        b = next;
        d = nd;
        dd = ndd;
    }
    [b, d, dd]
}
/// Do not invent a unique curvature at a knot where the parameterization is not C2.
/// Normalized UV conversion can land a few ULPs from an intended native knot.
fn require_second_order_continuity(k: &[f64], n: usize, p: usize, t: f64) -> R<()> {
    // At the exact domain endpoints the documented derivative is one-sided.
    if t == k[p] || t == k[n] {
        return Ok(());
    }
    let tolerance = 8. * f64::EPSILON * k[p].abs().max(k[n].abs()).max(1.);
    let mut first = p + 1;
    while first < n {
        let knot = k[first];
        let mut end = first + 1;
        while end < n && k[end] == knot {
            end += 1;
        }
        // Multiplicity counts exactly equal knots, not nearby distinct knots.
        // Otherwise a pair of close simple cubic knots would be misclassified.
        if (t - knot).abs() <= tolerance && p.saturating_sub(end - first) < 2 {
            return fail(
                "二階微分が連続でない内部ノット付近では曲率を一意に評価できません。U/Vをノットからずらしてください。",
            );
        }
        first = end;
    }
    Ok(())
}

impl NurbsSurface {
    /// Control grid, knots and degrees with U and V swapped. A surface closed in U
    /// is refused because the result would need closure in V.
    pub fn transposed(&self) -> R<Self> {
        if self.closed_u {
            return fail("閉じた曲面は転置できません。");
        }
        let mut points = Vec::with_capacity(self.points.len());
        let mut weights = Vec::with_capacity(self.weights.len());
        for j in 0..self.nv {
            for i in 0..self.nu {
                let k = i * self.nv + j;
                points.push(self.points[k]);
                weights.push(self.weights[k]);
            }
        }
        Self::new(
            self.nv,
            self.nu,
            self.pv,
            self.pu,
            self.kv.clone(),
            self.ku.clone(),
            points,
            weights,
        )
    }
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        nu: usize,
        nv: usize,
        pu: usize,
        pv: usize,
        ku: Vec<f64>,
        kv: Vec<f64>,
        points: Vec<Point3>,
        weights: Vec<f64>,
    ) -> R<Self> {
        check_knots(nu, pu, &ku)?;
        check_knots(nv, pv, &kv)?;
        if points.len() != nu * nv
            || weights.len() != points.len()
            || points.iter().any(|p| !finite(*p))
            || weights.iter().any(|w| !(1e-6..=1e6).contains(w))
        {
            return fail("NURBS の制御格子または正の重みが無効です。");
        }
        Ok(Self {
            nu,
            nv,
            pu,
            pv,
            ku,
            kv,
            points,
            weights,
            closed_u: false,
        })
    }
    /// Insert one internal knot in normalized U (true) or V (false).
    /// Boehm refinement in homogeneous coordinates leaves the mathematical
    /// surface unchanged. Keep the existing native domain and closed seam.
    /// Positive-weight blending is evaluated in a local affine frame to avoid
    /// multiplying large world coordinates by weights unnecessarily.
    pub fn insert_knot(&self, along_u: bool, t: f64, stop: &dyn Fn() -> bool) -> R<Self> {
        check_cancel(stop)?;
        let t = uv(t)?;
        let (n, p, knots) = if along_u {
            (self.nu, self.pu, &self.ku)
        } else {
            (self.nv, self.pv, &self.kv)
        };
        if n >= MAX_CONTROL {
            return fail("NURBS の制御点数の上限に達しました。");
        }
        let x = knots[p] + (knots[n] - knots[p]) * t;
        if !(knots[p] < x && x < knots[n]) {
            return fail("内部ノットを指定してください。端点への挿入はできません。");
        }
        if knots.iter().filter(|&&k| k == x).count() >= p {
            return fail("内部ノットの多重度が次数を超えます。");
        }
        let span = solidcraft_geom::bspline::find_span(knots, p, n, x)
            .ok_or_else(|| "ノット区間を決定できません。".to_string())?;
        let mut refined = knots.clone();
        refined.insert(span + 1, x);
        let (nu, nv) = if along_u {
            (self.nu + 1, self.nv)
        } else {
            (self.nu, self.nv + 1)
        };
        let mut points = Vec::with_capacity(nu * nv);
        let mut weights = Vec::with_capacity(nu * nv);
        for i in 0..nu {
            check_cancel(stop)?;
            for j in 0..nv {
                let a = if along_u { i } else { j };
                let at = |k: usize| {
                    if along_u {
                        k * self.nv + j
                    } else {
                        i * self.nv + k
                    }
                };
                let (point, weight) = if a + p <= span {
                    let k = at(a);
                    (self.points[k], self.weights[k])
                } else if a > span {
                    let k = at(a - 1);
                    (self.points[k], self.weights[k])
                } else {
                    let left = at(a - 1);
                    let right = at(a);
                    let den = knots[a + p] - knots[a];
                    if den <= 0. {
                        return fail("ノット挿入の分母が無効です。");
                    }
                    let alpha = (x - knots[a]) / den;
                    let wl = self.weights[left];
                    let wr = self.weights[right];
                    let l = (1. - alpha) * wl;
                    let r = alpha * wr;
                    // The exact blended weight is in the input interval.
                    let w = (l + r).clamp(wl.min(wr), wl.max(wr));
                    let (origin, other, fraction) = if l >= r {
                        (self.points[left], self.points[right], r / w)
                    } else {
                        (self.points[right], self.points[left], l / w)
                    };
                    let q =
                        std::array::from_fn(|k| fraction.mul_add(other[k] - origin[k], origin[k]));
                    (q, w)
                };
                points.push(point);
                weights.push(weight);
            }
        }
        let (ku, kv) = if along_u {
            (refined, self.kv.clone())
        } else {
            (self.ku.clone(), refined)
        };
        let mut result = Self::new(nu, nv, self.pu, self.pv, ku, kv, points, weights)?;
        result.closed_u = self.closed_u;
        Ok(result)
    }

    pub fn bilinear(p00: Point3, p01: Point3, p10: Point3, p11: Point3) -> R<Self> {
        Self::new(
            2,
            2,
            1,
            1,
            vec![0., 0., 1., 1.],
            vec![0., 0., 1., 1.],
            vec![p00, p01, p10, p11],
            vec![1.; 4],
        )
    }
    pub fn panel(width: f64, depth: f64, rise: f64) -> R<Self> {
        size(width)?;
        size(depth)?;
        if !rise.is_finite() || rise.abs() > MAX_SIZE {
            return fail("曲面の高さが無効です。");
        }
        let mut p = Vec::new();
        for i in 0..3 {
            for j in 0..3 {
                p.push([
                    width * (i as f64 / 2. - 0.5),
                    depth * (j as f64 / 2. - 0.5),
                    if i == 1 && j == 1 { rise } else { 0. },
                ]);
            }
        }
        Self::new(
            3,
            3,
            2,
            2,
            vec![0., 0., 0., 1., 1., 1.],
            vec![0., 0., 0., 1., 1., 1.],
            p,
            vec![1.; 9],
        )
    }
    /// Revolve a quadratic Bezier radius/height profile about Z.
    /// The U circle is exact rational quadratic (four quarter arcs).
    /// The middle radius is a control value, not the radius at mid-height.
    pub fn vase(r0: f64, rm: f64, r1: f64, h: f64) -> R<Self> {
        for r in [r0, rm, r1, h] {
            size(r)?;
        }
        let ring = [
            [1., 0.],
            [1., 1.],
            [0., 1.],
            [-1., 1.],
            [-1., 0.],
            [-1., -1.],
            [0., -1.],
            [1., -1.],
            [1., 0.],
        ];
        let mut points = Vec::new();
        let mut weights = Vec::new();
        for (i, [x, y]) in ring.into_iter().enumerate() {
            for (r, z) in [(r0, 0.), (rm, h / 2.), (r1, h)] {
                points.push([r * x, r * y, z]);
                weights.push(if i % 2 == 0 { 1. } else { 0.5f64.sqrt() });
            }
        }
        let mut s = Self::new(
            9,
            3,
            2,
            2,
            vec![0., 0., 0., 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1., 1., 1.],
            vec![0., 0., 0., 1., 1., 1.],
            points,
            weights,
        )?;
        s.closed_u = true;
        Ok(s)
    }
    /// Euclidean linear interpolation between compatible exact NURBS sections.
    /// Equal degree, knots and corresponding weights are required: interpolating
    /// unequal homogeneous weights would produce a different, non-ruled surface.
    /// Legacy polylines remain exact piecewise-linear inputs, not smooth fits.
    pub fn ruled(a: &Curve, b: &Curve, reverse: bool) -> R<Self> {
        if a.geometry.is_some() || b.geometry.is_some() {
            let profile = |c: &Curve, reverse: bool| -> R<NurbsCurve> {
                let g = crate::curve_nodes::geometry(c)?;
                let n = g
                    .as_nurbs()
                    .ok_or("線織曲面にはNURBS断面が必要です。解析らせんは未対応です。")?;
                if n.periodic() {
                    return fail(
                        "周期NURBS断面は線織曲面で未対応です。クランプされた断面が必要です。",
                    );
                }
                let [lo, hi] = n.domain();
                let backward = if g.domain() == [lo, hi] {
                    false
                } else if g.domain() == [hi, lo] {
                    true
                } else {
                    return fail(
                        "切り出したNURBS断面の線織曲面は未対応です。全区間を使用してください。",
                    );
                };
                let mut points = n.control_points();
                let mut weights = n.weights();
                let mut knots: Vec<_> = n.knots().iter().map(|u| (u - lo) / (hi - lo)).collect();
                if backward != reverse {
                    points.reverse();
                    weights.reverse();
                    knots = knots.into_iter().rev().map(|u| 1. - u).collect();
                }
                NurbsCurve::new(n.degree(), points, weights, knots)
            };
            let a_n = profile(a, false)?;
            let b_n = profile(b, reverse)?;
            let a_p = a_n.control_points();
            let b_p = b_n.control_points();
            let a_w = a_n.weights();
            let b_w = b_n.weights();
            if a.closed != b.closed
                || a_n.degree() != b_n.degree()
                || a_n.knots() != b_n.knots()
                || a_w != b_w
            {
                return fail("線織曲面のNURBS断面は同じ次数・ノット・重み・開閉状態が必要です。");
            }
            let mut points = Vec::with_capacity(a_p.len() * 2);
            let mut weights = Vec::with_capacity(a_p.len() * 2);
            for ((a, b), w) in a_p.into_iter().zip(b_p).zip(a_w) {
                points.extend([a, b]);
                weights.extend([w, w]);
            }
            let mut surface = Self::new(
                points.len() / 2,
                2,
                a_n.degree(),
                1,
                a_n.knots().to_vec(),
                vec![0., 0., 1., 1.],
                points,
                weights,
            )?;
            surface.closed_u = a.closed;
            return Ok(surface);
        }
        let n = a.points.len();
        if a.closed != b.closed
            || n != b.points.len()
            || n < 2
            || n + usize::from(a.closed) > MAX_CONTROL
            || (a.closed && n < 3)
        {
            return fail("同じ点数・開閉状態の曲線2本が必要です（開2〜32点、閉3〜31点）。");
        }
        let mut right = b.points.clone();
        if reverse {
            if b.closed {
                right[1..].reverse();
            } else {
                right.reverse();
            }
        }
        for points in [&a.points, &right] {
            if points.windows(2).any(|p| norm(sub(p[1], p[0])) < 1e-9)
                || (a.closed && norm(sub(points[0], points[n - 1])) < 1e-9)
            {
                return fail("断面に重複する隣接点があります。");
            }
        }
        let nu = n + usize::from(a.closed);
        let mut points = Vec::with_capacity(nu * 2);
        for i in 0..nu {
            points.push(a.points[i % n]);
            points.push(right[i % n]);
        }
        let mut ku = vec![0., 0.];
        for i in 1..nu - 1 {
            ku.push(i as f64 / (nu - 1) as f64);
        }
        ku.extend([1., 1.]);
        let mut s = Self::new(
            nu,
            2,
            1,
            1,
            ku,
            vec![0., 0., 1., 1.],
            points,
            vec![1.; nu * 2],
        )?;
        s.closed_u = a.closed;
        Ok(s)
    }
    /// Contract one tensor-product basis in homogeneous coordinates. The resulting
    /// NURBS curve preserves the varying parameter, knots, degree and rational locus.
    pub fn iso_curve(&self, constant_u: bool, t: f64) -> R<CurveGeometry> {
        uv(t)?;
        let (fixed_count, fixed_degree, fixed_knots, count, degree, knots) = if constant_u {
            (self.nu, self.pu, &self.ku, self.nv, self.pv, &self.kv)
        } else {
            (self.nv, self.pv, &self.kv, self.nu, self.pu, &self.ku)
        };
        let mut buffer = None;
        let chart = normalized_axis_chart(fixed_knots, fixed_count, fixed_degree, t, &mut buffer)?;
        let span = chart.span(fixed_count, fixed_degree);
        let (coefficients, _) = basis(chart.knots, fixed_degree, chart.t, span);
        let mut points = Vec::with_capacity(count);
        let mut weights = Vec::with_capacity(count);
        for varying in 0..count {
            let mut h = [0.; 4];
            for (fixed, coefficient) in coefficients.iter().take(fixed_count).enumerate() {
                let k = if constant_u {
                    fixed * self.nv + varying
                } else {
                    varying * self.nv + fixed
                };
                let w = coefficient * self.weights[k];
                for (axis, value) in h[..3].iter_mut().enumerate() {
                    *value += w * self.points[k][axis];
                }
                h[3] += w;
            }
            if h[3] <= 0. || !h[3].is_finite() {
                return fail("等値曲線の同次座標が無効です。");
            }
            points.push([h[0] / h[3], h[1] / h[3], h[2] / h[3]]);
            weights.push(h[3]);
        }
        Ok(CurveGeometry::nurbs(NurbsCurve::new(
            degree,
            points,
            weights,
            knots.clone(),
        )?))
    }
    /// Work near the most influential control point. Rational derivatives are
    /// translation invariant; subtracting a large world offset only after
    /// homogeneous accumulation can otherwise erase the whole derivative.
    fn evaluation_origin(
        &self,
        bu: &[f64],
        bv: &[f64],
        us: std::ops::Range<usize>,
        vs: std::ops::Range<usize>,
    ) -> Point3 {
        let mut largest = 0.;
        let mut origin = self.points[0];
        for i in us {
            for j in vs.clone() {
                let k = i * self.nv + j;
                let influence = bu[i] * bv[j] * self.weights[k];
                if influence > largest {
                    largest = influence;
                    origin = self.points[k];
                }
            }
        }
        origin
    }
    /// Rational derivatives from homogeneous tensor-product derivatives, not a
    /// finite difference or the display mesh. Internal non-C2 knots are rejected.
    pub fn derivatives2(&self, u: f64, v: f64, stop: &dyn Fn() -> bool) -> R<SurfaceJet2> {
        check_cancel(stop)?;
        let (u, v) = (uv(u)?, uv(v)?);
        let mut ku = None;
        let mut kv = None;
        let u = normalized_axis_chart(&self.ku, self.nu, self.pu, u, &mut ku)?;
        let v = normalized_axis_chart(&self.kv, self.nv, self.pv, v, &mut kv)?;
        require_second_order_continuity(u.knots, self.nu, self.pu, u.t)?;
        require_second_order_continuity(v.knots, self.nv, self.pv, v.t)?;
        let su = u.span(self.nu, self.pu);
        let sv = v.span(self.nv, self.pv);
        let [bu, du, duu] = basis_second(u.knots, self.pu, u.t, su);
        let [bv, dv, dvv] = basis_second(v.knots, self.pv, v.t, sv);
        let us = su - self.pu..su + 1;
        let vs = sv - self.pv..sv + 1;
        let origin = self.evaluation_origin(&bu, &bv, us.clone(), vs.clone());
        let su = u.scale;
        let sv = v.scale;
        let max_weight = self.weights.iter().copied().fold(0., f64::max);
        let mut h = [[0.; 4]; 6];
        for i in 0..self.nu {
            check_cancel(stop)?;
            // Preserve the existing cancellation checkpoints even for rows
            // whose basis and derivatives vanish on this knot span.
            if !us.contains(&i) {
                continue;
            }
            for j in vs.clone() {
                let k = i * self.nv + j;
                let w = self.weights[k] / max_weight;
                let p = sub(self.points[k], origin);
                let q = [p[0] * w, p[1] * w, p[2] * w, w];
                let coeff = [
                    bu[i] * bv[j],
                    du[i] * bv[j] * su,
                    bu[i] * dv[j] * sv,
                    duu[i] * bv[j] * su * su,
                    du[i] * dv[j] * su * sv,
                    bu[i] * dvv[j] * sv * sv,
                ];
                for order in 0..6 {
                    for axis in 0..4 {
                        h[order][axis] += coeff[order] * q[axis];
                    }
                }
            }
        }
        let w = h[0][3];
        if w <= 0. || !w.is_finite() {
            return fail("曲面の有理分母が無効です。");
        }
        let point: Point3 = std::array::from_fn(|i| h[0][i] / w);
        let du: Point3 = std::array::from_fn(|i| (h[1][i] - point[i] * h[1][3]) / w);
        let dv: Point3 = std::array::from_fn(|i| (h[2][i] - point[i] * h[2][3]) / w);
        let duu =
            std::array::from_fn(|i| (h[3][i] - point[i] * h[3][3] - 2. * du[i] * h[1][3]) / w);
        let duv = std::array::from_fn(|i| {
            (h[4][i] - point[i] * h[4][3] - du[i] * h[2][3] - dv[i] * h[1][3]) / w
        });
        let dvv =
            std::array::from_fn(|i| (h[5][i] - point[i] * h[5][3] - 2. * dv[i] * h[2][3]) / w);
        SurfaceJet2 {
            first: Sample {
                point: add(origin, point),
                du,
                dv,
            }
            .checked()?,
            duu,
            duv,
            dvv,
        }
        .checked()
    }
    pub fn native_domain(&self) -> [[f64; 2]; 2] {
        [
            [self.ku[self.pu], self.ku[self.nu]],
            [self.kv[self.pv], self.kv[self.nv]],
        ]
    }
    pub fn evaluate(&self, u: f64, v: f64) -> R<Sample> {
        let (u, v) = (uv(u)?, uv(v)?);
        let cu = borrowed_axis_chart(&self.ku, self.nu, self.pu, u);
        let cv = borrowed_axis_chart(&self.kv, self.nv, self.pv, v);
        match (cu, cv) {
            (Some(cu), Some(cv)) => self.evaluate_in_charts(cu, cv),
            (cu, cv) => self.evaluate_with_translated_chart(u, v, cu, cv),
        }
    }

    // Only calls that actually need a recentered axis carry the scratch buffers.
    #[cold]
    #[inline(never)]
    fn evaluate_with_translated_chart(
        &self,
        u: f64,
        v: f64,
        cu: Option<AxisChart<'_>>,
        cv: Option<AxisChart<'_>>,
    ) -> R<Sample> {
        let mut ku = None;
        let mut kv = None;
        let cu = match cu {
            Some(chart) => chart,
            None => translated_axis_chart(&self.ku, self.nu, self.pu, u, &mut ku)?,
        };
        let cv = match cv {
            Some(chart) => chart,
            None => translated_axis_chart(&self.kv, self.nv, self.pv, v, &mut kv)?,
        };
        self.evaluate_in_charts(cu, cv)
    }
    /// Native knot coordinates and native derivatives. Area integration uses
    /// these directly so short knot spans survive normalized-domain rounding.
    fn evaluate_native(&self, tu: f64, tv: f64) -> R<Sample> {
        self.evaluate_in_charts(
            AxisChart {
                knots: &self.ku,
                t: tu,
                scale: 1.,
                selected_span: None,
            },
            AxisChart {
                knots: &self.kv,
                t: tv,
                scale: 1.,
                selected_span: None,
            },
        )
    }

    fn evaluate_in_charts(&self, u: AxisChart<'_>, v: AxisChart<'_>) -> R<Sample> {
        let su = u.span(self.nu, self.pu);
        let sv = v.span(self.nv, self.pv);
        let (bu, du) = basis(u.knots, self.pu, u.t, su);
        let (bv, dv) = basis(v.knots, self.pv, v.t, sv);
        let us = su - self.pu..su + 1;
        let vs = sv - self.pv..sv + 1;
        let origin = self.evaluation_origin(&bu, &bv, us.clone(), vs.clone());
        let (mut h, mut hu, mut hv) = ([0.; 4], [0.; 4], [0.; 4]);
        for i in us {
            for j in vs.clone() {
                let k = i * self.nv + j;
                let w = self.weights[k];
                let p = sub(self.points[k], origin);
                let q = [p[0] * w, p[1] * w, p[2] * w, w];
                let x = bu[i] * bv[j];
                let y = du[i] * bv[j];
                let z = bu[i] * dv[j];
                for s in 0..4 {
                    h[s] += x * q[s];
                    hu[s] += y * q[s];
                    hv[s] += z * q[s];
                }
            }
        }
        if h[3] <= 0. || !h[3].is_finite() {
            return fail("NURBS の同次座標が無効です。");
        }
        let point = std::array::from_fn(|i| h[i] / h[3]);
        let du = std::array::from_fn(|i| (hu[i] - point[i] * hu[3]) / h[3]);
        let dv = std::array::from_fn(|i| (hv[i] - point[i] * hv[3]) / h[3]);
        Sample {
            point: add(origin, point),
            du: mul(du, u.scale),
            dv: mul(dv, v.scale),
        }
        .checked()
    }
}

#[cfg(test)]
mod linear_uv_chart_tests {
    use super::*;

    fn patch(u: [f64; 2], v: [f64; 2]) -> NurbsSurface {
        NurbsSurface::new(
            2,
            2,
            1,
            1,
            vec![u[0], u[0], u[1], u[1]],
            vec![v[0], v[0], v[1], v[1]],
            vec![[0., 0., 0.], [0., 8., 0.], [12., 0., 0.], [12., 8., 6.]],
            vec![1., 1., 3., 3.],
        )
        .unwrap()
    }

    fn close(actual: Point3, expected: Point3) {
        for (a, b) in actual.into_iter().zip(expected) {
            assert!(
                (a - b).abs() <= 2e-13 * b.abs().max(1.),
                "{a} differs from {b}"
            );
        }
    }

    #[test]
    fn shifted_quadratic_axis_preserves_the_polynomial_jet_in_both_directions() {
        let a = (1_u64 << 29) as f64;
        for end in [a.next_up(), a + 64. * (a.next_up() - a)] {
            let k = vec![a, a, a, end, end, end];
            let linear = vec![0., 0., 1., 1.];
            let rows = [
                [0., 0., 0.],
                [0., 8., 0.],
                [6., 0., 0.],
                [6., 8., 0.],
                [12., 0., 0.],
                [12., 8., 8.],
            ];
            let u_patch = NurbsSurface::new(
                3,
                2,
                2,
                1,
                k.clone(),
                linear.clone(),
                rows.to_vec(),
                vec![1.; 6],
            )
            .unwrap();
            let v_patch = NurbsSurface::new(
                2,
                3,
                1,
                2,
                linear,
                k,
                vec![rows[0], rows[2], rows[4], rows[1], rows[3], rows[5]],
                vec![1.; 6],
            )
            .unwrap();
            let (t, s) = (17. / 128., 13. / 32.);
            let point = [12. * t, 8. * s, 8. * t * t * s];
            let dt = [12., 0., 16. * t * s];
            let ds = [0., 8., 8. * t * t];
            let dtt = [0., 0., 16. * s];
            let dts = [0., 0., 16. * t];
            assert_eq!(u_patch.native_domain(), [[a, end], [0., 1.]]);
            assert_eq!(v_patch.native_domain(), [[0., 1.], [a, end]]);
            let first = u_patch.derivatives2(t, s, &|| false).unwrap();
            let other = v_patch.derivatives2(s, t, &|| false).unwrap();
            close(u_patch.evaluate(t, s).unwrap().point, point);
            close(v_patch.evaluate(s, t).unwrap().point, point);
            close(first.first.point, point);
            close(other.first.point, point);
            close(first.first.du, dt);
            close(first.first.dv, ds);
            close(other.first.du, ds);
            close(other.first.dv, dt);
            close(first.duu, dtt);
            close(other.dvv, dtt);
            close(first.duv, dts);
            close(other.duv, dts);
            close(first.dvv, [0.; 3]);
            close(other.duu, [0.; 3]);
        }
    }

    #[test]
    fn shifted_bilinear_axes_keep_normalized_rational_samples_and_jets() {
        let local = [0., 1.];
        let a = (1_u64 << 29) as f64;
        let narrow = [a, a.next_up()];
        let wider = [a, a + 64. * (a.next_up() - a)];
        let u: f64 = 17. / 128.;
        let v = 13. / 32.;
        let w = 1. + 2. * u;
        let r = 3. * u / w;
        let dr = 3. / w.powi(2);
        let ddr = -12. / w.powi(3);
        let point = [12. * r, 8. * v, 6. * r * v];
        let du = [12. * dr, 0., 6. * dr * v];
        let dv = [0., 8., 6. * r];
        for [uk, vk] in [
            [local, local],
            [wider, local],
            [local, narrow],
            [narrow, wider],
        ] {
            let surface = patch(uk, vk);
            assert_eq!(surface.native_domain(), [uk, vk]);
            let sample = surface.evaluate(u, v).unwrap();
            close(sample.point, point);
            close(sample.du, du);
            close(sample.dv, dv);
            let normal = [-v * 0.5, -r * 0.75, 1.];
            close(sample.normal().unwrap(), mul(normal, 1. / norm(normal)));
            let jet = surface.derivatives2(u, v, &|| false).unwrap();
            close(jet.first.point, point);
            close(jet.first.du, du);
            close(jet.first.dv, dv);
            close(jet.duu, [12. * ddr, 0., 6. * ddr * v]);
            close(jet.duv, [0., 0., 6. * dr]);
            close(jet.dvv, [0.; 3]);
        }
    }

    #[test]
    fn normalized_chart_only_prepares_scratch_when_recentering() {
        let mut scratch = None;
        let ordinary = [0., 0., 0.125, 1., 1.];
        let chart = normalized_axis_chart(&ordinary, 3, 1, 0.375, &mut scratch).unwrap();
        assert_eq!(chart.knots, &ordinary);
        assert_eq!(chart.t, 0.375);
        assert!(scratch.is_none());

        let a = (1_u64 << 29) as f64;
        let step = a.next_up() - a;
        let narrow = [a, a, a + 8. * step, a + 64. * step, a + 64. * step];
        let chart = normalized_axis_chart(&narrow, 3, 1, 0.375, &mut scratch).unwrap();
        assert_eq!(chart.knots, &ordinary);
        assert_eq!(chart.t, 0.375);
        assert!(scratch.is_some());
    }

    #[test]
    fn borrowed_evaluation_matches_the_scratch_path_bit_for_bit() {
        let points = [
            [0., 0., 0.],
            [0., 8., 0.],
            [1., 0., 1.],
            [1., 8., 2.],
            [17., 0., 4.],
            [17., 8., 6.],
        ];
        let origin = 2_f64.powi(29);
        let tick = origin.next_up() - origin;
        for (a, width, borrowed) in [(0., 1., true), (origin, 64. * tick, false)] {
            let split = a + width / 8.;
            let b = a + width;
            let knots = vec![a, a, split, b, b];
            let surface = NurbsSurface::new(
                3,
                2,
                1,
                1,
                knots.clone(),
                vec![0., 0., 1., 1.],
                points.to_vec(),
                vec![1., 0.75, 0.5, 0.875, 1.25, 1.],
            )
            .unwrap();
            let transpose = surface.transposed().unwrap();
            for t in [0., 0.125_f64.next_down(), 0.125, 0.125_f64.next_up(), 1.] {
                assert_eq!(borrowed_axis_chart(&knots, 3, 1, t).is_some(), borrowed);
                for (s, u, v) in [(&surface, t, 0.375), (&transpose, 0.375, t)] {
                    let a = s.evaluate(u, v).unwrap();
                    let mut ku = None;
                    let mut kv = None;
                    let cu = normalized_axis_chart(&s.ku, s.nu, s.pu, u, &mut ku).unwrap();
                    let cv = normalized_axis_chart(&s.kv, s.nv, s.pv, v, &mut kv).unwrap();
                    let b = s.evaluate_in_charts(cu, cv).unwrap();
                    assert_eq!(a.point.map(f64::to_bits), b.point.map(f64::to_bits));
                    assert_eq!(a.du.map(f64::to_bits), b.du.map(f64::to_bits));
                    assert_eq!(a.dv.map(f64::to_bits), b.dv.map(f64::to_bits));
                }
            }
        }
    }

    #[test]
    fn a_rounded_non_dyadic_knot_preserves_the_exact_first_derivative_side() {
        for (origin, step) in [2_f64.powi(29), -2_f64.powi(29)]
            .into_iter()
            .flat_map(|origin| [(origin, origin.next_up() - origin), (origin, 1024.)])
        {
            for (width, split, mid, at_mid_left) in [
                (10., 3., 0.3_f64, true),
                (10., 7., 0.7_f64, true),
                (8., 5., 0.625_f64, false),
            ] {
                let knot = origin + split * step;
                let end = origin + width * step;
                for (degree, controls) in
                    [(1, &[0., 1., 17.][..]), (2, &[0., 0.5, 1., 9., 17.][..])]
                {
                    let mut native = vec![origin; degree + 1];
                    native.extend(std::iter::repeat_n(knot, degree));
                    native.extend(std::iter::repeat_n(end, degree + 1));
                    let points = controls
                        .iter()
                        .flat_map(|&x| [[x, 0., 0.], [x, 8., 0.]])
                        .collect();
                    let surface = NurbsSurface::new(
                        controls.len(),
                        2,
                        degree,
                        1,
                        native,
                        vec![0., 0., 1., 1.],
                        points,
                        vec![1.; controls.len() * 2],
                    )
                    .unwrap();
                    let transposed = surface.transposed().unwrap();
                    let left = width / split;
                    let right = 16. * width / (width - split);
                    for (t, expected) in [
                        (0., left),
                        (mid.next_down(), left),
                        (mid, if at_mid_left { left } else { right }),
                        (mid.next_up(), right),
                        (1., right),
                    ] {
                        let point = surface.evaluate(t, 0.5).unwrap();
                        let other = transposed.evaluate(0.5, t).unwrap();
                        close(point.du, [expected, 0., 0.]);
                        close(other.dv, point.du);
                        close(
                            surface.iso_curve(true, t).unwrap().point(0.5).unwrap(),
                            point.point,
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn narrow_multispan_uv_keeps_the_correct_side_of_an_interior_knot() {
        let a = (1_u64 << 29) as f64;
        let delta = a.next_up() - a;
        let points = vec![
            [0., 0., 0.],
            [0., 8., 0.],
            [1., 0., 0.],
            [1., 8., 0.],
            [17., 0., 0.],
            [17., 8., 0.],
        ];
        for (first, width) in [(0., 1.), (a, 64. * delta), (-a, 64. * delta)] {
            let split = first + width / 8.;
            let last = first + width;
            let surface = NurbsSurface::new(
                3,
                2,
                1,
                1,
                vec![first, first, split, last, last],
                vec![0., 0., 1., 1.],
                points.clone(),
                vec![1.; 6],
            )
            .unwrap();
            let transposed = surface.transposed().unwrap();
            for (t, x, dx) in [
                (15. / 128., 15. / 16., 8.),
                (1. / 8., 1., 128. / 7.),
                (17. / 128., 8. / 7., 128. / 7.),
            ] {
                let sample = surface.evaluate(t, 0.5).unwrap();
                let other = transposed.evaluate(0.5, t).unwrap();
                close(sample.point, [x, 4., 0.]);
                close(sample.du, [dx, 0., 0.]);
                close(other.point, sample.point);
                close(other.dv, sample.du);
                let iso = surface.iso_curve(true, t).unwrap();
                close(iso.point(0.5).unwrap(), sample.point);
                if t == 0.125 {
                    assert!(surface.derivatives2(t, 0.5, &|| false).is_err());
                } else {
                    let jet2 = surface.derivatives2(t, 0.5, &|| false).unwrap();
                    close(jet2.first.point, sample.point);
                    close(jet2.first.du, sample.du);
                    close(jet2.duu, [0.; 3]);
                }
            }
        }
    }

    #[test]
    fn wide_domain_does_not_snap_to_a_short_interior_span() {
        let origin = (1_u64 << 29) as f64;
        let knot = 2.0_f64.powi(-30);
        for a in [0., origin, -origin - 2048.] {
            let width = if a == 0. { 1. } else { 1024. };
            let split = a + width * knot;
            let b = a + width;
            let surface = NurbsSurface::new(
                3,
                2,
                1,
                1,
                vec![a, a, split, b, b],
                vec![0., 0., 1., 1.],
                vec![
                    [0., 0., 0.],
                    [0., 8., 0.],
                    [0.5, 0., 0.],
                    [0.5, 8., 0.],
                    [16.5, 0., 0.],
                    [16.5, 8., 0.],
                ],
                vec![1.; 6],
            )
            .unwrap();
            let right = 16. / (1. - knot);
            for (t, x, derivative) in [
                (knot * 15. / 16., 15. / 32., 0.5 / knot),
                (knot, 0.5, right),
                (knot * 17. / 16., 0.5 + (knot / 16.) * right, right),
            ] {
                let first = surface.evaluate(t, 0.5).unwrap();
                close(first.point, [x, 4., 0.]);
                close(first.du, [derivative, 0., 0.]);
                let iso = surface.iso_curve(true, t).unwrap();
                close(iso.point(0.5).unwrap(), first.point);
                if t == knot {
                    assert!(surface.derivatives2(t, 0.5, &|| false).is_err());
                } else {
                    let jet = surface.derivatives2(t, 0.5, &|| false).unwrap();
                    close(jet.first.point, first.point);
                    close(jet.first.du, first.du);
                }
            }
        }
    }

    #[test]
    fn isocurve_uses_normalized_fixed_axis_without_changing_the_other_clock() {
        let a = (1_u64 << 29) as f64;
        let narrow = [a, a.next_up()];
        let local = [0., 1.];
        let u = 17. / 128.;
        let v = 13. / 32.;
        let exact = patch(local, local).evaluate(u, v).unwrap().point;
        let iso_u = patch(narrow, local).iso_curve(true, u).unwrap();
        let iso_v = patch(local, narrow).iso_curve(false, v).unwrap();
        assert_eq!(iso_u.domain(), local);
        assert_eq!(iso_v.domain(), local);
        close(iso_u.point(v).unwrap(), exact);
        close(iso_v.point(u).unwrap(), exact);
        let both = patch(narrow, narrow);
        assert_eq!(both.iso_curve(true, u).unwrap().domain(), narrow);
        assert_eq!(both.iso_curve(false, v).unwrap().domain(), narrow);
    }
}

#[derive(Default)]
struct AreaSum {
    value: f64,
    correction: f64,
}
impl AreaSum {
    fn add(&mut self, value: f64) {
        let adjusted = value - self.correction;
        let next = self.value + adjusted;
        self.correction = (next - self.value) - adjusted;
        self.value = next;
    }
}

/// Paired estimates from tensor Gauss-Legendre rules, evaluated separately
/// on every nonzero knot cell. The difference is a numerical error indicator,
/// not a certified bound. Refuse an answer if bounded refinement cannot resolve
/// it; in particular, do not quietly miss narrow rational boundary layers.
struct NurbsAreaIntegrator<'a> {
    surface: &'a NurbsSurface,
    stop: &'a dyn Fn() -> bool,
    remaining: usize,
    relative_tolerance: f64,
}
impl NurbsAreaIntegrator<'_> {
    const RULE_3: [(f64, f64); 3] = [
        (-0.7745966692414834, 5. / 9.),
        (0., 8. / 9.),
        (0.7745966692414834, 5. / 9.),
    ];
    const RULE_5: [(f64, f64); 5] = [
        (-0.906179845938664, 0.23692688505618908),
        (-0.5384693101056831, 0.47862867049936647),
        (0., 128. / 225.),
        (0.5384693101056831, 0.47862867049936647),
        (0.906179845938664, 0.23692688505618908),
    ];

    fn quadrature(&mut self, bounds: [[f64; 2]; 2], rule: &[(f64, f64)]) -> R<f64> {
        let [[ua, ub], [va, vb]] = bounds;
        let half_u = (ub - ua) / 2.;
        let half_v = (vb - va) / 2.;
        let mut area = AreaSum::default();
        for &(u, wu) in rule {
            let tu = half_u.mul_add(u + 1., ua);
            for &(v, wv) in rule {
                check_cancel(self.stop)?;
                if self.remaining == 0 {
                    return fail("曲面の面積積分が評価回数の上限までに収束しませんでした。");
                }
                self.remaining -= 1;
                let tv = half_v.mul_add(v + 1., va);
                if !(ua < tu && tu < ub && va < tv && tv < vb) {
                    return fail(
                        "曲面の面積積分が浮動小数点精度の上限に達し、収束を確認できません。",
                    );
                }
                let sample = self.surface.evaluate_native(tu, tv)?;
                // Apply the change of variables before the cross product. Tiny
                // knot intervals can have large native derivatives but ordinary
                // geometric area, which should not overflow an intermediate.
                let contribution =
                    norm(cross(mul(sample.du, half_u), mul(sample.dv, half_v))) * wu * wv;
                if !contribution.is_finite() {
                    return fail("曲面の面積積分が有限値に収束しませんでした。");
                }
                area.add(contribution);
            }
        }
        Ok(area.value)
    }

    fn cell(&mut self, bounds: [[f64; 2]; 2], depth: usize) -> R<f64> {
        let coarse = self.quadrature(bounds, &Self::RULE_3)?;
        let fine = self.quadrature(bounds, &Self::RULE_5)?;
        if (fine - coarse).abs() <= self.relative_tolerance * fine {
            return Ok(fine);
        }
        if depth == 12 {
            return fail("曲面の面積積分が細分化の上限までに収束しませんでした。");
        }
        let [[ua, ub], [va, vb]] = bounds;
        let um = ua + (ub - ua) / 2.;
        let vm = va + (vb - va) / 2.;
        if !(ua < um && um < ub && va < vm && vm < vb) {
            return fail("曲面の面積積分が浮動小数点精度の上限に達し、収束を確認できません。");
        }
        let mut area = AreaSum::default();
        for us in [[ua, um], [um, ub]] {
            for vs in [[va, vm], [vm, vb]] {
                area.add(self.cell([us, vs], depth + 1)?);
            }
        }
        Ok(area.value)
    }

    fn integrate(&mut self) -> R<f64> {
        let mut area = AreaSum::default();
        for i in self.surface.pu..self.surface.nu {
            let u = [self.surface.ku[i], self.surface.ku[i + 1]];
            if u[0] == u[1] {
                continue;
            }
            for j in self.surface.pv..self.surface.nv {
                check_cancel(self.stop)?;
                let v = [self.surface.kv[j], self.surface.kv[j + 1]];
                if v[0] != v[1] {
                    area.add(self.cell([u, v], 0)?);
                }
            }
        }
        Ok(area.value)
    }
}

/// Rectangular plane, including arbitrary non-collinear axes.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaneSurface {
    origin: Point3,
    u: Point3,
    v: Point3,
}
impl PlaneSurface {
    pub fn new(origin: Point3, u: Point3, v: Point3) -> R<Self> {
        if !finite(origin)
            || !finite(u)
            || !finite(v)
            || !finite(add(add(origin, u), v))
            || !finite(add(origin, u))
            || !finite(add(origin, v))
            || norm(u) < MIN_SIZE
            || norm(v) < MIN_SIZE
            || norm(cross(u, v)) <= norm(u) * norm(v) * 1e-12
        {
            return fail("平面の原点または方向が無効です。");
        }
        Ok(Self { origin, u, v })
    }
    pub fn xy(w: f64, d: f64) -> R<Self> {
        Self::new(
            [-size(w)? / 2., -size(d)? / 2., 0.],
            [w, 0., 0.],
            [0., d, 0.],
        )
    }
    pub fn evaluate(&self, u: f64, v: f64) -> R<Sample> {
        Sample {
            point: add(self.origin, add(mul(self.u, uv(u)?), mul(self.v, uv(v)?))),
            du: self.u,
            dv: self.v,
        }
        .checked()
    }
    pub fn area(&self) -> f64 {
        norm(cross(self.u, self.v))
    }
    /// Constrained least-squares solution for a planar parallelogram. An
    /// orthogonal frame avoids squaring the conditioning of skew plane axes.
    pub fn closest(&self, p: Point3) -> R<Point3> {
        self.closest_with_uv(p).map(|(point, _)| point)
    }
    fn closest_with_uv(&self, p: Point3) -> R<(Point3, [f64; 2])> {
        if !finite(p) {
            return fail("点の座標が無効です。");
        }
        let q = sub(p, self.origin);
        let normal = cross(self.u, self.v);
        let normal = mul(normal, 1. / norm(normal));
        let projected = sub(p, mul(normal, dot(q, normal)));
        let in_plane = sub(projected, self.origin);
        let u_length = norm(self.u);
        let e1 = mul(self.u, 1. / u_length);
        let e2 = cross(normal, e1);
        let e2 = mul(e2, 1. / norm(e2));
        let y = dot(in_plane, e2) / dot(self.v, e2);
        let x = dot(sub(in_plane, mul(self.v, y)), e1) / u_length;
        if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) {
            // Project in world coordinates instead of reconstructing from
            // ill-conditioned UV. An interior point on the plane stays put.
            return Ok((projected, [x, y]));
        }

        let on_segment = |origin: Point3, axis: Point3, uv: fn(f64) -> [f64; 2]| {
            let t = (dot(sub(projected, origin), axis) / dot(axis, axis)).clamp(0., 1.);
            (
                std::array::from_fn(|i| t.mul_add(axis[i], origin[i])),
                uv(t),
            )
        };
        let candidates = [
            on_segment(self.origin, self.u, |t| [t, 0.]),
            on_segment(self.origin, self.v, |t| [0., t]),
            on_segment(add(self.origin, self.u), self.v, |t| [1., t]),
            on_segment(add(self.origin, self.v), self.u, |t| [t, 1.]),
        ];
        let mut best = candidates[0];
        // The squared normal distance is common to all candidates. Excluding
        // it preserves small in-plane differences for distant query points.
        let residual = sub(best.0, projected);
        let mut distance = dot(residual, residual);
        for candidate in candidates.into_iter().skip(1) {
            let delta = sub(candidate.0, projected);
            let candidate_distance = dot(delta, delta);
            if candidate_distance < distance {
                best = candidate;
                distance = candidate_distance;
            }
        }
        Ok(best)
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Geometry {
    Plane(PlaneSurface),
    Nurbs(NurbsSurface),
    Frustum { r0: f64, r1: f64, h: f64 },
    Sphere { r: f64 },
    Torus { major: f64, minor: f64 },
}
/// Exact parameters of a surface, used by 「値として固定」 (`baked.rs`). Only the
/// constructors below can create a surface from it, so every value goes through the checks.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ExactSurface {
    Plane {
        origin: Point3,
        u: Point3,
        v: Point3,
    },
    Nurbs {
        nu: usize,
        nv: usize,
        pu: usize,
        pv: usize,
        ku: Vec<f64>,
        kv: Vec<f64>,
        points: Vec<Point3>,
        weights: Vec<f64>,
    },
    Frustum {
        r0: f64,
        r1: f64,
        h: f64,
    },
    Sphere {
        r: f64,
    },
    Torus {
        major: f64,
        minor: f64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Surface(Geometry);
impl Surface {
    /// The exact parameters of this surface. Periodic (closed-U) NURBS are refused.
    pub fn exact_form(&self) -> R<ExactSurface> {
        Ok(match &self.0 {
            Geometry::Plane(p) => ExactSurface::Plane {
                origin: p.origin,
                u: p.u,
                v: p.v,
            },
            Geometry::Nurbs(n) => {
                if n.closed_u {
                    return fail("周期的な NURBS 曲面は値として固定できません。");
                }
                ExactSurface::Nurbs {
                    nu: n.nu,
                    nv: n.nv,
                    pu: n.pu,
                    pv: n.pv,
                    ku: n.ku.clone(),
                    kv: n.kv.clone(),
                    points: n.points.clone(),
                    weights: n.weights.clone(),
                }
            }
            Geometry::Frustum { r0, r1, h } => ExactSurface::Frustum {
                r0: *r0,
                r1: *r1,
                h: *h,
            },
            Geometry::Sphere { r } => ExactSurface::Sphere { r: *r },
            Geometry::Torus { major, minor } => ExactSurface::Torus {
                major: *major,
                minor: *minor,
            },
        })
    }
    /// Rebuilds a surface from its exact parameters, with the usual validation.
    pub fn from_exact_form(form: ExactSurface) -> R<Self> {
        match form {
            ExactSurface::Plane { origin, u, v } => {
                Ok(Self::from_plane(PlaneSurface::new(origin, u, v)?))
            }
            ExactSurface::Nurbs {
                nu,
                nv,
                pu,
                pv,
                ku,
                kv,
                points,
                weights,
            } => Ok(Self::nurbs(NurbsSurface::new(
                nu, nv, pu, pv, ku, kv, points, weights,
            )?)),
            ExactSurface::Frustum { r0, r1, h } => Self::frustum(r0, r1, h),
            ExactSurface::Sphere { r } => Self::sphere(r),
            ExactSurface::Torus { major, minor } => Self::torus(major, minor),
        }
    }

    pub fn plane(w: f64, d: f64) -> R<Self> {
        Ok(Self(Geometry::Plane(PlaneSurface::xy(w, d)?)))
    }
    pub fn from_plane(p: PlaneSurface) -> Self {
        Self(Geometry::Plane(p))
    }
    pub fn nurbs(n: NurbsSurface) -> Self {
        Self(Geometry::Nurbs(n))
    }
    pub fn frustum(r0: f64, r1: f64, h: f64) -> R<Self> {
        Ok(Self(Geometry::Frustum {
            r0: size(r0)?,
            r1: size(r1)?,
            h: size(h)?,
        }))
    }
    pub fn sphere(r: f64) -> R<Self> {
        Ok(Self(Geometry::Sphere { r: size(r)? }))
    }
    pub fn torus(major: f64, minor: f64) -> R<Self> {
        size(major)?;
        size(minor)?;
        if major <= minor {
            return fail("大半径は小半径より大きくしてください。");
        }
        Ok(Self(Geometry::Torus { major, minor }))
    }
    pub fn name(&self) -> &'static str {
        match &self.0 {
            Geometry::Plane(_) => "Plane",
            Geometry::Nurbs(_) => "NURBS",
            Geometry::Frustum { .. } => "Cylinder / Frustum",
            Geometry::Sphere { .. } => "Sphere",
            Geometry::Torus { .. } => "Torus",
        }
    }
    pub fn domain(&self) -> [[f64; 2]; 2] {
        [[0., 1.], [0., 1.]]
    }
    fn periodic(&self) -> (bool, bool) {
        match &self.0 {
            Geometry::Frustum { .. } | Geometry::Sphere { .. } => (true, false),
            Geometry::Torus { .. } => (true, true),
            Geometry::Nurbs(n) => (n.closed_u, false),
            _ => (false, false),
        }
    }
    pub fn evaluate(&self, u: f64, v: f64) -> R<Sample> {
        let (u, v) = (uv(u)?, uv(v)?);
        let t = if u == 1. { 0. } else { TAU * u };
        let (s, c) = t.sin_cos();
        let sample = match &self.0 {
            Geometry::Plane(p) => return p.evaluate(u, v),
            Geometry::Nurbs(n) => return n.evaluate(u, v),
            Geometry::Frustum { r0, r1, h } => {
                let r = r0 + (r1 - r0) * v;
                Sample {
                    point: [r * c, r * s, h * v],
                    du: [-TAU * r * s, TAU * r * c, 0.],
                    dv: [(r1 - r0) * c, (r1 - r0) * s, *h],
                }
            }
            Geometry::Sphere { r } => {
                // cos(±π/2) is not exactly zero in binary64. At the exact
                // endpoints all longitudes are the same point with no U tangent.
                let (sl, cl) = match v {
                    0. => (-1., 0.),
                    1. => (1., 0.),
                    _ => (PI * (v - 0.5)).sin_cos(),
                };
                Sample {
                    point: [r * cl * c, r * cl * s, r * sl],
                    du: [-TAU * r * cl * s, TAU * r * cl * c, 0.],
                    dv: [-PI * r * sl * c, -PI * r * sl * s, PI * r * cl],
                }
            }
            Geometry::Torus { major, minor } => {
                let (sv, cv) = (if v == 1. { 0. } else { TAU * v }).sin_cos();
                let r = major + minor * cv;
                Sample {
                    point: [r * c, r * s, minor * sv],
                    du: [-TAU * r * s, TAU * r * c, 0.],
                    dv: [
                        -TAU * minor * sv * c,
                        -TAU * minor * sv * s,
                        TAU * minor * cv,
                    ],
                }
            }
        };
        sample.checked()
    }
    pub fn normal(&self, u: f64, v: f64) -> R<Point3> {
        let s = self.evaluate(u, v)?;
        if let Geometry::Sphere { r } = &self.0 {
            return Ok(if v == 0. || v == 1. {
                [0., 0., s.point[2] / r]
            } else {
                mul(s.point, 1. / r)
            });
        }
        s.normal()
    }
    /// Exact first and second derivatives with respect to normalized UV.
    pub fn derivatives2(&self, u: f64, v: f64, stop: &dyn Fn() -> bool) -> R<SurfaceJet2> {
        check_cancel(stop)?;
        let (u, v) = (uv(u)?, uv(v)?);
        if let Geometry::Nurbs(n) = &self.0 {
            return n.derivatives2(u, v, stop);
        }
        if matches!(&self.0, Geometry::Sphere { .. }) && (v == 0. || v == 1.) {
            return fail("球の極はUV特異点です。曲率は極から離れた点で評価してください。");
        }
        let first = self.evaluate(u, v)?;
        let (s, c) = (if u == 1. { 0. } else { TAU * u }).sin_cos();
        let (duu, duv, dvv) = match &self.0 {
            Geometry::Plane(_) => ([0.; 3], [0.; 3], [0.; 3]),
            Geometry::Frustum { r0, r1, .. } => {
                let r = r0 + (r1 - r0) * v;
                let dr = r1 - r0;
                (
                    [-TAU * TAU * r * c, -TAU * TAU * r * s, 0.],
                    [-TAU * dr * s, TAU * dr * c, 0.],
                    [0.; 3],
                )
            }
            Geometry::Sphere { r } => {
                let (sl, cl) = (PI * (v - 0.5)).sin_cos();
                (
                    [-TAU * TAU * r * cl * c, -TAU * TAU * r * cl * s, 0.],
                    [TAU * PI * r * sl * s, -TAU * PI * r * sl * c, 0.],
                    [
                        -PI * PI * r * cl * c,
                        -PI * PI * r * cl * s,
                        -PI * PI * r * sl,
                    ],
                )
            }
            Geometry::Torus { major, minor } => {
                let (sv, cv) = (if v == 1. { 0. } else { TAU * v }).sin_cos();
                let r = major + minor * cv;
                (
                    [-TAU * TAU * r * c, -TAU * TAU * r * s, 0.],
                    [TAU * TAU * minor * sv * s, -TAU * TAU * minor * sv * c, 0.],
                    [
                        -TAU * TAU * minor * cv * c,
                        -TAU * TAU * minor * cv * s,
                        -TAU * TAU * minor * sv,
                    ],
                )
            }
            Geometry::Nurbs(_) => unreachable!("NURBS derivatives delegated above"),
        };
        SurfaceJet2 {
            first,
            duu,
            duv,
            dvv,
        }
        .checked()
    }
    /// Signed curvatures use n=Su×Sv/|Su×Sv|. Gaussian is orientation independent.
    pub fn curvature(&self, u: f64, v: f64, stop: &dyn Fn() -> bool) -> R<Curvature> {
        let jet = self.derivatives2(u, v, stop)?;
        check_cancel(stop)?;
        jet.curvature()
    }
    pub fn closest_plane_point(&self, p: Point3) -> R<Point3> {
        match &self.0 {
            Geometry::Plane(plane) => plane.closest(p),
            _ => fail("最近点は現在、平面曲面だけに対応しています。"),
        }
    }
    /// Exact bounded closest-point UV for analytic planes only.
    pub(crate) fn closest_plane_uv(&self, p: Point3) -> R<Option<[f64; 2]>> {
        match &self.0 {
            Geometry::Plane(plane) => plane.closest_with_uv(p).map(|(_, uv)| Some(uv)),
            _ => Ok(None),
        }
    }
    /// Local stretch ratio in normalized UV coordinates.
    pub fn uv_condition(&self, u: f64, v: f64) -> R<f64> {
        if matches!(&self.0, Geometry::Sphere { .. }) && (v == 0. || v == 1.) {
            return fail("球の極はUV特異点です。極から離れたUVで評価してください。");
        }
        crate::surface_curvature::uv_condition(self.evaluate(u, v)?)
    }
    /// Exact projection on supported analytic surfaces, including boundary
    /// circles of a finite frustum. Ties use a deterministic representative.
    /// General NURBS projection is deliberately unsupported rather than
    /// returning a sampled point as if it were the global closest point.
    pub fn closest_point(&self, p: Point3) -> R<Point3> {
        if !finite(p) {
            return fail("点の座標が無効です。");
        }
        let rho = p[0].hypot(p[1]);
        let radial = if rho == 0. {
            [1., 0.]
        } else {
            [p[0] / rho, p[1] / rho]
        };
        match &self.0 {
            Geometry::Plane(plane) => plane.closest(p),
            Geometry::Sphere { r } => {
                let length = rho.hypot(p[2]);
                if length == 0. {
                    Ok([*r, 0., 0.])
                } else {
                    Ok(p.map(|x| (x / length) * r))
                }
            }
            Geometry::Frustum { r0, r1, h } => {
                // Rotational symmetry reduces the minimum to projection onto
                // the meridian segment in (radius, height) coordinates.
                let dr = r1 - r0;
                let length2 = dr.mul_add(dr, h * h);
                let t = dr.mul_add(rho - r0, h * p[2]) / length2;
                let t = t.clamp(0., 1.);
                let radius = dr.mul_add(t, *r0);
                Ok([radius * radial[0], radius * radial[1], h * t])
            }
            Geometry::Torus { major, minor } => {
                let x = rho - major;
                let length = x.hypot(p[2]);
                let (c, s) = if length == 0. {
                    (1., 0.)
                } else {
                    (x / length, p[2] / length)
                };
                let radius = minor.mul_add(c, *major);
                Ok([radius * radial[0], radius * radial[1], minor * s])
            }
            Geometry::Nurbs(_) => fail("一般 NURBS 曲面の大域最近点は未対応です。"),
        }
    }

    /// Swaps the U and V directions of a NURBS or planar surface: S(u, v) of the
    /// result equals the original S(v, u). Surfaces of revolution are refused.
    pub fn transposed(&self) -> R<Self> {
        match &self.0 {
            Geometry::Nurbs(n) => Ok(Self::nurbs(n.transposed()?)),
            Geometry::Plane(p) => Ok(Self::from_plane(PlaneSurface::new(p.origin, p.v, p.u)?)),
            _ => fail("転置できるのは NURBS と平面だけです。"),
        }
    }
    /// Refine an exact NURBS surface (or convert an exact plane first).
    /// Other analytic representations are not silently approximated.
    pub fn insert_nurbs_knot(&self, along_u: bool, t: f64, stop: &dyn Fn() -> bool) -> R<Self> {
        check_cancel(stop)?;
        let surface = match &self.0 {
            Geometry::Nurbs(n) => n.insert_knot(along_u, t, stop)?,
            Geometry::Plane(p) => NurbsSurface::bilinear(
                p.origin,
                add(p.origin, p.v),
                add(p.origin, p.u),
                add(add(p.origin, p.u), p.v),
            )?
            .insert_knot(along_u, t, stop)?,
            _ => return fail("ノット挿入には NURBS または平面曲面が必要です。"),
        };
        Ok(Self::nurbs(surface))
    }

    /// Analytic primitives have analytic area. NURBS integrates |Su x Sv| on
    /// every nonzero knot cell with adaptive Gauss-Legendre rules. `steps`
    /// (4..=128) controls the relative convergence target, 1e-3 / steps^2.
    /// Refinement is bounded by 12 levels and 262144 surface evaluations.
    /// This remains an estimate, not a certified geometric error bound.
    pub fn area(&self, steps: usize, stop: &dyn Fn() -> bool) -> R<f64> {
        check_cancel(stop)?;
        let area = match &self.0 {
            Geometry::Plane(p) => p.area(),
            Geometry::Frustum { r0, r1, h } => PI * (r0 + r1) * ((r1 - r0).powi(2) + h * h).sqrt(),
            Geometry::Sphere { r } => 4. * PI * r * r,
            Geometry::Torus { major, minor } => 4. * PI * PI * major * minor,
            Geometry::Nurbs(n) => {
                if !(4..=128).contains(&steps) {
                    return fail("面積積分の精度設定は4〜128です。");
                }
                NurbsAreaIntegrator {
                    surface: n,
                    stop,
                    remaining: 262_144,
                    relative_tolerance: 1e-3 / (steps * steps) as f64,
                }
                .integrate()?
            }
        };
        if area.is_finite() && area > 0. {
            Ok(area)
        } else {
            fail("曲面の面積を評価できません。")
        }
    }
    /// Explicit display/export approximation. Periodic directions share seam
    /// indices; sphere poles have a single vertex each, never zero-area pole fans.
    pub fn tessellate(&self, nu: usize, nv: usize, stop: &dyn Fn() -> bool) -> R<Mesh> {
        if !(4..=128).contains(&nu) || !(4..=128).contains(&nv) {
            return fail("曲面の分割数は4〜128です。");
        }
        check_cancel(stop)?;
        let (pu, pv) = self.periodic();
        if let Geometry::Sphere { r } = &self.0 {
            let mut m = Mesh {
                vertices: vec![[0., 0., -*r]],
                triangles: vec![],
            };
            for j in 1..nv {
                check_cancel(stop)?;
                for i in 0..nu {
                    m.vertices.push(
                        self.evaluate(i as f64 / nu as f64, j as f64 / nv as f64)?
                            .point,
                    );
                }
            }
            let top = m.vertices.len() as u32;
            m.vertices.push([0., 0., *r]);
            let idx = |i: usize, j: usize| 1 + ((j - 1) * nu + i % nu) as u32;
            for i in 0..nu {
                m.triangles.push([0, idx(i + 1, 1), idx(i, 1)]);
                for j in 1..nv - 1 {
                    let a = idx(i, j);
                    let b = idx(i + 1, j);
                    let c = idx(i + 1, j + 1);
                    let d = idx(i, j + 1);
                    m.triangles.extend([[a, b, c], [a, c, d]]);
                }
                m.triangles.push([idx(i, nv - 1), idx(i + 1, nv - 1), top]);
            }
            crate::engine::validate_mesh(&m, stop)?;
            return Ok(m);
        }
        // Mandatory knot lines preserve corners and derivative discontinuities.
        // Retain distinct knots, but omit a uniform sample extremely close to a knot
        // so roundoff cannot introduce an accidental near-zero display cell.
        let (mut us, mut vs) = match &self.0 {
            Geometry::Plane(_) => (vec![0., 1.], vec![0., 1.]),
            Geometry::Nurbs(n) => (
                adaptive::seed(nu, &n.ku, n.pu, n.nu),
                adaptive::seed(nv, &n.kv, n.pv, n.nv),
            ),
            _ => (adaptive::seed(nu, &[], 0, 0), adaptive::seed(nv, &[], 0, 0)),
        };
        let (nu, nv) = (us.len() - 1, vs.len() - 1);
        if pu {
            us.pop();
        }
        if pv {
            vs.pop();
        }
        let (uc, vc) = (us.len(), vs.len());
        let mut m = Mesh::default();
        for &v in &vs {
            check_cancel(stop)?;
            for &u in &us {
                m.vertices.push(self.evaluate(u, v)?.point);
            }
        }
        let idx = |i: usize, j: usize| ((j % vc) * uc + i % uc) as u32;
        for j in 0..nv {
            check_cancel(stop)?;
            for i in 0..nu {
                let a = idx(i, j);
                let b = idx(i + 1, j);
                let c = idx(i + 1, j + 1);
                let d = idx(i, j + 1);
                m.triangles.extend([[a, b, c], [a, c, d]]);
            }
        }
        crate::engine::validate_mesh(&m, stop)?;
        Ok(m)
    }
    /// Exact curve locus for supported analytic and tensor-product surfaces.
    /// Conic curves use rational NURBS parameterization, which differs from the
    /// surface's angular parameter; endpoints and locus, not angular speed, agree.
    pub fn iso_geometry(&self, constant_u: bool, t: f64) -> R<CurveGeometry> {
        uv(t)?;
        let line = |a, b| {
            Ok(CurveGeometry::nurbs(NurbsCurve::polyline(
                vec![a, b],
                false,
            )?))
        };
        let radial = |u: f64| {
            let (s, c) = (if u == 1. { 0. } else { TAU * u }).sin_cos();
            [c, s, 0.]
        };
        match &self.0 {
            Geometry::Nurbs(n) => n.iso_curve(constant_u, t),
            Geometry::Plane(p) => {
                if constant_u {
                    line(p.evaluate(t, 0.)?.point, p.evaluate(t, 1.)?.point)
                } else {
                    line(p.evaluate(0., t)?.point, p.evaluate(1., t)?.point)
                }
            }
            Geometry::Frustum { r0, r1, h } => {
                if constant_u {
                    line(self.evaluate(t, 0.)?.point, self.evaluate(t, 1.)?.point)
                } else {
                    CurveGeometry::arc(
                        [0., 0., h * t],
                        [r0 + (r1 - r0) * t, 0., 0.],
                        [0., r0 + (r1 - r0) * t, 0.],
                        0.,
                        TAU,
                    )
                }
            }
            Geometry::Sphere { r } => {
                if constant_u {
                    CurveGeometry::arc([0.; 3], mul(radial(t), *r), [0., 0., *r], -PI / 2., PI)
                } else {
                    if t == 0. || t == 1. {
                        return fail("球の極では等値曲線が一点に縮退します。");
                    }
                    let (s, c) = (PI * (t - 0.5)).sin_cos();
                    CurveGeometry::arc([0., 0., r * s], [r * c, 0., 0.], [0., r * c, 0.], 0., TAU)
                }
            }
            Geometry::Torus { major, minor } => {
                if constant_u {
                    let q = radial(t);
                    CurveGeometry::arc(mul(q, *major), mul(q, *minor), [0., 0., *minor], 0., TAU)
                } else {
                    let (s, c) = (if t == 1. { 0. } else { TAU * t }).sin_cos();
                    let r = major + minor * c;
                    CurveGeometry::arc([0., 0., minor * s], [r, 0., 0.], [0., r, 0.], 0., TAU)
                }
            }
        }
    }
    /// Returns exact geometry with an independently configurable display cache.
    pub fn iso_curve(
        &self,
        constant_u: bool,
        t: f64,
        steps: usize,
        stop: &dyn Fn() -> bool,
    ) -> R<Curve> {
        if !(4..=512).contains(&steps) {
            return fail("等値曲線の表示分割数は4〜512です。");
        }
        check_cancel(stop)?;
        let geometry = self.iso_geometry(constant_u, t)?;
        let points = geometry.preview(steps, stop)?;
        if points.windows(2).all(|p| norm(sub(p[0], p[1])) <= 1e-12) {
            return fail("特異点で等値曲線が一点に縮退します。");
        }
        Ok(Curve {
            closed: geometry.closed()?,
            points,
            geometry: Some(geometry),
        })
    }
    /// Approximate isocurve for the existing polyline Curve type.
    pub fn iso_polyline(
        &self,
        constant_u: bool,
        t: f64,
        steps: usize,
        stop: &dyn Fn() -> bool,
    ) -> R<Curve> {
        uv(t)?;
        if !(4..=512).contains(&steps) {
            return fail("等値曲線の分割数は4〜512です。");
        }
        let (pu, pv) = self.periodic();
        let closed = if constant_u { pv } else { pu };
        let mut points = Vec::new();
        for i in 0..(steps + usize::from(!closed)) {
            check_cancel(stop)?;
            let s = i as f64 / steps as f64;
            points.push(
                if constant_u {
                    self.evaluate(t, s)?
                } else {
                    self.evaluate(s, t)?
                }
                .point,
            );
        }
        if points.windows(2).all(|p| norm(sub(p[0], p[1])) <= 1e-12) {
            return fail("特異点で等値曲線が一点に縮退します。");
        }
        Ok(Curve {
            points,
            closed,
            geometry: None,
        })
    }
    fn weight(&self) -> usize {
        match &self.0 {
            Geometry::Nurbs(n) => n.points.len() * 4 + n.ku.len() + n.kv.len(),
            _ => 16,
        }
    }
}

/// Worker-produced preview is deliberately separate from the mathematical geometry.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceValue {
    geometry: Surface,
    preview: Arc<Mesh>,
}
impl SurfaceValue {
    pub fn new(geometry: Surface, stop: &dyn Fn() -> bool) -> R<Self> {
        let preview = Arc::new(geometry.tessellate(24, 24, stop)?);
        Ok(Self { geometry, preview })
    }
    pub fn geometry(&self) -> &Surface {
        &self.geometry
    }
    pub fn preview(&self) -> &Arc<Mesh> {
        &self.preview
    }
    pub fn weight(&self) -> usize {
        self.geometry.weight() + self.preview.vertices.len() + 3 * self.preview.triangles.len()
    }
}

/// Indexed topology. Edges are exact straight segments between shared vertices.
/// A face has an oriented rectangular UV trim and four directed shared edges.
/// This milestone does NOT expose arbitrary unchecked trim construction.
#[derive(Clone, Debug, PartialEq)]
pub struct Vertex {
    pub position: Point3,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub vertices: [usize; 2],
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeUse {
    pub edge: usize,
    pub reversed: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct TrimmedSurface {
    pub support: PlaneSurface,
    pub uv_loop: [[f64; 2]; 4],
}
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub surface: TrimmedSurface,
    pub boundary: [EdgeUse; 4],
    pub vertices: [usize; 4],
}
#[derive(Clone, Debug, PartialEq)]
pub struct Shell {
    faces: Vec<Face>,
}
impl Shell {
    pub fn faces(&self) -> &[Face] {
        &self.faces
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Brep {
    vertices: Vec<Vertex>,
    edges: Vec<Edge>,
    shell: Shell,
}
impl Brep {
    pub fn vertices(&self) -> &[Vertex] {
        &self.vertices
    }
    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }
    pub fn shell(&self) -> &Shell {
        &self.shell
    }
    /// Structural checks plus support/trim endpoint agreement and outward orientation.
    /// This validates the restricted box, not general self-intersections.
    fn validate_box(&self, center: Point3) -> R<()> {
        if self.vertices.len() != 8 || self.edges.len() != 12 || self.shell.faces.len() != 6 {
            return fail("箱のトポロジー数が無効です。");
        }
        let mut incidence = vec![(0u32, 0i32); self.edges.len()];
        for f in &self.shell.faces {
            for i in 0..4 {
                let e = f.boundary[i];
                let edge = self.edges.get(e.edge).ok_or("稜線参照が無効です。")?;
                let expected = if e.reversed {
                    [edge.vertices[1], edge.vertices[0]]
                } else {
                    edge.vertices
                };
                if expected != [f.vertices[i], f.vertices[(i + 1) % 4]] {
                    return fail("面境界が閉じていません。");
                }
                let vert = self
                    .vertices
                    .get(f.vertices[i])
                    .ok_or("頂点参照が無効です。")?
                    .position;
                let [u, v] = f.surface.uv_loop[i];
                if norm(sub(f.surface.support.evaluate(u, v)?.point, vert)) > 1e-6 {
                    return fail("曲面トリムと稜線端点が一致しません。");
                }
                incidence[e.edge].0 += 1;
                incidence[e.edge].1 += if e.reversed { -1 } else { 1 };
            }
            let s = f.surface.support.evaluate(0.5, 0.5)?;
            if dot(s.normal()?, sub(s.point, center)) <= 0. {
                return fail("面の向きが外向きではありません。");
            }
        }
        if incidence.iter().any(|&(count, sum)| count != 2 || sum != 0) {
            return fail("稜線が二つの逆向き面で共有されていません。");
        }
        Ok(())
    }
}
/// Only positive-size, axis-aligned closed boxes are supported; no public unchecked
/// constructor. The AABB is the exact geometric domain, not a mesh bounding guess.
#[derive(Clone, Debug, PartialEq)]
pub struct ClosedSolid {
    brep: Brep,
    min: Point3,
    max: Point3,
    preview: Arc<Mesh>,
}
impl ClosedSolid {
    pub fn centered_box(w: f64, d: f64, h: f64) -> R<Self> {
        Self::box_bounds(
            [-size(w)? / 2., -size(d)? / 2., 0.],
            [w / 2., d / 2., size(h)?],
        )
    }
    pub fn box_bounds(min: Point3, max: Point3) -> R<Self> {
        if !finite(min) || !finite(max) {
            return fail("箱の座標が無効です。");
        }
        for i in 0..3 {
            size(max[i] - min[i])?;
        }
        let [x, y, z] = min;
        let [a, b, c] = max;
        let positions = [
            [x, y, z],
            [a, y, z],
            [a, b, z],
            [x, b, z],
            [x, y, c],
            [a, y, c],
            [a, b, c],
            [x, b, c],
        ];
        let loops = [
            [0, 3, 2, 1],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [1, 2, 6, 5],
            [2, 3, 7, 6],
            [3, 0, 4, 7],
        ];
        let mut edges = Vec::<Edge>::new();
        let mut index = BTreeMap::new();
        let mut faces = Vec::new();
        let mut triangles = Vec::new();
        for vs in loops {
            let mut boundary = [EdgeUse {
                edge: 0,
                reversed: false,
            }; 4];
            for i in 0..4 {
                let a = vs[i];
                let b = vs[(i + 1) % 4];
                let key = (a.min(b), a.max(b));
                let edge = *index.entry(key).or_insert_with(|| {
                    let id = edges.len();
                    edges.push(Edge {
                        vertices: [key.0, key.1],
                    });
                    id
                });
                boundary[i] = EdgeUse {
                    edge,
                    reversed: a > b,
                };
            }
            let support = PlaneSurface::new(
                positions[vs[0]],
                sub(positions[vs[1]], positions[vs[0]]),
                sub(positions[vs[3]], positions[vs[0]]),
            )?;
            faces.push(Face {
                surface: TrimmedSurface {
                    support,
                    uv_loop: [[0., 0.], [1., 0.], [1., 1.], [0., 1.]],
                },
                boundary,
                vertices: vs,
            });
            triangles.extend([
                [vs[0] as u32, vs[1] as u32, vs[2] as u32],
                [vs[0] as u32, vs[2] as u32, vs[3] as u32],
            ]);
        }
        let brep = Brep {
            vertices: positions
                .into_iter()
                .map(|position| Vertex { position })
                .collect(),
            edges,
            shell: Shell { faces },
        };
        brep.validate_box(mul(add(min, max), 0.5))?;
        let mesh = Mesh {
            vertices: positions.to_vec(),
            triangles,
        };
        crate::engine::validate_mesh(&mesh, &|| false)?;
        Ok(Self {
            brep,
            min,
            max,
            preview: Arc::new(mesh),
        })
    }
    pub fn brep(&self) -> &Brep {
        &self.brep
    }
    pub fn preview(&self) -> &Arc<Mesh> {
        &self.preview
    }
    pub fn volume(&self) -> f64 {
        let [x, y, z] = sub(self.max, self.min);
        x * y * z
    }
    pub fn area(&self) -> f64 {
        let [x, y, z] = sub(self.max, self.min);
        2. * (x * y + y * z + z * x)
    }
    pub fn weight(&self) -> usize {
        128 + self.preview.vertices.len() + 3 * self.preview.triangles.len()
    }
    /// Only positive-volume intersections between these exact axis-aligned boxes.
    pub fn intersection(&self, other: &Self) -> R<Self> {
        let lo = std::array::from_fn(|i| self.min[i].max(other.min[i]));
        let hi = std::array::from_fn(|i| self.max[i].min(other.max[i]));
        if (0..3).any(|i| hi[i] - lo[i] < MIN_SIZE) {
            return fail("体積のある交差がないか、許容最小寸法を下回っています。");
        }
        Self::box_bounds(lo, hi)
    }
    fn contains(&self, other: &Self) -> bool {
        (0..3).all(|i| self.min[i] <= other.min[i] && self.max[i] >= other.max[i])
    }
    /// The union is supported only when it is itself one rectangular box.
    pub fn union_box(&self, other: &Self) -> R<Self> {
        if self.contains(other) {
            return Ok(self.clone());
        }
        if other.contains(self) {
            return Ok(other.clone());
        }
        for axis in 0..3 {
            if (0..3)
                .filter(|i| *i != axis)
                .all(|i| self.min[i] == other.min[i] && self.max[i] == other.max[i])
                && self.max[axis] >= other.min[axis]
                && other.max[axis] >= self.min[axis]
            {
                let lo = std::array::from_fn(|i| self.min[i].min(other.min[i]));
                let hi = std::array::from_fn(|i| self.max[i].max(other.max[i]));
                return Self::box_bounds(lo, hi);
            }
        }
        fail("結合結果が単一の直方体になる場合のみ対応しています。")
    }
    /// Difference is supported only for a single surviving rectangular slab,
    /// including unchanged disjoint input. Cavities and multiple pieces fail.
    pub fn difference_box(&self, other: &Self) -> R<Self> {
        if (0..3).any(|i| self.max[i] <= other.min[i] || other.max[i] <= self.min[i]) {
            return Ok(self.clone());
        }
        for axis in 0..3 {
            if !(0..3)
                .filter(|i| *i != axis)
                .all(|i| other.min[i] <= self.min[i] && other.max[i] >= self.max[i])
            {
                continue;
            }
            let (mut lo, mut hi) = (self.min, self.max);
            if other.min[axis] <= lo[axis] && other.max[axis] < hi[axis] {
                lo[axis] = other.max[axis];
                return Self::box_bounds(lo, hi);
            }
            if other.max[axis] >= hi[axis] && other.min[axis] > lo[axis] {
                hi[axis] = other.min[axis];
                return Self::box_bounds(lo, hi);
            }
        }
        fail("差が単一の直方体となる場合のみ対応しています。空・穴・分離形状は未対応です。")
    }
    /// Parallel offset of each of the six supporting planes.
    pub fn offset_box(&self, d: f64) -> R<Self> {
        if !d.is_finite() || d.abs() > MAX_SIZE {
            return fail("オフセット距離が無効です。");
        }
        Self::box_bounds(self.min.map(|x| x - d), self.max.map(|x| x + d))
    }
    pub fn translated(&self, delta: Point3) -> R<Self> {
        if !finite(delta) {
            return fail("移動ベクトルが無効です。");
        }
        Self::box_bounds(add(self.min, delta), add(self.max, delta))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sphere_collapses_every_longitude_at_an_exact_pole() {
        for r in [0.0013, 1000., MAX_SIZE] {
            let sphere = Surface::sphere(r).unwrap();
            for (v, z) in [(0., -1.), (1., 1.)] {
                for u in [0., 0.13, 0.25, 0.5, 0.75, 1.] {
                    let sample = sphere.evaluate(u, v).unwrap();
                    assert_eq!(sample.point, [0., 0., z * r]);
                    assert_eq!(sample.du, [0.; 3]);
                    assert_eq!(sample.dv[2], 0.);
                    assert!((norm(sample.dv) - PI * r).abs() <= r * 1e-14);
                    assert_eq!(sphere.normal(u, v).unwrap(), [0., 0., z]);
                    assert!(sample.normal().is_err(), "the raw UV basis is singular");
                    assert!(sphere.uv_condition(u, v).is_err());
                    assert!(sphere.derivatives2(u, v, &|| false).is_err());
                }
                let meridian = sphere.evaluate(0., v).unwrap().dv;
                assert_eq!(meridian, [-z * PI * r, 0., 0.]);
            }
            for v in [1e-8, 1. - 1e-8] {
                let sample = sphere.evaluate(0., v).unwrap();
                assert!(sample.point[0] > 0. && sample.du[1] > 0.);
            }
            assert!(sphere.evaluate(0.5, -1e-8).is_err());
        }
    }

    #[test]
    fn sample_grid_has_two_poles_and_three_equatorial_points() {
        let s = Surface::sphere(1000.).unwrap();
        let mut points = vec![];
        for u in [0., 1. / 3., 2. / 3., 1.] {
            for v in [0., 0.5, 1.] {
                let p = s.evaluate(u, v).unwrap().point;
                if !points.contains(&p) {
                    points.push(p);
                }
            }
        }
        assert_eq!(points.len(), 5);
        assert!(points.contains(&[0., 0., -1000.]) && points.contains(&[0., 0., 1000.]));
    }
    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-8 * (1. + b.abs()), "{a} vs {b}");
    }
    fn xyz(a: Point3, b: Point3) {
        for i in 0..3 {
            near(a[i], b[i]);
        }
    }
    #[test]
    fn bilinear_nonunit_knots_derivatives() {
        let n = NurbsSurface::new(
            2,
            2,
            1,
            1,
            vec![2., 2., 5., 5.],
            vec![-3., -3., 7., 7.],
            vec![[0., 0., 0.], [0., 3., 0.], [2., 0., 0.], [2., 3., 0.]],
            vec![1.; 4],
        )
        .unwrap();
        for (u, v) in [(0., 0.), (0.2, 0.7), (1., 1.)] {
            let s = n.evaluate(u, v).unwrap();
            xyz(s.point, [2. * u, 3. * v, 0.]);
            xyz(s.du, [2., 0., 0.]);
            xyz(s.dv, [0., 3., 0.]);
            xyz(s.normal().unwrap(), [0., 0., 1.]);
        }
        near(Surface::nurbs(n).area(8, &|| false).unwrap(), 6.);
    }
    #[test]
    fn rational_quarter_cylinder() {
        let k = 2f64.sqrt() / 2.;
        let n = NurbsSurface::new(
            3,
            2,
            2,
            1,
            vec![0., 0., 0., 1., 1., 1.],
            vec![0., 0., 1., 1.],
            vec![
                [1., 0., 0.],
                [1., 0., 2.],
                [1., 1., 0.],
                [1., 1., 2.],
                [0., 1., 0.],
                [0., 1., 2.],
            ],
            vec![1., 1., k, k, 1., 1.],
        )
        .unwrap();
        let s = n.evaluate(0.5, 0.25).unwrap();
        xyz(s.point, [k, k, 0.5]);
        xyz(s.normal().unwrap(), [k, k, 0.]);
        xyz(s.dv, [0., 0., 2.]);
        for i in 0..=20 {
            let p = n.evaluate(i as f64 / 20., 0.4).unwrap().point;
            near(p[0] * p[0] + p[1] * p[1], 1.);
        }
    }
    #[test]
    fn multi_span_endpoint_and_internal_knot() {
        let n = NurbsSurface::new(
            4,
            2,
            2,
            1,
            vec![0., 0., 0., 0.5, 1., 1., 1.],
            vec![0., 0., 1., 1.],
            (0..4)
                .flat_map(|i| [[i as f64, 0., 0.], [i as f64, 2., 0.]])
                .collect(),
            vec![1.; 8],
        )
        .unwrap();
        xyz(n.evaluate(0., 0.).unwrap().point, [0., 0., 0.]);
        xyz(n.evaluate(1., 1.).unwrap().point, [3., 2., 0.]);
        xyz(n.evaluate(0.5, 0.5).unwrap().point, [1.5, 1., 0.]);
        xyz(n.evaluate(0.5, 0.5).unwrap().du, [2., 0., 0.]);
    }
    #[test]
    fn invalid_input_and_cancellation() {
        assert!(
            NurbsSurface::new(
                2,
                2,
                1,
                1,
                vec![0., 0., 1., 1.],
                vec![0., 0., 1., 1.],
                vec![[0.; 3]; 4],
                vec![0.; 4]
            )
            .is_err()
        );
        assert!(Surface::torus(1., 1.).is_err());
        assert!(Surface::sphere(f64::NAN).is_err());
        let s = Surface::plane(2., 3.).unwrap();
        assert!(s.evaluate(-0.1, 0.).is_err());
        assert!(s.tessellate(129, 4, &|| false).is_err());
        assert!(s.tessellate(4, 4, &|| true).is_err());
    }
    #[test]
    fn analytic_areas_normals_and_closest() {
        let c = Surface::frustum(2., 2., 3.).unwrap();
        near(c.area(8, &|| false).unwrap(), 12. * PI);
        xyz(c.normal(0., 0.5).unwrap(), [1., 0., 0.]);
        near(
            Surface::frustum(2., 1., 3.)
                .unwrap()
                .area(8, &|| false)
                .unwrap(),
            3. * PI * 10f64.sqrt(),
        );
        let s = Surface::sphere(2.).unwrap();
        near(s.area(8, &|| false).unwrap(), 16. * PI);
        xyz(s.normal(0.3, 0.).unwrap(), [0., 0., -1.]);
        let t = Surface::torus(5., 2.).unwrap();
        near(t.area(8, &|| false).unwrap(), 40. * PI * PI);
        xyz(t.normal(0., 0.).unwrap(), [1., 0., 0.]);
        let plane = Surface::plane(2., 4.).unwrap();
        xyz(
            plane.closest_plane_point([3., 1., 9.]).unwrap(),
            [1., 1., 0.],
        );
        assert!(s.closest_plane_point([0.; 3]).is_err());
    }
    #[test]
    fn sphere_and_torus_meshes_closed_oriented() {
        for s in [
            Surface::sphere(2.).unwrap(),
            Surface::torus(5., 1.).unwrap(),
        ] {
            let m = s.tessellate(24, 16, &|| false).unwrap();
            let mut e = BTreeMap::<(u32, u32), (usize, i32)>::new();
            let mut volume = 0.;
            for [a, b, c] in m.triangles {
                for (i, j) in [(a, b), (b, c), (c, a)] {
                    let v = e.entry((i.min(j), i.max(j))).or_default();
                    v.0 += 1;
                    v.1 += if i < j { 1 } else { -1 };
                }
                volume += dot(
                    m.vertices[a as usize],
                    cross(m.vertices[b as usize], m.vertices[c as usize]),
                ) / 6.;
            }
            assert!(e.values().all(|&v| v == (2, 0)));
            assert!(volume > 0.);
        }
    }
    #[test]
    fn exact_revolved_profile_and_ruled_sections() {
        let s = Surface::nurbs(NurbsSurface::vase(2., 6., 4., 8.).unwrap());
        for i in 0..=32 {
            let p = s.evaluate(i as f64 / 32., 0.5).unwrap().point;
            near((p[0] * p[0] + p[1] * p[1]).sqrt(), 4.5);
            near(p[2], 4.);
        }
        xyz(
            s.evaluate(0., 0.5).unwrap().point,
            s.evaluate(1., 0.5).unwrap().point,
        );
        let a = Curve {
            points: vec![[0., 0., 0.], [2., 0., 0.]],
            closed: false,
            geometry: None,
        };
        let b = Curve {
            points: vec![[0., 0., 4.], [2., 0., 4.]],
            closed: false,
            geometry: None,
        };
        let s = Surface::nurbs(NurbsSurface::ruled(&a, &b, false).unwrap());
        xyz(s.evaluate(0.25, 0.5).unwrap().point, [0.5, 0., 2.]);
        near(s.area(8, &|| false).unwrap(), 8.);
    }
    #[test]
    fn box_restricted_booleans_and_offset() {
        let a = ClosedSolid::centered_box(4., 6., 8.).unwrap();
        let b = a.translated([2., 0., 0.]).unwrap();
        near(a.union_box(&b).unwrap().volume(), 288.);
        near(a.difference_box(&b).unwrap().volume(), 96.);
        near(a.offset_box(1.).unwrap().volume(), 480.);
        assert!(a.union_box(&a.translated([1., 1., 0.]).unwrap()).is_err());
        assert!(a.difference_box(&a).is_err());
        assert!(a.offset_box(-2.).is_err());
    }
    #[test]
    fn closed_box_topology_volume_and_intersection() {
        let a = ClosedSolid::centered_box(4., 6., 8.).unwrap();
        assert_eq!(
            (
                a.brep.vertices.len(),
                a.brep.edges.len(),
                a.brep.shell.faces.len()
            ),
            (8, 12, 6)
        );
        near(a.volume(), 192.);
        near(a.area(), 208.);
        let b = a.translated([2., 0., 0.]).unwrap();
        near(a.intersection(&b).unwrap().volume(), 96.);
        assert!(
            a.intersection(&a.translated([4., 0., 0.]).unwrap())
                .is_err()
        );
        assert!(ClosedSolid::centered_box(0., 1., 1.).is_err());
        let mut volume = 0.;
        for &[i, j, k] in &a.preview.triangles {
            volume += dot(
                a.preview.vertices[i as usize],
                cross(
                    a.preview.vertices[j as usize],
                    a.preview.vertices[k as usize],
                ),
            ) / 6.;
        }
        near(volume, a.volume());
    }
}

#[cfg(test)]
mod basis_scratch_tests {
    use super::*;

    fn heap_basis(k: &[f64], n: usize, p: usize, t: f64) -> (Vec<f64>, Vec<f64>) {
        let mut b = vec![0.; k.len() - 1];
        let span = knot_span(k, n, p, t);
        b[span] = 1.;
        let mut lower = Vec::new();
        for d in 1..=p {
            if d == p {
                lower = b.clone();
            }
            let mut next = vec![0.; b.len() - 1];
            // From the degree-zero seed at span, each recurrence can extend its
            // support one index to the left. Other full-vector entries stay zero.
            for i in span - d..=span {
                let l = k[i + d] - k[i];
                let r = k[i + d + 1] - k[i + 1];
                if l > 0. {
                    next[i] += (t - k[i]) * b[i] / l;
                }
                if r > 0. {
                    next[i] += (k[i + d + 1] - t) * b[i + 1] / r;
                }
            }
            b = next;
        }
        let mut d = vec![0.; n];
        for i in span - p..=span {
            let l = k[i + p] - k[i];
            let r = k[i + p + 1] - k[i + 1];
            let a = if l > 0. { p as f64 * lower[i] / l } else { 0. };
            let z = if r > 0. {
                p as f64 * lower[i + 1] / r
            } else {
                0.
            };
            d[i] = a - z;
        }
        (b, d)
    }

    fn heap_basis_second(k: &[f64], n: usize, p: usize, t: f64) -> [Vec<f64>; 3] {
        let mut b = vec![0.; k.len() - 1];
        let span = knot_span(k, n, p, t);
        b[span] = 1.;
        let mut d = vec![0.; b.len()];
        let mut dd = d.clone();
        for degree in 1..=p {
            let mut next = vec![0.; b.len() - 1];
            let mut nd = next.clone();
            let mut ndd = next.clone();
            // Values and both derivatives share this support. Keep endpoint terms
            // even when their basis value alone is zero.
            for i in span - degree..=span {
                let l = k[i + degree] - k[i];
                let r = k[i + degree + 1] - k[i + 1];
                if l > 0. {
                    next[i] += (t - k[i]) * b[i] / l;
                    nd[i] += degree as f64 * b[i] / l;
                    ndd[i] += degree as f64 * d[i] / l;
                }
                if r > 0. {
                    next[i] += (k[i + degree + 1] - t) * b[i + 1] / r;
                    nd[i] -= degree as f64 * b[i + 1] / r;
                    ndd[i] -= degree as f64 * d[i + 1] / r;
                }
            }
            b = next;
            d = nd;
            dd = ndd;
        }
        [b, d, dd]
    }

    #[test]
    fn stack_basis_matches_previous_heap_recurrences() {
        for p in 1..=MAX_DEGREE {
            for n in [p + 1, MAX_CONTROL] {
                let mut k = vec![0.; p + 1];
                for i in 1..n - p {
                    k.push(i.div_ceil(2) as f64 / ((n - p - 1).div_ceil(2) + 1) as f64);
                }
                // For degree one, interior knots must be simple.
                if p == 1 {
                    for (i, knot) in k[p + 1..].iter_mut().enumerate() {
                        *knot = (i + 1) as f64 / (n - p) as f64;
                    }
                }
                k.extend(std::iter::repeat_n(1., p + 1));
                check_knots(n, p, &k).unwrap();
                let mut ts: Vec<f64> = (0..=128).map(|i| i as f64 / 128.).collect();
                ts.extend_from_slice(&k[p..=n]);
                for t in ts {
                    let span = knot_span(&k, n, p, t);
                    let (b, d) = basis(&k, p, t, span);
                    let (rb, rd) = heap_basis(&k, n, p, t);
                    assert_eq!(&b[..n], rb.as_slice(), "p={p} n={n} t={t}");
                    assert_eq!(&d[..n], rd.as_slice(), "p={p} n={n} t={t}");
                    for (actual, expected) in basis_second(&k, p, t, span)
                        .iter()
                        .zip(heap_basis_second(&k, n, p, t))
                    {
                        assert_eq!(&actual[..n], expected.as_slice(), "p={p} n={n} t={t}");
                    }
                }
            }
        }
    }
}
