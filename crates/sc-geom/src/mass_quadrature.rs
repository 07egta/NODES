//! Adaptive numerical area integration for untrimmed NURBS patches.
//!
//! Independent Gauss–Legendre implementation for the SMLib mass-integrator
//! migration effort. No upstream source or Numerical Recipes code is copied.
//! The untrimmed integrator is not a certified error bound. The opt-in trimmed
//! path integrates explicit polygonal UV domains and oriented face moments,
//! but does not certify a B-rep shell.

mod trimmed;
pub use trimmed::{TrimmedSurfaceMass, trimmed_surface_mass};

use crate::Vec3;
use crate::bspline::{HPoint, MAX_SPLINE_DEGREE, NurbsSurface, Side, SplineError, SplineResult, find_span, local_basis_array};

const X3: [f64; 3] = [-0.7745966692414834, 0.0, 0.7745966692414834];
const W3: [f64; 3] = [5.0 / 9.0, 8.0 / 9.0, 5.0 / 9.0];
const X5: [f64; 5] = [-0.906_179_845_938_664, -0.5384693101056831, 0.0, 0.5384693101056831, 0.906_179_845_938_664];
const W5: [f64; 5] = [0.2369268850561891, 0.4786286704993665, 0.5688888888888889, 0.4786286704993665, 0.2369268850561891];
const MAX_EVALUATIONS: usize = 2_000_000;
const MAX_DEPTH: u8 = 20;

type Rect = [[f64; 2]; 2];
type Basis = [[f64; 2]; MAX_SPLINE_DEGREE + 1];

/// Numerically integrated surface area in square model units.
#[derive(Clone, Copy, Debug)]
pub struct SurfaceArea {
    pub area: f64,
    /// Sum of local quadrature differences, not a mathematically certified bound.
    pub estimated_error: f64,
    pub evaluations: usize,
}

fn invalid(message: &str) -> SplineError {
    SplineError::Invalid(message.into())
}

fn budget_exceeded() -> SplineError {
    SplineError::TooLarge("surface area quadrature exceeded its work or subdivision limit".into())
}

fn active_basis(s: &NurbsSurface, d: usize, x: f64) -> SplineResult<(usize, Basis)> {
    let p = s.degree()[d];
    let knots = &s.knots()[d];
    let span = find_span(knots, p, s.count()[d], x).ok_or_else(|| invalid("quadrature sample outside domain"))?;
    let mut basis = [[0.0; 2]; MAX_SPLINE_DEGREE + 1];
    let first = span - p;
    let side = if x >= s.domain()[d][1] { Side::Left } else { Side::Right };
    for (i, slot) in basis.iter_mut().enumerate().take(p + 1) {
        let j = first + i;
        let local = knots.get(j..j + p + 2).ok_or_else(|| invalid("invalid basis span"))?;
        let [value, derivative, ..] = local_basis_array(local, x, side, 1);
        *slot = [value, derivative];
    }
    Ok((first, basis))
}

/// Exact rational first derivatives evaluated in the original parameter domain.
pub fn surface_partials(s: &NurbsSurface, u: f64, v: f64) -> SplineResult<(Vec3, Vec3)> {
    let (iu, bu) = active_basis(s, 0, u)?;
    let (iv, bv) = active_basis(s, 1, v)?;
    // Keep the same local origin and quotient arithmetic as before.
    let origin = s.point(iu, iv).project().unwrap_or(Vec3::ZERO);
    partials_from_basis(s.degree(), &bu, &bv, |i, j| local_control(origin, s.point(iu + i, iv + j)))
}

// Translation does not affect partial derivatives. Keep exactly the original
// fused operations, including the fallback when the first control cannot project.
fn local_control(origin: Vec3, p: HPoint) -> HPoint {
    if origin == Vec3::ZERO {
        p
    } else {
        HPoint { x: (-origin.x).mul_add(p.w, p.x), y: (-origin.y).mul_add(p.w, p.y), z: (-origin.z).mul_add(p.w, p.z), w: p.w }
    }
}

