//! Bounded analytic-in-parameter curve jets; no finite differences or mesh data.
//! Adapted from the quotient recurrence in solidcore's nurbs_crv.rs and NVIDIA
//! SmNurbsCrv.cpp. See docs/development/OMEGA03_EXACT_CURVE_JETS.md.
//! SPDX-License-Identifier: Apache-2.0
//! SPDX-FileCopyrightText: Copyright (c) 2026 NVIDIA CORPORATION & AFFILIATES.
//! SPDX-FileCopyrightText: Copyright (c) 2026 The solidcore contributors

use super::{
    Basis, CurveGeometry, MAX_DEGREE, NurbsCurve, Point3, R, add, check_t, checked, scale, span,
};
use std::f64::consts::TAU;

/// The highest supported derivative order, including the fifth derivative.
pub const MAX_CURVE_DERIVATIVE: usize = 5;
const ROWS: usize = MAX_CURVE_DERIVATIVE + 1;
const BINOMIAL: [[f64; ROWS]; ROWS] = [
    [1., 0., 0., 0., 0., 0.],
    [1., 1., 0., 0., 0., 0.],
    [1., 2., 1., 0., 0., 0.],
    [1., 3., 3., 1., 0., 0.],
    [1., 4., 6., 4., 1., 0.],
    [1., 5., 10., 10., 5., 1.],
];

/// At an interior knot, select the derivative from the lower or higher
/// parameter interval. At a natural-domain endpoint use the inward limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnotSide {
    Left,
    Right,
}

