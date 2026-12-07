//! Opt-in quadrature of caller-validated, oriented curved UV regions.
//! Unlike polygonal scan conversion, this integrates the original rational
//! Bezier spans via a signed radial fan. Each region must fit in one native
//! surface knot rectangle. It does not extract trims or validate B-rep topology.

use crate::Vec3;
use crate::bspline::{HPoint, MAX_SPLINE_DEGREE, NurbsSurface, SplineError, SplineResult, bezier_point};
use crate::mass_quadrature::surface_partials;

const X3: [f64; 3] = [-0.7745966692414834, 0.0, 0.7745966692414834];
const W3: [f64; 3] = [5.0 / 9.0, 8.0 / 9.0, 5.0 / 9.0];
const X5: [f64; 5] = [-0.906179845938664, -0.5384693101056831, 0.0, 0.5384693101056831, 0.906179845938664];
const W5: [f64; 5] = [0.2369268850561891, 0.4786286704993665, 0.5688888888888889, 0.4786286704993665, 0.2369268850561891];
const N: usize = 12;
const MAX_SEGMENTS: usize = 256;
const MAX_SAMPLES: usize = 2_000_000;
// Very ill-conditioned weight ratios require a different convergence strategy.
const MIN_WEIGHT_RATIO: f64 = 1e-4;
type Values = [f64; N];
type Rect = [[f64; 2]; 2];

fn invalid(s: &str) -> SplineError {
    SplineError::Invalid(s.into())
}
fn unsupported(s: &str) -> SplineError {
    SplineError::Unsupported(s.into())
}
fn limit(s: &str) -> SplineError {
    SplineError::TooLarge(s.into())
}

/// One rational Bezier span, in traversal order. Controls are Cartesian
/// [u, v, weight], NOT weighted coordinates. Positive weights, degree 1..=7.
#[derive(Clone, Debug)]
pub struct UvBezier {
    pub control: Vec<[f64; 3]>,
}

/// Role is explicit, independent of input traversal direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopRole {
    Outer,
    Hole,
}

/// The caller must have validated simple, closed, mutually nonintersecting
/// loops, disjoint filled islands, and hole containment (including nesting).
/// Consecutive span endpoints must match exactly in the stored UV chart.
#[derive(Clone, Debug)]
pub struct CurvedLoop {
    pub role: LoopRole,
    pub spans: Vec<UvBezier>,
}

/// All error tests use normalized coordinates, not model units. Relative
/// tolerance is also checked against the FINAL signed sum, not just local cells.
#[derive(Clone, Copy, Debug)]
pub struct CurvedMassOptions {
    pub absolute_tol: f64,
    pub relative_tol: f64,
    pub max_samples: usize,
    pub max_depth: u8,
}
impl Default for CurvedMassOptions {
    fn default() -> Self {
        Self { absolute_tol: 1e-10, relative_tol: 1e-9, max_samples: MAX_SAMPLES, max_depth: 20 }
    }
}

/// Face moments relative to a common reference for the whole closed shell.
/// Volume terms are oriented contributions, NOT the volume of an open face.
#[derive(Clone, Copy, Debug)]
pub struct CurvedMass {
    pub area: f64,
    pub area_centroid: Vec3,
    pub area_moment: Vec3,
    pub oriented_area: Vec3,
    pub signed_volume_contribution: f64,
    pub volume_moment: Vec3,
    pub reference: Vec3,
    pub length_scale: f64,
    /// Area; area moment xyz; volume; volume moment xyz; oriented area xyz;
    /// signed UV area. Paired-rule differences plus roundoff indicators,
    /// not a rigorous error bound. First 11 use the stated length scale;
    /// the last uses the normalized UV bounding rectangle.
    pub normalized_error: [f64; 12],
    /// Number of quadrature sample slots (including zero Jacobian samples).
    pub samples: usize,
}

