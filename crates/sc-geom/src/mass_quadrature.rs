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
    let [pu, pv] = s.degree();
    // Translation does not affect partial derivatives. Work in the local
    // control net so the rational quotient rule does not subtract large world
    // coordinates to recover small model-space slopes.
    let origin = s.point(iu, iv).project().unwrap_or(Vec3::ZERO);
    let (mut h, mut hu, mut hv) = (HPoint::ZERO, HPoint::ZERO, HPoint::ZERO);
    for (j, &[b, db]) in bv.iter().enumerate().take(pv + 1) {
        for (i, &[a, da]) in bu.iter().enumerate().take(pu + 1) {
            let p = s.point(iu + i, iv + j);
            let p = if origin == Vec3::ZERO {
                p
            } else {
                HPoint { x: (-origin.x).mul_add(p.w, p.x), y: (-origin.y).mul_add(p.w, p.y), z: (-origin.z).mul_add(p.w, p.z), w: p.w }
            };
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

fn integrate_rule<const N: usize>(s: &NurbsSurface, rect: Rect, x: &[f64; N], w: &[f64; N]) -> SplineResult<f64> {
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
                let low = integrate_rule(s, rect, &X3, &W3)?;
                let high = integrate_rule(s, rect, &X5, &W5)?;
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
}
