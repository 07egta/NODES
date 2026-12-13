//! Transactional NURBS handle editing. No picking, display approximation,
//! graph mutation or history is performed here. Handle IDs are zero-based.
use super::{CurveGeometry, NurbsCurve, Point3, R, check_t, span, stopped};
use crate::model::Curve;
use std::collections::{BTreeMap, BTreeSet};

mod soft;
pub use soft::SoftMove;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlPoint {
    pub position: Point3,
    /// Curve weights use the current common normalized gauge.
    pub weight: f64,
}

/// Logical control net. A periodic duplicate is not a second editable handle.
/// For surfaces the layout is U-major, index = u * dimensions[1] + v.
#[derive(Clone, Debug, PartialEq)]
pub struct ControlNet {
    pub points: Vec<ControlPoint>,
    pub edges: Vec<[usize; 2]>,
    pub dimensions: [usize; 2],
    pub wraps_u: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlEdit {
    pub index: usize,
    pub delta: Point3,
    pub weight: Option<f64>,
}

impl ControlEdit {
    pub fn translation(index: usize, delta: Point3) -> Self {
        Self {
            index,
            delta,
            weight: None,
        }
    }

    pub fn reweight(index: usize, weight: f64) -> Self {
        Self {
            index,
            delta: [0.; 3],
            weight: Some(weight),
        }
    }
}

impl ControlNet {
    pub(crate) fn new(points: Vec<ControlPoint>, dimensions: [usize; 2], wraps_u: bool) -> Self {
        let [nu, nv] = dimensions;
        let mut edges = Vec::new();
        for u in 0..nu {
            for v in 0..nv {
                let i = u * nv + v;
                if v + 1 < nv {
                    edges.push([i, i + 1]);
                }
                if u + 1 < nu {
                    edges.push([i, i + nv]);
                } else if wraps_u && nu > 2 {
                    edges.push([i, v]);
                }
            }
        }
        Self {
            points,
            edges,
            dimensions,
            wraps_u,
        }
    }

    fn checked_dimensions(&self) -> R<[usize; 2]> {
        let [nu, nv] = self.dimensions;
        if nu == 0 || nv == 0 || nu.checked_mul(nv) != Some(self.points.len()) {
            return Err("制御格子の次元が無効です。".into());
        }
        Ok(self.dimensions)
    }

    /// Fixed U, varying V.
    pub fn at_u(&self, u: usize) -> R<Vec<usize>> {
        let [nu, nv] = self.checked_dimensions()?;
        if u >= nu {
            return Err("U 制御点列が範囲外です。".into());
        }
        Ok((u * nv..(u + 1) * nv).collect())
    }