#[derive(Default)]
struct Sum {
    value: Values,
    correction: Values,
}
impl Sum {
    fn add(&mut self, values: Values) {
        for ((s, c), x) in self.value.iter_mut().zip(&mut self.correction).zip(values) {
            let next = *s + x;
            *c += if s.abs() >= x.abs() { (*s - next) + x } else { (x - next) + *s };
            *s = next;
        }
    }
    fn finish(self) -> Values {
        std::array::from_fn(|i| self.value[i] + self.correction[i])
    }
}

fn check_options(o: CurvedMassOptions) -> SplineResult<()> {
    if !(o.absolute_tol.is_finite()
        && o.absolute_tol > 0.0
        && o.relative_tol.is_finite()
        && (0.0..=1.0).contains(&o.relative_tol)
        && (34..=MAX_SAMPLES).contains(&o.max_samples)
        && o.max_depth <= 20)
    {
        return Err(invalid("invalid curved mass quadrature options"));
    }
    Ok(())
}

fn chart(surface: &NurbsSurface, loops: &[CurvedLoop], stop: &dyn Fn() -> bool) -> SplineResult<Rect> {
    let mut bounds = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
    let mut count = 0usize;
    let mut outer = false;
    for lp in loops {
        if stop() {
            return Err(invalid("curved mass quadrature cancelled"));
        }
        outer |= lp.role == LoopRole::Outer;
        count = count.checked_add(lp.spans.len()).filter(|n| *n <= MAX_SEGMENTS).ok_or_else(|| limit("too many curved trim spans"))?;
        if lp.spans.is_empty() {
            return Err(invalid("empty trim loop"));
        }
        for (i, edge) in lp.spans.iter().enumerate() {
            if !(2..=MAX_SPLINE_DEGREE + 1).contains(&edge.control.len())
                || edge.control.iter().any(|p| !p.iter().all(|x| x.is_finite()) || p[2] <= 0.0)
            {
                return Err(invalid("invalid rational UV Bezier controls"));
            }
            let start = &edge.control[0][..2];
            let previous = &lp.spans[(i + lp.spans.len() - 1) % lp.spans.len()].control;
            if previous.last().is_none_or(|p| &p[..2] != start) {
                return Err(invalid("UV trim loop is not exactly closed"));
            }
            for p in &edge.control {
                for (d, range) in bounds.iter_mut().enumerate() {
                    range[0] = range[0].min(p[d]);
                    range[1] = range[1].max(p[d]);
                }
            }
        }
    }
    if !outer || count == 0 {
        return Err(invalid("trim region requires an outer loop"));
    }
    for (d, &[a, b]) in bounds.iter().enumerate() {
        let [lo, hi] = surface.domain()[d];
        let width = b - a;
        let mid = a + 0.5 * width;
        if !(lo <= a && b <= hi && width.is_finite() && a < mid && mid < b) {
            return Err(unsupported("trim outside domain or collapsed UV chart; split periodic seams before integration"));
        }
        // The signed fan lies within the positive-weight control hull. Requiring
        // the whole hull to fit one span excludes unseen knot discontinuities.
        if !surface.knots()[d].windows(2).any(|k| k[0] <= a && b <= k[1]) {
            return Err(unsupported("split the curved trim at internal surface knots first"));
        }
    }
    Ok(bounds)
}