fn partials_from_basis([pu, pv]: [usize; 2], bu: &Basis, bv: &Basis, control: impl Fn(usize, usize) -> HPoint) -> SplineResult<(Vec3, Vec3)> {
    let (mut h, mut hu, mut hv) = (HPoint::ZERO, HPoint::ZERO, HPoint::ZERO);
    for (j, &[b, db]) in bv.iter().enumerate().take(pv + 1) {
        for (i, &[a, da]) in bu.iter().enumerate().take(pu + 1) {
            let p = control(i, j);
            h += p * (a * b);
            hu += p * (da * b);
            hv += p * (a * db);
        }
    }
    let point = h.project().ok_or_else(|| invalid("surface weight vanishes during quadrature"))?;
    let du = (hu.xyz() - point * hu.w) / h.w;
    let dv = (hv.xyz() - point * hv.w) / h.w;
    if !(du.is_finite() && dv.is_finite()) {
        return Err(invalid("non-finite surface derivative"));
    }
    Ok((du, dv))
}

// The active control net depends on the support indices, not the UV sample.
// A single surface-area call owns this fixed-size cache; it never crosses
// surface identities and it is rebuilt whenever either knot span changes.
struct LocalControlNet<'a> {
    surface: &'a NurbsSurface,
    support: Option<[usize; 2]>,
    points: [[HPoint; MAX_SPLINE_DEGREE + 1]; MAX_SPLINE_DEGREE + 1],
}

impl<'a> LocalControlNet<'a> {
    fn new(surface: &'a NurbsSurface) -> Self {
        Self { surface, support: None, points: [[HPoint::ZERO; MAX_SPLINE_DEGREE + 1]; MAX_SPLINE_DEGREE + 1] }
    }

    fn prepare(&mut self, iu: usize, iv: usize) {
        if self.support == Some([iu, iv]) {
            return;
        }
        let [pu, pv] = self.surface.degree();
        let origin = self.surface.point(iu, iv).project().unwrap_or(Vec3::ZERO);
        for (j, row) in self.points.iter_mut().enumerate().take(pv + 1) {
            for (i, point) in row.iter_mut().enumerate().take(pu + 1) {
                *point = local_control(origin, self.surface.point(iu + i, iv + j));
            }
        }
        self.support = Some([iu, iv]);
    }
}

fn integrate_rule<const N: usize>(net: &mut LocalControlNet<'_>, rect: Rect, x: &[f64; N], w: &[f64; N]) -> SplineResult<f64> {
    let [[u0, u1], [v0, v1]] = rect;
    let (hu, hv) = ((u1 - u0) * 0.5, (v1 - v0) * 0.5);
    let (mu, mv) = (u0 + hu, v0 + hv);
    let s = net.surface;
    // A quadrature rule is a Cartesian product: each axis basis is evaluated
    // N times, instead of N² times. Preserve native coordinates and the
    // one-sided span convention even when a sample rounds onto a knot.
    let mut v_bases = [(0, [[0.0; 2]; MAX_SPLINE_DEGREE + 1]); N];
    for (slot, &xv) in v_bases.iter_mut().zip(x) {
        *slot = active_basis(s, 1, mv + hv * xv)?;
    }
    let mut sum = 0.0;
    for (&xu, &wu) in x.iter().zip(w) {
        let (iu, bu) = active_basis(s, 0, mu + hu * xu)?;
        for (&wv, (iv, bv)) in w.iter().zip(&v_bases) {
            net.prepare(iu, *iv);
            let (du, dv) = partials_from_basis(s.degree(), &bu, bv, |i, j| net.points[j][i])?;
            let n = du.cross(dv);
            sum += wu * wv * n.x.hypot(n.y).hypot(n.z);
        }
    }
    let area = (sum * hu) * hv;
    if !area.is_finite() {
        return Err(invalid("non-finite surface area"));
    }
    Ok(area)
}

fn spans(knots: &[f64], domain: [f64; 2]) -> Vec<[f64; 2]> {
    knots
        .windows(2)
        .filter_map(|w| {
            let [a, b] = w else { return None };
            let a = a.max(domain[0]);
            let b = b.min(domain[1]);
            (a < b).then_some([a, b])
        })
        .collect()
}

