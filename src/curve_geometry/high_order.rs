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

fn origin_of(anchor: Homogeneous) -> R<Point3> {
    checked([
        anchor[0] / anchor[3],
        anchor[1] / anchor[3],
        anchor[2] / anchor[3],
    ])
}

fn centered_control(h: Homogeneous, origin: Point3) -> R<Homogeneous> {
    finite_h([
        (-origin[0]).mul_add(h[3], h[0]),
        (-origin[1]).mul_add(h[3], h[1]),
        (-origin[2]).mul_add(h[3], h[2]),
        h[3],
    ])
}

/// The point-only part of the unit quadratic jet, prepared once per search.
pub(super) struct UnitQuadraticPoint {
    origin: Point3,
    controls: [Homogeneous; 3],
}

impl UnitQuadraticPoint {
    pub(super) fn new([a, b, c]: [Homogeneous; 3]) -> R<Self> {
        let origin = origin_of(a)?;
        Ok(Self {
            origin,
            controls: [
                centered_control(a, origin)?,
                centered_control(b, origin)?,
                centered_control(c, origin)?,
            ],
        })
    }

    pub(super) fn point(&self, t: f64) -> R<Point3> {
        check_t(t, 0., 1.)?;
        let [a, b, c] = self.controls;
        let s = 1. - t;
        // Match local_value's degree-two interpolation order.
        let mix = |left: Homogeneous, right: Homogeneous| {
            finite_h(std::array::from_fn(|i| s * left[i] + t * right[i]))
        };
        let bc = mix(b, c)?;
        let ab = mix(a, b)?;
        let [x, y, z, w] = mix(ab, bc)?;
        if !(w > 0. && w.is_finite()) {
            return Err("NURBS の射影重みが無効です。".into());
        }
        checked(add(self.origin, checked([x / w, y / w, z / w])?))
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

// Pick a numerically useful local origin for highly unequal active weights.
// Use the existing de Boor recurrence on four independent weight contributions
// at a time; this does not alter knot selection, interpolation or basis math.
fn jet_anchor(controls: &[Homogeneous], knots: &[f64], first: usize, t: f64) -> R<usize> {
    let mut min_weight = f64::INFINITY;
    let mut max_weight = 0.0_f64;
    for h in controls {
        min_weight = min_weight.min(h[3]);
        max_weight = max_weight.max(h[3]);
    }
    // Retain the original inexpensive origin for well-scaled weights.
    if max_weight <= 1024. * min_weight {
        return Ok(0);
    }
    let p = controls.len() - 1;
    let mut best = -1.;
    let mut anchor = 0;
    for start in (0..controls.len()).step_by(4) {
        let mut contributions: LocalNet = [[0.; 4]; MAX_DEGREE + 1];
        let count = (controls.len() - start).min(4);
        for (offset, h) in controls[start..start + count].iter().enumerate() {
            contributions[start + offset][offset] = h[3];
        }
        let values = local_value(contributions, knots, first, p, 0, t)?;
        for (offset, &value) in values.iter().take(count).enumerate() {
            if value > best {
                best = value;
                anchor = start + offset;
            }
        }
    }
    Ok(anchor)
}

fn centered_net(controls: &[Homogeneous], anchor: usize) -> R<(Point3, LocalNet)> {
    let h = controls[anchor];
    let origin = checked([h[0] / h[3], h[1] / h[3], h[2] / h[3]])?;
    let mut net: LocalNet = [[0.; 4]; MAX_DEGREE + 1];
    for (slot, h) in net.iter_mut().zip(controls) {
        *slot = finite_h([
            (-origin[0]).mul_add(h[3], h[0]),
            (-origin[1]).mul_add(h[3], h[1]),
            (-origin[2]).mul_add(h[3], h[2]),
            h[3],
        ])?;
    }
    Ok((origin, net))
}

/// Active span for a jet in the supplied knot chart. On the left side an
/// interior knot selects the span ending there.
fn jet_span_in(p: usize, n: usize, k: &[f64], t: f64, side: KnotSide) -> R<usize> {
    let [a, b] = [k[p], k[n]];
    check_t(t, a, b)?;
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

/// Evaluate a rational curve directly in the supplied knot chart. The fixed
/// array is scratch storage: only rows 0 through `order` are populated.
pub(super) fn rational_jet(
    p: usize,
    k: &[f64],
    controls: &[[f64; 4]],
    t: f64,
    order: usize,
    side: KnotSide,
) -> R<[Point3; MAX_CURVE_DERIVATIVE + 1]> {
    validate_order(order)?;
    let n = controls.len();
    if p > MAX_DEGREE || n <= p || k.len() != n + p + 1 {
        return Err("NURBS の微分ノット区間が無効です。".into());
    }
    let s = jet_span_in(p, n, k, t, side)?;
    let first = s - p;

    // Center on the dominant active rational contribution when weights
    // differ greatly. In particular, a tiny derivative next to a heavily
    // weighted end no longer subtracts two almost equal order-one terms.
    let active = &controls[first..=s];
    let anchor = jet_anchor(active, k, first, t)?;
    let (origin, mut net) = centered_net(active, anchor).or_else(|err| {
        if anchor == 0 {
            Err(err)
        } else {
            // A different origin may exceed the representable spatial
            // range; retain the old origin in that case.
            centered_net(active, 0)
        }
    })?;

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
    let mut result = [[0.; 3]; ROWS];
    for r in 0..=order {
        let mut c = [hjet[r][0], hjet[r][1], hjet[r][2]];
        for (j, h) in hjet.iter().enumerate().take(r + 1).skip(1) {
            let binomial = BINOMIAL[r][j];
            let coeff = binomial * h[3];
            for (axis, x) in c.iter_mut().enumerate() {
                let previous = result[r - j][axis];
                if previous == 0. || h[3] == 0. {
                    continue;
                }
                *x = if coeff.is_finite() {
                    (-coeff).mul_add(previous, *x)
                } else {
                    // W^(j) can be finite while binomial * W^(j)
                    // overflows. Multiply the smaller spatial term first
                    // instead of creating infinity (or infinity * zero).
                    (-h[3]).mul_add(binomial * previous, *x)
                };
            }
        }
        result[r] = checked(c.map(|x| x / w))?;
    }
    result[0] = checked(add(origin, result[0]))?;
    Ok(result)
}

impl NurbsCurve {
    fn jet_span(&self, t: f64, side: KnotSide) -> R<usize> {
        jet_span_in(self.degree, self.h.len(), &self.knots, t, side)
    }
    /// Returns C, C', ..., C^(order) in the native knot parameter.
    /// The result evaluates the mathematical NURBS using binary64 arithmetic;
    /// it is not an interval-certified enclosure or a mesh approximation.
    /// Derivatives above the polynomial degree can be nonzero for rational curves.
    pub fn derivative_jet(&self, t: f64, order: usize, side: KnotSide) -> R<Vec<Point3>> {
        let jet = rational_jet(self.degree, &self.knots, &self.h, t, order, side)?;
        Ok(jet[..=order].to_vec())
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
        if let Some(jet) = self.full_quadratic_unit_jet(t, order) {
            // A complete Bézier chart has no interior knot to choose a side at.
            return Ok(jet?[..=order].to_vec());
        }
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

    fn relative(actual: f64, expected: f64, tol: f64) {
        assert!(
            actual.is_finite() && (actual - expected).abs() <= tol * expected.abs(),
            "{actual:e} != {expected:e}"
        );
    }

    #[test]
    fn extreme_weight_linear_jet_matches_closed_form_at_both_ends() {
        let eps = 1e-12_f64;
        for weights in [[eps, 1.], [1., eps]] {
            let curve = NurbsCurve::new(
                1,
                vec![[0.; 3], [1., 0., 0.]],
                weights.to_vec(),
                vec![0., 0., 1., 1.],
            )
            .unwrap();
            for t in [0., eps, 0.25, 0.5, 1. - eps, 1.] {
                let w = (1. - t) * weights[0] + t * weights[1];
                let dw = weights[1] - weights[0];
                let jet = curve.derivative_jet(t, 5, KnotSide::Right).unwrap();
                near(jet[0][0], t * weights[1] / w, 2e-15);
                let mut expected = weights[0] * weights[1] / (w * w);
                for (order, row) in jet.iter().enumerate().skip(1) {
                    if order > 1 {
                        expected *= -(order as f64) * dw / w;
                    }
                    relative(row[0], expected, 2e-11);
                    assert_eq!([row[1], row[2]], [0., 0.]);
                }
            }
        }
    }

    #[test]
    fn dominant_anchor_can_be_outside_first_four_controls() {
        let eps = 1e-12;
        let points = (0..6).map(|i| [f64::from(i), 0., 0.]).collect();
        let mut weights = vec![eps; 6];
        weights[5] = 1.;
        let curve =
            NurbsCurve::new(5, points, weights, [vec![0.; 6], vec![1.; 6]].concat()).unwrap();
        let jet = curve.derivative_jet(1., 2, KnotSide::Right).unwrap();
        assert_eq!(jet[0], [5., 0., 0.]);
        relative(jet[1][0], 5. * eps, 2e-11);
        relative(jet[2][0], -50. * eps * (1. - eps), 2e-11);
    }

    fn weighted_kink(eps: f64) -> NurbsCurve {
        NurbsCurve::new(
            2,
            vec![
                [0.; 3],
                [0.5, 0., 0.],
                [1., 0., 0.],
                [2., 0., 0.],
                [3., 0., 0.],
            ],
            vec![eps, eps, 1., eps, eps],
            vec![0., 0., 0., 0.5, 0.5, 1., 1., 1.],
        )
        .unwrap()
    }

    #[test]
    fn extreme_weight_repeated_knot_keeps_one_sided_jets() {
        let eps = 1e-12;
        let curve = weighted_kink(eps);
        let left = curve.derivative_jet(0.5, 2, KnotSide::Left).unwrap();
        let right = curve.derivative_jet(0.5, 2, KnotSide::Right).unwrap();
        assert_eq!(left[0], [1., 0., 0.]);
        assert_eq!(right[0], left[0]);
        relative(left[1][0], 2. * eps, 2e-11);
        relative(right[1][0], 4. * eps, 2e-11);
        relative(left[2][0], -16. * eps * (1. - eps), 2e-11);
        relative(right[2][0], 32. * eps * (1. - eps), 2e-11);
    }

    #[test]
    fn weighted_kink_jets_agree_with_point_differences_inside_spans() {
        let curve = weighted_kink(1e-4);
        let h = 1e-5;
        // Never cross the repeated knot with a centered finite difference.
        for t in [0.2, 0.49, 0.51, 0.8] {
            let lo = curve.point(t - h).unwrap()[0];
            let mid = curve.point(t).unwrap()[0];
            let hi = curve.point(t + h).unwrap()[0];
            let jet = curve.derivative_jet(t, 2, KnotSide::Right).unwrap();
            near(jet[0][0], mid, 2e-15);
            near(jet[1][0], (hi - lo) / (2. * h), 1e-7);
            near(jet[2][0], ((hi - mid) - (mid - lo)) / (h * h), 1e-5);
        }
    }

    #[test]
    fn finite_rational_jet_survives_overflowing_binomial_coefficient() {
        let span = 3e-309;
        // W' = -0.5 / span is finite, but 2 * W' is not.
        // Test both an identically zero curve and a nonzero tiny coordinate.
        for delta in [0., 1e-310] {
            let curve = NurbsCurve::new(
                1,
                vec![[0.; 3], [delta, 0., 0.]],
                vec![1., 0.5],
                vec![0., 0., span, span],
            )
            .unwrap();
            let jet = curve.derivative_jet(0., 2, KnotSide::Right).unwrap();
            let first = (0.5 * delta) / span;
            let second = first / span;
            relative(jet[1][0], first, 2e-12);
            relative(jet[2][0], second, 2e-12);
            assert_eq!([jet[2][1], jet[2][2]], [0., 0.]);
        }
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