fn normalize_surface(s: &NurbsSurface, reference: Vec3, stop: &dyn Fn() -> bool) -> SplineResult<(NurbsSurface, f64)> {
    if !reference.is_finite() {
        return Err(invalid("nonfinite moment reference"));
    }
    let max_w = s.homogeneous().iter().map(|h| h.w).fold(0.0_f64, f64::max);
    // Prefer the translation-local fused numerator for nearby controls. If it
    // overflows solely because of the homogeneous weight scale, divide first.
    // The original Cartesian control and local displacement can both be finite
    // even when their weighted difference is not (e.g. weight 1e308, dx=2).
    let local_component = |weighted: f64, weight: f64, origin: f64| {
        let numerator = (-origin).mul_add(weight, weighted);
        if numerator.is_finite() { numerator / weight } else { weighted / weight - origin }
    };
    let local = |h: HPoint| {
        Vec3::new(local_component(h.x, h.w, reference.x), local_component(h.y, h.w, reference.y), local_component(h.z, h.w, reference.z))
    };
    let mut scale = 0.0_f64;
    for (i, &h) in s.homogeneous().iter().enumerate() {
        if i % 1024 == 0 && stop() {
            return Err(invalid("curved mass quadrature cancelled"));
        }
        if h.w / max_w < MIN_WEIGHT_RATIO {
            return Err(unsupported("extreme surface weight ratio"));
        }
        let p = local(h);
        if !p.is_finite() {
            return Err(invalid("nonfinite local surface coordinates"));
        }
        scale = scale.max(p.x.abs()).max(p.y.abs()).max(p.z.abs());
    }
    if !(scale.is_finite() && scale > 0.0) {
        return Err(invalid("degenerate local surface scale"));
    }
    let mut ctrl = Vec::with_capacity(s.homogeneous().len());
    for (i, &h) in s.homogeneous().iter().enumerate() {
        if i % 1024 == 0 && stop() {
            return Err(invalid("curved mass quadrature cancelled"));
        }
        // Component division avoids an overflowing reciprocal of a tiny scale.
        let p = local(h);
        let p = Vec3::new(p.x / scale, p.y / scale, p.z / scale);
        ctrl.push(HPoint::weighted(p, h.w / max_w));
    }
    Ok((NurbsSurface::from_homogeneous(s.degree(), s.knots().clone(), ctrl)?, scale))
}

struct Edge {
    h: Vec<HPoint>,
    dh: Vec<HPoint>,
}
impl Edge {
    fn new(edge: &UvBezier, uv: Rect) -> SplineResult<Self> {
        let max_w = edge.control.iter().map(|p| p[2]).fold(0.0_f64, f64::max);
        let mut h = Vec::with_capacity(edge.control.len());
        for &[u, v, w] in &edge.control {
            let w = w / max_w;
            if w < MIN_WEIGHT_RATIO {
                return Err(unsupported("extreme trim weight ratio"));
            }
            let p = Vec3::new((u - uv[0][0]) / (uv[0][1] - uv[0][0]), (v - uv[1][0]) / (uv[1][1] - uv[1][0]), 0.0);
            h.push(HPoint::weighted(p, w));
        }
        let degree = (h.len() - 1) as f64;
        let dh = h.windows(2).map(|p| (p[1] - p[0]) * degree).collect();
        Ok(Self { h, dh })
    }
    fn at(&self, t: f64) -> SplineResult<(Vec3, Vec3)> {
        let h = bezier_point(&self.h, t);
        let dh = bezier_point(&self.dh, t);
        let p = h.project().ok_or_else(|| invalid("vanishing trim weight"))?;
        let d = (dh.xyz() - p * dh.w) / h.w;
        if !d.is_finite() {
            return Err(invalid("nonfinite trim derivative"));
        }
        Ok((p, d))
    }
}