    /// Fixed V, varying U.
    pub fn at_v(&self, v: usize) -> R<Vec<usize>> {
        let [nu, nv] = self.checked_dimensions()?;
        if v >= nv {
            return Err("V 制御点列が範囲外です。".into());
        }
        Ok((0..nu).map(|u| u * nv + v).collect())
    }
}

/// Validate the entire batch before editing. Duplicate identical requests are
/// idempotent, conflicting duplicates fail; fixed handles cannot be changed.
pub(crate) fn prepare(
    net: &ControlNet,
    edits: &[ControlEdit],
    fixed: &[usize],
) -> R<BTreeMap<usize, ControlEdit>> {
    let fixed: BTreeSet<_> = fixed.iter().copied().collect();
    if fixed.iter().any(|i| *i >= net.points.len()) {
        return Err("固定制御点が範囲外です。".into());
    }
    let mut map = BTreeMap::new();
    for &edit in edits {
        let p = net.points.get(edit.index).ok_or("制御点が範囲外です。")?;
        if edit.delta.iter().any(|v| !v.is_finite())
            || edit.weight.is_some_and(|w| !w.is_finite() || w <= 0.)
        {
            return Err("制御点の移動量または重みが無効です。".into());
        }
        if let Some(old) = map.insert(edit.index, edit)
            && old != edit
        {
            return Err("同じ制御点への編集が競合しています。".into());
        }
        if fixed.contains(&edit.index)
            && (edit.delta != [0.; 3] || edit.weight.is_some_and(|w| w != p.weight))
        {
            return Err("固定制御点は変更できません。".into());
        }
    }
    map.retain(|&i, e| e.delta != [0.; 3] || e.weight.is_some_and(|w| w != net.points[i].weight));
    Ok(map)
}

pub(crate) fn translated(p: Point3, delta: Point3) -> R<Point3> {
    let result = std::array::from_fn(|i| p[i] + delta[i]);
    if result
        .iter()
        .enumerate()
        .any(|(i, x)| !x.is_finite() || (delta[i] != 0. && *x == p[i]))
    {
        return Err("制御点の移動を有限精度で表現できません。".into());
    }
    Ok(result)
}

/// Greville abscissa (a display/edit handle, not an interpolation constraint).
pub(crate) fn greville(knots: &[f64], degree: usize, i: usize) -> R<f64> {
    let mut mean = knots[i + 1];
    for (j, &k) in knots[i + 1..=i + degree].iter().skip(1).enumerate() {
        let t = 1. / (j + 2) as f64;
        let difference = k - mean;
        mean = if difference.is_finite() {
            mean + t * difference
        } else {
            (1. - t) * mean + t * k
        };
    }
    if mean.is_finite() {
        Ok(mean)
    } else {
        Err("編集点の節点平均が無効です。".into())
    }
}

/// Minimum Euclidean-norm displacement of the unlocked controls to move one
/// evaluated point by delta. Rational basis coefficients are supplied by the
/// existing evaluator; weights and knots remain unchanged.
pub(crate) fn point_displacements(
    coefficients: &[(usize, f64)],
    delta: Point3,
    fixed: &[usize],
) -> R<Vec<ControlEdit>> {
    if delta.iter().any(|v| !v.is_finite()) {
        return Err("編集点の移動量が無効です。".into());
    }
    if delta == [0.; 3] {
        return Ok(Vec::new());
    }
    let fixed: BTreeSet<_> = fixed.iter().copied().collect();
    let sum: f64 = coefficients
        .iter()
        .filter(|(i, _)| !fixed.contains(i))
        .map(|(_, a)| a * a)
        .sum();
    if !sum.is_finite() || sum < 1e-24 {
        return Err("固定点または基底の影響が小さすぎて編集点を移動できません。".into());
    }
    Ok(coefficients
        .iter()
        .filter(|(i, a)| *a > 0. && !fixed.contains(i))
        .map(|&(i, a)| ControlEdit::translation(i, delta.map(|x| x * (a / sum))))
        .collect())
}

pub(crate) fn verify_point(before: Point3, after: Point3, delta: Point3) -> R<()> {
    let target = translated(before, delta)?;
    if target.iter().enumerate().any(|(i, x)| {
        let tol = 64. * f64::EPSILON * x.abs().max(before[i].abs()) + 1e-9 * delta[i].abs();
        !after[i].is_finite() || (after[i] - x).abs() > tol
    }) {
        return Err("編集点の目標位置を精度内で実現できません。".into());
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurveEditPoint {
    pub control: usize,
    /// Native knot parameter, not normalized or arc-length parameter.
    pub parameter: f64,
    pub position: Point3,
}

impl NurbsCurve {
    fn logical_count(&self) -> R<usize> {
        let n = self.h.len();
        if !self.periodic {
            return Ok(n);
        }
        let unique = n - self.degree;
        if unique <= self.degree || self.h[..self.degree] != self.h[unique..] {
            return Err("周期曲線の制御点の対応が不整合です。".into());
        }
        Ok(unique)
    }

    pub fn control_net(&self) -> R<ControlNet> {
        let n = self.logical_count()?;
        let points: Vec<_> = self.h[..n]
            .iter()
            .map(|h| ControlPoint {
                position: [h[0] / h[3], h[1] / h[3], h[2] / h[3]],
                weight: h[3],
            })
            .collect();
        if points.iter().any(|p| {
            p.position.iter().any(|x| !x.is_finite()) || !p.weight.is_finite() || p.weight <= 0.
        }) {
            return Err("NURBS の制御点が無効です。".into());
        }
        Ok(ControlNet::new(points, [n, 1], self.periodic))
    }

    /// An all-or-nothing operation. Only the selected homogeneous controls
    /// change for moves; periodic aliases receive the identical update.
    /// Reweighting may rescale all weights by a common factor (same locus).
    pub fn edit_controls(&self, edits: &[ControlEdit], fixed: &[usize]) -> R<Self> {
        let net = self.control_net()?;
        let map = prepare(&net, edits, fixed)?;
        if map.is_empty() {
            return Ok(self.clone());
        }
        let mut points = net.points;
        let mut reweight = false;
        for (&i, e) in &map {
            points[i].position = translated(points[i].position, e.delta)?;
            if let Some(w) = e.weight
                && w != points[i].weight
            {
                points[i].weight = w;
                reweight = true;
            }
        }
        let max = points.iter().map(|p| p.weight).fold(0., f64::max);
        if points.iter().any(|p| p.weight / max < 1e-12) {
            return Err("NURBS の重みの比が大きすぎます。".into());
        }
        let divisor = if reweight { max } else { 1. };
        let fixed: BTreeSet<_> = fixed.iter().copied().collect();
        let mut out = self.clone();
        let n = points.len();
        for (raw, h) in out.h.iter_mut().enumerate() {
            let i = raw % n;
            let p = points[i];
            let w = p.weight / divisor;
            if !map.contains_key(&i) && divisor == 1. {
                continue;
            }
            let original = self.h[raw];
            let changed_weight = original[3] != p.weight;
            let e = map.get(&i);
            let mut xyz = [0.; 3];
            for (axis, value) in xyz.iter_mut().enumerate() {
                let moved = e.is_some_and(|e| e.delta[axis] != 0.);
                *value = if !moved && !changed_weight {
                    original[axis] / divisor
                } else {
                    p.position[axis] * w
                };
                let projected = *value / w;
                let target = p.position[axis];
                if !value.is_finite()
                    || !projected.is_finite()
                    || (target != 0. && *value == 0.)
                    || (fixed.contains(&i) && projected != target)
                    || (projected - target).abs() > 8. * f64::EPSILON * target.abs()
                {
                    return Err("制御点の同次座標を精度内で表現できません。".into());
                }
            }
            *h = [xyz[0], xyz[1], xyz[2], w];
        }
        Ok(out)
    }

    pub fn edit_points(&self) -> R<Vec<CurveEditPoint>> {
        let [a, b] = self.domain();
        let mut result = Vec::new();
        for i in 0..self.logical_count()? {
            let mut t = greville(&self.knots, self.degree, i)?;
            if self.periodic {
                t = a + (t - a).rem_euclid(b - a);
                if t == b {
                    t = a;
                }
            }
            if t >= a && t <= b {
                result.push(CurveEditPoint {
                    control: i,
                    parameter: t,
                    position: self.point(t)?,
                });
            }
        }
        Ok(result)
    }

    /// Move an evaluated point at a native parameter using the existing
    /// rational evaluator. The input curve remains unchanged on failure.
    pub fn move_edit_point(&self, t: f64, delta: Point3, fixed: &[usize]) -> R<Self> {
        let [a, b] = self.domain();
        check_t(t, a, b)?;
        let n = self.logical_count()?;
        if fixed.iter().any(|&i| i >= n) {
            return Err("固定制御点が範囲外です。".into());
        }
        let before = self.point(t)?;
        let coefficients = self.edit_coefficients(t, n)?;
        let edits = point_displacements(&coefficients, delta, fixed)?;
        let out = self.edit_controls(&edits, fixed)?;
        verify_point(before, out.point(t)?, delta)?;
        Ok(out)
    }

    fn edit_coefficients(&self, t: f64, n: usize) -> R<Vec<(usize, f64)>> {
        let s = span(self.degree, self.h.len(), &self.knots, t);
        let logical: BTreeSet<_> = (s - self.degree..=s).map(|i| i % n).collect();
        // Evaluate scalar indicator fields with identical weights/knots. This
        // reuses the exact point evaluator without duplicating its recurrence.
        let mut indicator = self.clone();
        for h in &mut indicator.h {
            h[..3].fill(0.);
        }
        let mut coefficients = Vec::with_capacity(logical.len());
        for i in logical {
            indicator.h[i][0] = indicator.h[i][3];
            if i + n < indicator.h.len() {
                indicator.h[i + n][0] = indicator.h[i + n][3];
            }
            let coefficient = indicator.point(t)?[0];
            if !(0.0..=1.0 + 8. * f64::EPSILON).contains(&coefficient) {
                return Err("編集点の基底係数が無効です。".into());
            }
            coefficients.push((i, coefficient));
            indicator.h[i][0] = 0.;
            if i + n < indicator.h.len() {
                indicator.h[i + n][0] = 0.;
            }
        }
        Ok(coefficients)
    }
}

impl CurveGeometry {
    pub fn control_net(&self) -> R<ControlNet> {
        self.as_nurbs()
            .ok_or("NURBS 曲線のみ制御点編集に対応しています。")?
            .control_net()
    }

    pub fn edit_controls(&self, edits: &[ControlEdit], fixed: &[usize]) -> R<Self> {
        let n = self
            .as_nurbs()
            .ok_or("NURBS 曲線のみ制御点編集に対応しています。")?;
        Self::nurbs_on_interval(n.edit_controls(edits, fixed)?, self.domain())
    }

    pub fn edit_points(&self) -> R<Vec<CurveEditPoint>> {
        let n = self
            .as_nurbs()
            .ok_or("NURBS 曲線のみ制御点編集に対応しています。")?;
        let [a, b] = self.domain();
        let mut points = n.edit_points()?;
        points.retain(|p| p.parameter >= a.min(b) && p.parameter <= a.max(b));
        points.sort_by(|x, y| x.parameter.total_cmp(&y.parameter));
        if a > b {
            points.reverse();
        }
        Ok(points)
    }

    pub fn move_edit_point(&self, t: f64, delta: Point3, fixed: &[usize]) -> R<Self> {
        let [a, b] = self.domain();
        check_t(t, a.min(b), a.max(b))?;
        let n = self
            .as_nurbs()
            .ok_or("NURBS 曲線のみ制御点編集に対応しています。")?;
        Self::nurbs_on_interval(n.move_edit_point(t, delta, fixed)?, self.domain())
    }
}

impl Curve {
    fn edited_nurbs_value(
        &self,
        geometry: CurveGeometry,
        segments: usize,
        stop: &dyn Fn() -> bool,
    ) -> R<Self> {
        stopped(stop)?;
        if self.geometry.as_ref() == Some(&geometry) {
            return Ok(self.clone());
        }
        let closed = geometry.closed()?;
        let points = geometry.preview(segments, stop)?;
        if points.len() < 2 {
            return Err("曲線の表示点が不足しています。".into());
        }
        stopped(stop)?;
        Ok(Self {
            points,
            closed,
            geometry: Some(geometry),
        })
    }

    /// Regenerate the existing display cache only after an exact edit succeeds.
    /// Never reinterpret a legacy display polyline as an editable smooth spline.
    pub fn edit_nurbs_controls(
        &self,
        edits: &[ControlEdit],
        fixed: &[usize],
        segments: usize,
        stop: &dyn Fn() -> bool,
    ) -> R<Self> {
        stopped(stop)?;
        let geometry = self
            .geometry
            .as_ref()
            .ok_or("厳密なNURBS曲線が必要です。")?;
        self.edited_nurbs_value(geometry.edit_controls(edits, fixed)?, segments, stop)
    }

    pub fn move_nurbs_edit_point(
        &self,
        t: f64,
        delta: Point3,
        fixed: &[usize],
        segments: usize,
        stop: &dyn Fn() -> bool,
    ) -> R<Self> {
        stopped(stop)?;
        let geometry = self
            .geometry
            .as_ref()
            .ok_or("厳密なNURBS曲線が必要です。")?;
        self.edited_nurbs_value(geometry.move_edit_point(t, delta, fixed)?, segments, stop)
    }
}