impl KnotSide {
    fn reversed(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

fn validate_order(order: usize) -> R<()> {
    if order > MAX_CURVE_DERIVATIVE {
        return Err("曲線の微分次数は0〜5にしてください。".into());
    }
    Ok(())
}

type Homogeneous = [f64; 4];
type LocalNet = [Homogeneous; MAX_DEGREE + 1];

fn finite_h(v: Homogeneous) -> R<Homogeneous> {
    if v.iter().all(|x| x.is_finite()) {
        Ok(v)
    } else {
        Err("NURBS 微分の中間結果が有限ではありません。".into())
    }
}

/// Evaluate a derivative control net restricted to the selected original
/// non-empty knot span. Removing r end knots preserves that span's support.
fn local_value(
    mut net: LocalNet,
    knots: &[f64],
    first: usize,
    degree: usize,
    derivative: usize,
    t: f64,
) -> R<Homogeneous> {
    let q = degree - derivative;
    for level in 1..=q {
        for j in (level..=q).rev() {
            let i = first + j;
            let lo = knots[i + derivative];
            let hi = knots[i + degree - level + 1];
            let den = hi - lo;
            if !(den > 0. && den.is_finite()) {
                return Err("NURBS の微分ノット区間が無効です。".into());
            }
            let a = (t - lo) / den;
            if !(0. ..=1.).contains(&a) {
                return Err("NURBS の微分パラメータが区間外です。".into());
            }
            let left = net[j - 1];
            let right = net[j];
            net[j] = finite_h(std::array::from_fn(|i| (1. - a) * left[i] + a * right[i]))?;
        }
    }
    finite_h(net[q])
}

impl NurbsCurve {
    fn jet_span(&self, t: f64, side: KnotSide) -> R<usize> {
        let [a, b] = self.domain();
        check_t(t, a, b)?;
        let p = self.degree;
        let n = self.h.len();
        let k = &self.knots;
        let s = if side == KnotSide::Left && t > a && t < b {
            (k.partition_point(|x| *x < t) - 1).clamp(p, n - 1)
        } else {
            span(p, n, k, t)
        };
        if k[s] >= k[s + 1] {
            return Err("NURBS の有効ノット区間がありません。".into());
        }
        Ok(s)
    }

    /// Returns C, C', ..., C^(order) in the native knot parameter.
    /// The result evaluates the mathematical NURBS using binary64 arithmetic;
    /// it is not an interval-certified enclosure or a mesh approximation.
    /// Derivatives above the polynomial degree can be nonzero for rational curves.
    pub fn derivative_jet(&self, t: f64, order: usize, side: KnotSide) -> R<Vec<Point3>> {
        validate_order(order)?;
        let s = self.jet_span(t, side)?;
        let p = self.degree;
        let k = &self.knots;
        let first = s - p;

        // Center the homogeneous spatial components before differentiating.
        // This reduces cancellation caused by a large common translation.
        let anchor = self.h[first];
        let origin = checked([
            anchor[0] / anchor[3],
            anchor[1] / anchor[3],
            anchor[2] / anchor[3],
        ])?;
        let mut net: LocalNet = [[0.; 4]; MAX_DEGREE + 1];
        for (j, slot) in net.iter_mut().take(p + 1).enumerate() {
            let h = self.h[first + j];
            *slot = finite_h([
                (-origin[0]).mul_add(h[3], h[0]),
                (-origin[1]).mul_add(h[3], h[1]),
                (-origin[2]).mul_add(h[3], h[2]),
                h[3],
            ])?;
        }

        let mut hjet = [[0.; 4]; ROWS];
        hjet[0] = local_value(net, k, first, p, 0, t)?;
        for (r, dst) in hjet.iter_mut().enumerate().take(order.min(p) + 1).skip(1) {
            let factor = (p - r + 1) as f64;
            for j in 0..=p - r {
                let i = first + j;
                let den = k[i + p + 1] - k[i + r];
                if !(den > 0. && den.is_finite()) {
                    return Err("NURBS の微分ノット区間が無効です。".into());
                }
                let left = net[j];
                let right = net[j + 1];
                net[j] = finite_h(std::array::from_fn(|axis| {
                    ((right[axis] - left[axis]) / den) * factor
                }))?;
            }
            *dst = local_value(net, k, first, p, r, t)?;
        }

        // Differentiate H = W * C (the same quotient recurrence used by
        // SMLib's rational basis derivatives, applied to the whole curve).
        // Keep all six rows, including the fifth derivative, unlike the
        // original C++ fixed array with its inclusive-index boundary issue.
        let w = hjet[0][3];
        if !(w > 0. && w.is_finite()) {
            return Err("NURBS の射影重みが無効です。".into());
        }
        let mut result = vec![[0.; 3]; order + 1];
        for r in 0..=order {
            let mut c = [hjet[r][0], hjet[r][1], hjet[r][2]];
            for (j, h) in hjet.iter().enumerate().take(r + 1).skip(1) {
                let coeff = BINOMIAL[r][j] * h[3];
                for (axis, x) in c.iter_mut().enumerate() {
                    *x = (-coeff).mul_add(result[r - j][axis], *x);
                }
            }
            result[r] = checked(c.map(|x| x / w))?;
        }
        result[0] = checked(add(origin, result[0]))?;
        Ok(result)
    }
}

fn traversal_knot_side(t: f64, du: f64, side: KnotSide) -> KnotSide {
    let side = if t == 0. {
        KnotSide::Right
    } else if t == 1. {
        KnotSide::Left
    } else {
        side
    };
    if du < 0. { side.reversed() } else { side }
}

enum HomogeneousSupport {
    Constant,
    Line {
        a: Homogeneous,
        b: Homogeneous,
        axis: usize,
        chord: std::cmp::Ordering,
    },
    Other,
}

fn homogeneous_line(controls: &[Homogeneous]) -> HomogeneousSupport {
    use crate::robust_geometry::{orient2d, orient3d};
    use std::cmp::Ordering::Equal;

    let Some((&a, rest)) = controls.split_first() else {
        return HomogeneousSupport::Other;
    };
    if !controls
        .iter()
        .all(|h| h[3] > 0. && h.iter().all(|v| v.is_finite()))
    {
        return HomogeneousSupport::Other;
    }
    let pivot = rest.iter().find_map(|&b| {
        (0..3).find_map(|axis| {
            orient2d([0.; 2], [a[axis], a[3]], [b[axis], b[3]])
                .filter(|sign| sign.sign != Equal)
                .map(|sign| (b, axis, sign.sign.reverse()))
        })
    });
    let Some((b, axis, chord)) = pivot else {
        return HomogeneousSupport::Constant;
    };
    let collinear = rest.iter().all(|&h| {
        if h == a || h == b {
            return true;
        }
        (0..3).filter(|&j| j != axis).all(|j| {
            if a[j] == 0. && b[j] == 0. && h[j] == 0. {
                return true;
            }
            let row = |p: Homogeneous| [p[axis], p[3], p[j]];
            orient3d([0.; 3], row(a), row(b), row(h)).is_some_and(|sign| sign.sign == Equal)
        })
    });
    if collinear {
        HomogeneousSupport::Line { a, b, axis, chord }
    } else {
        HomogeneousSupport::Other
    }
}

impl CurveGeometry {
    /// Whether the left curve's end and the right curve's start are the
    /// same *continuous* interior location of the same stored NURBS.
    /// Independent save/reopen decoding may allocate separate Arc bases.
    pub(crate) fn same_continuous_nurbs_join(&self, other: &Self) -> bool {
        let seam = self.interval[1];
        if seam != other.interval[0] {
            return false;
        }
        let (Basis::Nurbs(a), Basis::Nurbs(b)) = (self.basis.as_ref(), other.basis.as_ref()) else {
            return false;
        };
        // This is deliberately not inferred from nearby sampled points.
        if !std::ptr::eq(a, b) && a != b {
            return false;
        }
        let [start, end] = a.domain();
        if !(start < seam && seam < end) {
            return false;
        }
        // Full-order interior multiplicity can describe a jump; never
        // collapse its left and right limiting positions to one value.
        let below = a.knots.partition_point(|&k| k < seam);
        let through = a.knots.partition_point(|&k| k <= seam);
        through - below <= a.degree
    }

    /// Certify both a straight active span and nonzero inward speed at a
    /// saturated endpoint, selected linear or quadratic span, or cubic Bézier span.
    /// A proved stationary point is rejected even if its rounded jet moves.
    pub(crate) fn certified_regular_linear_direction(
        &self,
        t: f64,
        side: KnotSide,
    ) -> R<Option<Point3>> {
        use crate::robust_geometry::{
            cubic_projective_tangent_sign, orient2d, projective_chord_direction,
            quadratic_projective_tangent_sign, represented_affine_is_exact,
        };
        use std::cmp::Ordering::Equal;

        let Basis::Nurbs(curve) = self.basis.as_ref() else {
            return Ok(None);
        };
        let p = curve.degree;
        if p == 0 {
            return Ok(None);
        }
        let u = self.native(t)?;
        let [a, b] = self.interval;
        if !represented_affine_is_exact(a, b, t, u) {
            // The represented u may be a stationary point that the exact
            // traversal parameter does not reach. Preserve the legacy jet.
            return Ok(None);
        }
        let du = b - a;
        let side = traversal_knot_side(t, du, side);
        let s = curve.jet_span(u, side)?;
        let k = &curve.knots;
        let endpoint = if k[s] == u && k[s - p + 1..=s].iter().all(|&x| x == u) {
            Some((curve.h[s - p], curve.h[s - p + 1]))
        } else if k[s + 1] == u && k[s + 1..=s + p].iter().all(|&x| x == u) {
            Some((curve.h[s - 1], curve.h[s]))
        } else {
            None
        };
        let motionless = "連続性を判定できません（接線の速さが 0）。";
        let directed = |a: Homogeneous, b: Homogeneous, reverse: bool| -> R<Option<Point3>> {
            let heading =
                projective_chord_direction(a, b).ok_or("連続性の向きを確定できません。")?;
            Ok(Some(if reverse != (du < 0.) {
                scale(heading, -1.)
            } else {
                heading
            }))
        };
        let active = &curve.h[s - p..=s];
        if let Some((a, b)) = endpoint {
            if !(a[3] > 0. && b[3] > 0.) || a.iter().chain(&b).any(|x| !x.is_finite()) {
                return Ok(None);
            }
            let distinct = (0..3).any(|i| {
                orient2d([0.; 2], [a[i], a[3]], [b[i], b[3]]).is_some_and(|sign| sign.sign != Equal)
            });
            if !distinct {
                return Err(motionless.into());
            }
            return match homogeneous_line(active) {
                HomogeneousSupport::Line { .. } => directed(a, b, false),
                _ => Ok(None),
            };
        }
        let cubic_bezier = p == 3
            && k[s - 2..=s].iter().all(|&x| x == k[s])
            && k[s + 1..=s + 3].iter().all(|&x| x == k[s + 1]);
        if p > 2 && !cubic_bezier {
            return Ok(None);
        }
        let (a, b, axis, chord) = match homogeneous_line(active) {
            HomogeneousSupport::Constant => return Err(motionless.into()),
            HomogeneousSupport::Line { a, b, axis, chord } => (a, b, axis, chord),
            HomogeneousSupport::Other => return Ok(None),
        };
        if p == 1 {
            return directed(a, b, false);
        }
        let pole = |i: usize| [active[i][axis], active[i][3]];
        let sign = if cubic_bezier {
            cubic_projective_tangent_sign(std::array::from_fn(pole), k[s], k[s + 1], u)
        } else {
            let knot_window = [k[s - 1], k[s], k[s + 1], k[s + 2]];
            quadratic_projective_tangent_sign(std::array::from_fn(pole), knot_window, u)
        }
        .ok_or("接線の向きを数値精度内で確定できません。")?;
        if sign == Equal {
            return Err(motionless.into());
        }
        directed(a, b, sign != chord)
    }

    /// Analytic curve derivatives in normalized traversal parameter [0, 1].
    /// Left and right refer to traversal, so reversed curves exchange sides.
    /// At a trimmed endpoint, use the inward limit of the trimmed interval.
    pub fn derivative_jet(&self, t: f64, order: usize, side: KnotSide) -> R<Vec<Point3>> {
        validate_order(order)?;
        let u = self.native(t)?;
        let du = self.interval[1] - self.interval[0];
        match self.basis.as_ref() {
            Basis::Nurbs(curve) => {
                let side = traversal_knot_side(t, du, side);
                let mut jet = curve.derivative_jet(u, order, side)?;
                for (k, d) in jet.iter_mut().enumerate().skip(1) {
                    for _ in 0..k {
                        *d = checked(scale(*d, du))?;
                    }
                }
                Ok(jet)
            }
            Basis::Helix {
                x,
                y,
                rise,
                turns,
                radial_change,
                ..
            } => {
                let (sin, cos) = (TAU * turns * u).sin_cos();
                let w = TAU * turns * du;
                let radius = 1. + radial_change * u;
                let dr = radial_change * du;
                let q = add(scale(*x, cos), scale(*y, sin));
                let q1 = add(scale(*x, -sin), scale(*y, cos));
                let cycle = [q, q1, scale(q, -1.), scale(q1, -1.)];
                let mut jet = vec![self.point(t)?];
                for k in 1..=order {
                    let a = scale(cycle[k % 4], w.powi(k as i32));
                    let b = scale(cycle[(k - 1) % 4], w.powi(k as i32 - 1));
                    let mut d = add(scale(a, radius), scale(b, k as f64 * dr));
                    if k == 1 {
                        d = add(d, scale(*rise, du));
                    }
                    jet.push(checked(d)?);
                }
                Ok(jet)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64, tol: f64) {
        assert!((a - b).abs() <= tol, "{a} != {b}");
    }

    #[test]
    fn fifth_derivative_of_polynomial() {
        let mut points = vec![[0.; 3]; 6];
        points[5][0] = 1.;
        let curve = NurbsCurve::bezier(points).unwrap();
        let d = curve.derivative_jet(0.5, 5, KnotSide::Right).unwrap();
        for (row, expected) in d.iter().zip([0.03125, 0.3125, 2.5, 15., 60., 120.]) {
            near(row[0], expected, 1e-12);
        }
    }

    #[test]
    fn rational_linear_curve_has_nonzero_higher_derivatives() {
        // x(t) = 2t/(1+t), unlike a polynomial degree-one curve.
        let curve = NurbsCurve::new(
            1,
            vec![[0.; 3], [1., 0., 0.]],
            vec![1., 2.],
            vec![0., 0., 1., 1.],
        )
        .unwrap();
        let d = curve.derivative_jet(0.25, 5, KnotSide::Right).unwrap();
        near(d[0][0], 0.4, 1e-14);
        let mut factorial = 1.;
        for (k, row) in d.iter().enumerate().skip(1) {
            factorial *= k as f64;
            let sign = if k % 2 == 1 { 1. } else { -1. };
            near(
                row[0],
                2. * sign * factorial / 1.25_f64.powi(k as i32 + 1),
                1e-10,
            );
        }
    }

    #[test]
    fn interior_knot_and_reversed_trim_sides() {
        let curve =
            NurbsCurve::polyline(vec![[0., 0., 0.], [1., 0., 0.], [1., 2., 0.]], false).unwrap();
        let left = curve.derivative_jet(0.5, 1, KnotSide::Left).unwrap();
        let right = curve.derivative_jet(0.5, 1, KnotSide::Right).unwrap();
        assert_eq!(left[0], right[0]);
        assert_eq!(left[1], [2., 0., 0.]);
        assert_eq!(right[1], [0., 4., 0.]);
        let trimmed = CurveGeometry::nurbs(curve)
            .subcurve(0.5, 1.)
            .unwrap()
            .reversed();
        assert_eq!(
            trimmed.derivative_jet(1., 1, KnotSide::Right).unwrap()[1],
            [0., -2., 0.]
        );
    }

    #[test]
    fn native_and_normalized_chain_rule() {
        let c = NurbsCurve::new(
            1,
            vec![[0.; 3], [8., 0., 0.]],
            vec![1.; 2],
            vec![2., 2., 6., 6.],
        )
        .unwrap();
        assert_eq!(c.derivative_jet(4., 1, KnotSide::Right).unwrap()[1][0], 2.);
        let reversed = CurveGeometry::nurbs(c).reversed();
        assert_eq!(
            reversed.derivative_jet(0.5, 1, KnotSide::Left).unwrap()[1][0],
            -8.
        );
    }

    #[test]
    fn periodic_seam_inward_derivatives_match_when_continuous() {
        let c = NurbsCurve::uniform(
            vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
            3,
            true,
        )
        .unwrap();
        let [a, b] = c.domain();
        let lo = c.derivative_jet(a, 2, KnotSide::Right).unwrap();
        let hi = c.derivative_jet(b, 2, KnotSide::Left).unwrap();
        for (l, h) in lo.iter().zip(hi) {
            for (x, y) in l.iter().zip(h) {
                near(*x, y, 1e-11);
            }
        }
    }

    #[test]
    fn translation_and_scale_of_polynomial_derivative() {
        for (offset, step) in [(1e12, 1.), (0., 1e-100), (0., 1e100)] {
            let c = NurbsCurve::bezier(vec![
                [offset, 0., 0.],
                [offset + step, 0., 0.],
                [offset + 2. * step, 0., 0.],
            ])
            .unwrap();
            let d = c.derivative_jet(0.5, 5, KnotSide::Right).unwrap();
            near(d[1][0] / step, 2., 1e-12);
            assert!(d[2][0].abs() / step <= 1e-12);
        }
    }

    #[test]
    fn helix_normalized_jet_agrees_with_existing_low_order() {
        let c = CurveGeometry::helix([0.; 3], [2., 0., 0.], [0., 2., 0.], [0., 0., 3.], 1.5, 0.3)
            .unwrap()
            .subcurve(0.2, 0.9)
            .unwrap()
            .reversed();
        let d = c.derivative_jet(0.4, 5, KnotSide::Right).unwrap();
        let old = c.derivatives(0.4).unwrap();
        for (a, b) in d.iter().zip(old) {
            for (x, y) in a.iter().zip(b) {
                near(*x, y, 1e-10);
            }
        }
        assert!(d[5].iter().all(|x| x.is_finite()));
    }

    #[test]
    fn invalid_order_and_parameter_refused() {
        let c = NurbsCurve::bezier(vec![[0.; 3], [1., 0., 0.]]).unwrap();
        assert!(c.derivative_jet(0.5, 6, KnotSide::Right).is_err());
        assert!(c.derivative_jet(f64::NAN, 2, KnotSide::Left).is_err());
        assert!(c.derivative_jet(-0.1, 2, KnotSide::Left).is_err());
        assert_eq!(c.derivative_jet(0.5, 0, KnotSide::Right).unwrap().len(), 1);
    }
}