struct Integrator<'a> {
    s: &'a NurbsSurface,
    uv: Rect,
    options: CurvedMassOptions,
    samples: usize,
    stop: &'a dyn Fn() -> bool,
}
impl Integrator<'_> {
    fn sample(&self, q: Vec3, j: f64) -> SplineResult<Values> {
        if j == 0.0 {
            return Ok([0.0; N]);
        }
        let [[a, b], [c, d]] = self.uv;
        let u = (b - a).mul_add(q.x, a);
        let v = (d - c).mul_add(q.y, c);
        if !(a < u && u < b && c < v && v < d) {
            return Err(unsupported("quadrature point collapsed onto a UV chart boundary"));
        }
        let p = self.s.eval(u, v)?;
        let (du, dv) = surface_partials(self.s, u, v)?;
        let n = (du * (b - a)).cross(dv * (d - c));
        let a = n.x.hypot(n.y).hypot(n.z) * j;
        let flux = p.dot(n) * j;
        let result = [a, p.x * a, p.y * a, p.z * a, flux / 3.0, p.x * flux / 4.0, p.y * flux / 4.0, p.z * flux / 4.0, n.x * j, n.y * j, n.z * j, j];
        if result.iter().any(|x| !x.is_finite()) {
            return Err(invalid("nonfinite curved trim mass density"));
        }
        Ok(result)
    }

    fn rule<const K: usize>(&self, edge: &Edge, anchor: Vec3, rect: Rect, nodes: &[f64; K], weights: &[f64; K]) -> SplineResult<(Values, Values)> {
        let [[t0, t1], [r0, r1]] = rect;
        let ht = (t1 - t0) * 0.5;
        let hr = (r1 - r0) * 0.5;
        let mut sum = Sum::default();
        let mut magnitude = Sum::default();
        for (&xt, &wt) in nodes.iter().zip(weights) {
            let t = ht.mul_add(xt, t0 + ht);
            let (p, derivative) = edge.at(t)?;
            let delta = p - anchor;
            let determinant = delta.x.mul_add(derivative.y, -delta.y * derivative.x);
            for (&xr, &wr) in nodes.iter().zip(weights) {
                let r = hr.mul_add(xr, r0 + hr);
                let q = anchor + delta * r;
                let weighted = self.sample(q, r * determinant)?.map(|x| x * (wt * wr * ht * hr));
                sum.add(weighted);
                magnitude.add(weighted.map(f64::abs));
            }
        }
        Ok((sum.finish(), magnitude.finish()))
    }

    fn edge(&mut self, edge: &Edge, anchor: Vec3, tol: f64, total: &mut Sum, errors: &mut Sum) -> SplineResult<()> {
        // Seed four t intervals to reduce paired-rule aliasing on curved spans.
        for seed in 0..4 {
            let t0 = f64::from(seed) * 0.25;
            let mut stack = vec![([[t0, t0 + 0.25], [0.0, 1.0]], tol * 0.25, 0_u8)];
            while let Some((rect, local_tol, depth)) = stack.pop() {
                if (self.stop)() {
                    return Err(invalid("curved mass quadrature cancelled"));
                }
                if self.samples > self.options.max_samples - 34 {
                    return Err(limit("curved mass quadrature sample budget exhausted"));
                }
                self.samples += 34;
                let (low, low_mag) = self.rule(edge, anchor, rect, &X3, &W3)?;
                let (high, high_mag) = self.rule(edge, anchor, rect, &X5, &W5)?;
                let err: Values = std::array::from_fn(|i| (high[i] - low[i]).abs() + 32.0 * f64::EPSILON * low_mag[i].max(high_mag[i]));
                if high.iter().chain(&err).any(|x| !x.is_finite()) {
                    return Err(invalid("nonfinite curved quadrature accumulation"));
                }
                if (0..N).all(|i| err[i] <= local_tol + self.options.relative_tol * high[i].abs()) {
                    total.add(high);
                    errors.add(err);
                } else {
                    let [[a, b], [c, d]] = rect;
                    let m = a + (b - a) * 0.5;
                    let n = c + (d - c) * 0.5;
                    if depth == self.options.max_depth || !(a < m && m < b && c < n && n < d) {
                        return Err(limit("curved mass quadrature failed to converge"));
                    }
                    for t in [[a, m], [m, b]] {
                        for r in [[c, n], [n, d]] {
                            stack.push(([t, r], local_tol * 0.25, depth + 1));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

fn physical(x: f64, scale: f64, power: usize) -> SplineResult<f64> {
    let mut y = x;
    for _ in 0..power {
        y *= scale;
    }
    if !y.is_finite() || (x != 0.0 && y == 0.0) {
        return Err(unsupported("mass property outside representable model-unit range"));
    }
    Ok(y)
}
fn vector(values: &[f64], scale: f64, power: usize) -> SplineResult<Vec3> {
    Ok(Vec3::new(physical(values[0], scale, power)?, physical(values[1], scale, power)?, physical(values[2], scale, power)?))
}

/// Integrates rational UV Bezier trims directly (no trim-polyline or mesh).
/// On a valid oriented loop, the signed radial fan has the same integral as
/// its interior by Green's theorem, including concave regions. Loops may be
/// reversed; roles determine signs. For a closed, consistently oriented shell,
/// sum face fluxes and volume moments using the SAME reference before dividing.
/// No shell/trim validity certification is performed. Periodic or multi-knot
/// regions must be split into valid, nonoverlapping single-chart pieces first.
/// The numerical estimate is not a certified bound; failures return no result.
pub fn integrate_curved_trim(
    surface: &NurbsSurface,
    loops: &[CurvedLoop],
    reference: Vec3,
    forward: bool,
    options: CurvedMassOptions,
    stop: &dyn Fn() -> bool,
) -> SplineResult<CurvedMass> {
    check_options(options)?;
    let uv = chart(surface, loops, stop)?;
    let (surface, scale) = normalize_surface(surface, reference, stop)?;
    let count: usize = loops.iter().map(|lp| lp.spans.len()).sum();
    let edge_tol = options.absolute_tol / count as f64;
    if edge_tol == 0.0 {
        return Err(limit("curved mass absolute tolerance underflow"));
    }
    let mut integrator = Integrator { s: &surface, uv, options, samples: 0, stop };
    let mut sum = Sum::default();
    let mut errors = Sum::default();
    for lp in loops {
        // Per-loop anchor reduces cancellation for small holes/islands. The
        // anchor need not lie inside the loop; signed fans handle concavity.
        let mut bounds = [[1.0_f64, 0.0_f64]; 2];
        let mut edges = Vec::with_capacity(lp.spans.len());
        for span in &lp.spans {
            let edge = Edge::new(span, uv)?;
            for p in &span.control {
                for (d, range) in bounds.iter_mut().enumerate() {
                    let x = (p[d] - uv[d][0]) / (uv[d][1] - uv[d][0]);
                    range[0] = range[0].min(x);
                    range[1] = range[1].max(x);
                }
            }
            edges.push(edge);
        }
        let anchor = Vec3::new((bounds[0][0] + bounds[0][1]) * 0.5, (bounds[1][0] + bounds[1][1]) * 0.5, 0.0);
        let mut loop_sum = Sum::default();
        let mut loop_errors = Sum::default();
        for edge in &edges {
            integrator.edge(edge, anchor, edge_tol, &mut loop_sum, &mut loop_errors)?;
        }
        let value = loop_sum.finish();
        let err = loop_errors.finish();
        if value.iter().chain(&err).any(|x| !x.is_finite()) || value[11].abs() <= err[11] {
            return Err(invalid("trim loop orientation unresolved by numerical UV area"));
        }
        let sign = value[11].signum() * if lp.role == LoopRole::Outer { 1.0 } else { -1.0 };
        sum.add(value.map(|x| x * sign));
        errors.add(err);
    }
    let mut m = sum.finish();
    let error = errors.finish();
    if m.iter().chain(&error).any(|x| !x.is_finite())
        || (0..N).any(|i| error[i] > options.absolute_tol + options.relative_tol * m[i].abs())
        || m[0] <= error[0]
        || m[11] <= error[11]
    {
        return Err(limit("curved trim mass signed total or global error unresolved"));
    }
    if !forward {
        for x in &mut m[4..11] {
            *x = -*x;
        }
    }
    let area = physical(m[0], scale, 2)?;
    let area_centroid = reference + vector(&[m[1] / m[0], m[2] / m[0], m[3] / m[0]], scale, 1)?;
    if !area_centroid.is_finite() {
        return Err(invalid("nonfinite surface centroid"));
    }
    Ok(CurvedMass {
        area,
        area_centroid,
        area_moment: vector(&m[1..4], scale, 3)?,
        signed_volume_contribution: physical(m[4], scale, 3)?,
        volume_moment: vector(&m[5..8], scale, 4)?,
        oriented_area: vector(&m[8..11], scale, 2)?,
        reference,
        length_scale: scale,
        normalized_error: error,
        samples: integrator.samples,
    })
}