/// Integrate the entire rectangular NURBS domain, splitting at every nonempty knot span.
/// Tolerances apply to the quadrature estimate: absolute (area units) plus relative.
/// On work exhaustion or a nonfinite evaluator result, return an error instead of a partial area.
pub fn surface_area(s: &NurbsSurface, absolute_tol: f64, relative_tol: f64) -> SplineResult<SurfaceArea> {
    if !absolute_tol.is_finite() || absolute_tol <= 0.0 || !relative_tol.is_finite() || !(0.0..=1.0).contains(&relative_tol) {
        return Err(invalid("invalid area tolerance"));
    }
    let [u, v] = s.domain();
    let us = spans(&s.knots()[0], u);
    let vs = spans(&s.knots()[1], v);
    let cells = us.len().checked_mul(vs.len()).filter(|n| *n > 0 && *n <= MAX_EVALUATIONS / 34).ok_or_else(budget_exceeded)?;
    let mut result = SurfaceArea { area: 0.0, estimated_error: 0.0, evaluations: 0 };
    let mut stack = Vec::new();
    let mut net = LocalControlNet::new(s);
    let cell_tol = absolute_tol / cells as f64;
    // Iterate the initial cells instead of allocating a potentially large Cartesian product.
    for &ur in &us {
        for &vr in &vs {
            stack.push(([ur, vr], cell_tol, 0_u8));
            while let Some((rect, tol, depth)) = stack.pop() {
                if result.evaluations > MAX_EVALUATIONS - 34 {
                    return Err(budget_exceeded());
                }
                result.evaluations += 34;
                let low = integrate_rule(&mut net, rect, &X3, &W3)?;
                let high = integrate_rule(&mut net, rect, &X5, &W5)?;
                let error = (high - low).abs();
                if error <= tol + relative_tol * high {
                    result.area += high;
                    result.estimated_error += error;
                } else {
                    let [[a, b], [c, d]] = rect;
                    let m = a + (b - a) * 0.5;
                    let n = c + (d - c) * 0.5;
                    if depth == MAX_DEPTH || !(a < m && m < b && c < n && n < d) {
                        return Err(budget_exceeded());
                    }
                    for u in [[a, m], [m, b]] {
                        for v in [[c, n], [n, d]] {
                            stack.push(([u, v], tol * 0.25, depth + 1));
                        }
                    }
                }
            }
        }
    }
    if !(result.area.is_finite() && result.estimated_error.is_finite()) {
        return Err(invalid("non-finite accumulated area"));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn knots() -> Vec<f64> {
        vec![0.0, 0.0, 1.0, 1.0]
    }

    #[test]
    fn translated_rectangle_and_derivatives() -> SplineResult<()> {
        let o = Vec3::new(1000.0, -200.0, 30.0);
        let s =
            NurbsSurface::new([1, 1], [knots(), knots()], &[o, o + Vec3::X * 3.0, o + Vec3::Y * 4.0, o + Vec3::X * 3.0 + Vec3::Y * 4.0], &[1.0; 4])?;
        let (du, dv) = surface_partials(&s, 0.3, 0.7)?;
        assert!(du.dist(Vec3::X * 3.0) < 1e-10);
        assert!(dv.dist(Vec3::Y * 4.0) < 1e-10);
        let area = surface_area(&s, 1e-10, 1e-10)?;
        assert!((area.area - 12.0).abs() < 1e-10);
        assert_eq!(area.evaluations, 34);
        assert!(surface_area(&s, f64::NAN, 0.0).is_err());
        Ok(())
    }

    #[test]
    fn small_rational_parallelogram_integrates_at_large_world_offsets() -> SplineResult<()> {
        let u = Vec3::new(1.0 / 64.0, 1.0 / 64.0, 0.0);
        let v = Vec3::new(0.0, 1.0 / 16.0, 1.0 / 16.0);
        let far = Vec3::new(2f64.powi(27), -2f64.powi(26), 2f64.powi(25));
        let expected_area = u.cross(v).len();
        for origin in [Vec3::ZERO, far, -far] {
            // Dyadic positions and weights preserve the same represented shape
            // with or without the large world translation. Separable weights
            // reparameterize each straight axis by 2t/(1+t).
            let s = NurbsSurface::new([1, 1], [knots(), knots()], &[origin, origin + u, origin + v, origin + u + v], &[0.5, 1.0, 1.0, 2.0])?;
            for (a, b) in [(0.0, 0.0), (0.3, 0.7), (0.8, 0.2), (1.0, 1.0)] {
                let (du, dv) = surface_partials(&s, a, b)?;
                let expected_du = u * (2.0 / (1.0_f64 + a).powi(2));
                let expected_dv = v * (2.0 / (1.0_f64 + b).powi(2));
                assert!(du.dist(expected_du) < 1e-13, "offset {origin:?}: {du:?}");
                assert!(dv.dist(expected_dv) < 1e-13, "offset {origin:?}: {dv:?}");
            }
            let area = surface_area(&s, 1e-10, 1e-10)?;
            assert!((area.area - expected_area).abs() < 1e-12, "offset {origin:?}: {area:?}");
            assert!(area.evaluations < 5000, "offset {origin:?}: {area:?}");
        }
        Ok(())
    }

    #[test]
    fn rational_quarter_cylinder_and_knot_insertion() -> SplineResult<()> {
        let r = 3.0;
        let h = 5.0;
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let s = NurbsSurface::new(
            [2, 1],
            [vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], knots()],
            &[Vec3::new(r, 0.0, 0.0), Vec3::new(r, r, 0.0), Vec3::new(0.0, r, 0.0), Vec3::new(r, 0.0, h), Vec3::new(r, r, h), Vec3::new(0.0, r, h)],
            &[1.0, w, 1.0, 1.0, w, 1.0],
        )?;
        let expected = std::f64::consts::FRAC_PI_2 * r * h;
        let a = surface_area(&s, 1e-9, 1e-10)?;
        let split = s.insert_knot(crate::bspline::Dir::S, 0.3)?;
        let b = surface_area(&split, 1e-9, 1e-10)?;
        assert!((a.area - expected).abs() < 1e-7);
        assert!((b.area - expected).abs() < 1e-7);
        assert!((a.area - b.area).abs() < 1e-7);
        Ok(())
    }

    // Pre-optimization scalar quadrature path, keeping the same node order.
    fn reference_rule<const N: usize>(s: &NurbsSurface, rect: Rect, x: &[f64; N], w: &[f64; N]) -> SplineResult<f64> {
        let [[u0, u1], [v0, v1]] = rect;
        let (hu, hv) = ((u1 - u0) * 0.5, (v1 - v0) * 0.5);
        let (mu, mv) = (u0 + hu, v0 + hv);
        let mut sum = 0.0;
        for (&xu, &wu) in x.iter().zip(w) {
            for (&xv, &wv) in x.iter().zip(w) {
                let (du, dv) = surface_partials(s, mu + hu * xu, mv + hv * xv)?;
                let n = du.cross(dv);
                sum += wu * wv * n.x.hypot(n.y).hypot(n.z);
            }
        }
        Ok((sum * hu) * hv)
    }

    fn clamped_knots(count: usize, degree: usize, start: f64, width: f64) -> Vec<f64> {
        (0..count + degree + 1)
            .map(|i| {
                if i <= degree {
                    start
                } else if i >= count {
                    start + width
                } else {
                    let t = (i - degree) as f64 / (count - degree) as f64;
                    start + width * t * t
                }
            })
            .collect()
    }

    fn freeform(count: usize, degree: usize, shift: Vec3) -> SplineResult<NurbsSurface> {
        let mut points = Vec::new();
        let mut weights = Vec::new();
        for j in 0..count {
            for i in 0..count {
                let u = i as f64 / (count - 1) as f64;
                let v = j as f64 / (count - 1) as f64;
                points.push(shift + Vec3::new(u * 12.0, v * 7.0, (u * 4.0).sin() * (v * 3.0).cos()));
                weights.push(0.25 + ((i * 7 + j * 11) % 17) as f64 / 8.0);
            }
        }
        NurbsSurface::new([degree; 2], [clamped_knots(count, degree, 3.0, 7.0), clamped_knots(count, degree, -8.0, 5.0)], &points, &weights)
    }

    fn grid_fixtures() -> SplineResult<[(&'static str, NurbsSurface); 4]> {
        let plane =
            NurbsSurface::new([1, 1], [knots(), knots()], &[Vec3::ZERO, Vec3::X * 3.0, Vec3::Y * 4.0, Vec3::X * 3.0 + Vec3::Y * 4.0], &[1.0; 4])?;
        // Exact rational octant of a unit sphere. The control grid is U-fastest.
        let arc = [(1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        let w = [1.0, std::f64::consts::FRAC_1_SQRT_2, 1.0];
        let mut points = Vec::new();
        let mut weights = Vec::new();
        for (j, &(r, z)) in arc.iter().enumerate() {
            for (i, &(x, y)) in arc.iter().enumerate() {
                points.push(Vec3::new(x * r, y * r, z));
                weights.push(w[i] * w[j]);
            }
        }
        let sphere = NurbsSurface::new([2, 2], [clamped_knots(3, 2, 0.0, 1.0), clamped_knots(3, 2, 0.0, 1.0)], &points, &weights)?;
        Ok([
            ("plane", plane),
            ("rational sphere", sphere),
            ("freeform", freeform(9, 3, Vec3::ZERO)?),
            ("degree 7 translated", freeform(32, MAX_SPLINE_DEGREE, Vec3::new(1e8, -1e8, 1e8))?),
        ])
    }

    #[test]
    fn cached_tensor_rules_match_scalar_bits_across_support_changes() -> SplineResult<()> {
        for (name, s) in grid_fixtures()? {
            let [u, v] = s.domain();
            let first = [[u[0], u[0] + (u[1] - u[0]) * 0.25], [v[0], v[0] + (v[1] - v[0]) * 0.25]];
            let last = [[u[0] + (u[1] - u[0]) * 0.75, u[1]], [v[0] + (v[1] - v[0]) * 0.75, v[1]]];
            let mut net = LocalControlNet::new(&s);
            // Cross several support windows, then revisit the first region.
            for rect in [first, s.domain(), last, first] {
                let low = reference_rule(&s, rect, &X3, &W3)?;
                let high = reference_rule(&s, rect, &X5, &W5)?;
                assert_eq!(integrate_rule(&mut net, rect, &X3, &W3)?.to_bits(), low.to_bits(), "{name}");
                assert_eq!(integrate_rule(&mut net, rect, &X5, &W5)?.to_bits(), high.to_bits(), "{name}");
            }
        }
        Ok(())
    }

    #[test]
    fn cached_area_keeps_planar_and_spherical_analytic_values() -> SplineResult<()> {
        let [(_, plane), (_, sphere), ..] = grid_fixtures()?;
        let area = surface_area(&plane, 1e-10, 1e-10)?;
        assert!((area.area - 12.0).abs() < 1e-10);
        assert_eq!(area.evaluations, 34);
        let area = surface_area(&sphere, 1e-9, 1e-9)?;
        assert!((area.area - std::f64::consts::FRAC_PI_2).abs() < 1e-7, "{area:?}");
        Ok(())
    }

    // cargo test -p solidcraft-geom --release cached_tensor_rule_benchmark -- --ignored --nocapture
    #[test]
    #[ignore = "manual release benchmark; no machine-dependent timing assertion"]
    fn cached_tensor_rule_benchmark() -> SplineResult<()> {
        use std::hint::black_box;
        use std::time::Instant;

        const RUNS: usize = 1000;
        for (name, s) in grid_fixtures()? {
            let [u, v] = s.domain();
            let us = spans(&s.knots()[0], u);
            let vs = spans(&s.knots()[1], v);
            let rect = [us[0], vs[0]];
            let mut net = LocalControlNet::new(&s);
            let reference = [reference_rule(&s, rect, &X3, &W3)?, reference_rule(&s, rect, &X5, &W5)?];
            let cached = [integrate_rule(&mut net, rect, &X3, &W3)?, integrate_rule(&mut net, rect, &X5, &W5)?];
            assert_eq!(reference.map(f64::to_bits), cached.map(f64::to_bits));
            let mut scalar_best = f64::INFINITY;
            let mut cached_best = f64::INFINITY;
            for _ in 0..3 {
                let start = Instant::now();
                for _ in 0..RUNS {
                    black_box(reference_rule(black_box(&s), black_box(rect), &X3, &W3)?);
                    black_box(reference_rule(black_box(&s), black_box(rect), &X5, &W5)?);
                }
                scalar_best = scalar_best.min(start.elapsed().as_secs_f64());
                let start = Instant::now();
                // The cache is cold at each cell pair; no cross-run warming.
                for _ in 0..RUNS {
                    let mut net = LocalControlNet::new(black_box(&s));
                    black_box(integrate_rule(&mut net, black_box(rect), &X3, &W3)?);
                    black_box(integrate_rule(&mut net, black_box(rect), &X5, &W5)?);
                }
                cached_best = cached_best.min(start.elapsed().as_secs_f64());
            }
            println!(
                "{name}: {RUNS} pairs / {} samples; scalar {:.3} ms, cached {:.3} ms, {:.2}x, max area delta {:.3e}",
                RUNS * 34,
                scalar_best * 1e3,
                cached_best * 1e3,
                scalar_best / cached_best,
                (reference[0] - cached[0]).abs().max((reference[1] - cached[1]).abs()),
            );
        }
        Ok(())
    }
}
