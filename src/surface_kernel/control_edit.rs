//! Exact tensor-product control editing, with explicit closed-U seam protection.
use super::{
    Geometry, NurbsSurface, Point3, R, Surface, SurfaceValue, basis, check_cancel, fail,
    normalized_axis_chart, sub, support_window, uv,
};
use crate::curve_geometry::control_edit::{
    ControlEdit, ControlNet, ControlPoint, SoftMove, greville, point_displacements, prepare,
    translated, verify_point,
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceEditPoint {
    pub control: usize,
    /// Normalized surface parameters.
    pub uv: [f64; 2],
    pub position: Point3,
}

impl NurbsSurface {
    fn logical_u_count(&self) -> R<usize> {
        if !self.closed_u {
            return Ok(self.nu);
        }
        let end = (self.nu - 1) * self.nv;
        if self.points[..self.nv] != self.points[end..]
            || self.weights[..self.nv] != self.weights[end..]
        {
            return fail("閉じた曲面の継ぎ目制御点または重みが一致していません。");
        }
        Ok(self.nu - 1)
    }

    pub fn control_net(&self) -> R<ControlNet> {
        let nu = self.logical_u_count()?;
        let n = nu * self.nv;
        let points = self.points[..n]
            .iter()
            .zip(&self.weights[..n])
            .map(|(&position, &weight)| ControlPoint { position, weight })
            .collect();
        Ok(ControlNet::new(points, [nu, self.nv], self.closed_u))
    }

    // A clamped closed-U curve is not a periodic B-spline with a duplicated
    // degree-wide tail. Protect both endpoint support bands, including weights.
    fn seam_support(&self, u: usize) -> bool {
        self.closed_u && (u <= self.pu || u >= self.nu - 1 - self.pu)
    }

    fn check_seam(&self, net: &ControlNet, map: &BTreeMap<usize, ControlEdit>) -> R<()> {
        let Some(first) = map.values().find(|e| self.seam_support(e.index / self.nv)) else {
            return Ok(());
        };
        // A single common translation of all endpoint support controls
        // preserves the old boundary position relation and derivatives.
        // Do not implicitly move unselected or fixed neighbours.
        let delta = first.delta;
        for (i, p) in net.points.iter().enumerate() {
            if self.seam_support(i / self.nv) {
                let Some(e) = map.get(&i) else {
                    return fail("継ぎ目の支持制御点は同じ移動量で一括編集してください。");
                };
                if e.delta != delta || e.weight.is_some_and(|w| w != p.weight) {
                    return fail("継ぎ目では支持制御点の一括移動のみ対応しています。");
                }
            }
        }
        Ok(())
    }

    // Even a common mathematical translation can lose small local features
    // when rounded at a large world coordinate. Check adjacent control
    // differences across both endpoint support bands before accepting it.
    fn verify_seam_translation(&self, net: &ControlNet, points: &[Point3]) -> R<()> {
        for &[a, b] in &net.edges {
            if self.seam_support(a / self.nv) && self.seam_support(b / self.nv) {
                let before = sub(self.points[b], self.points[a]);
                let after = sub(points[b], points[a]);
                for (old, new) in before.into_iter().zip(after) {
                    if (old - new).abs() > 1e-10 * old.abs() {
                        return fail("継ぎ目の制御点間隔を維持できない移動です。");
                    }
                }
            }
        }
        Ok(())
    }

    /// Edit the exact grid, then validate it with the existing constructor.
    /// The duplicate seam row follows its logical handle; the flag is retained.
    /// On closed-U surfaces, arbitrary edits of the endpoint support bands
    /// are refused rather than turning a smooth seam into a kink.
    pub fn edit_controls(&self, edits: &[ControlEdit], fixed: &[usize]) -> R<Self> {
        let net = self.control_net()?;
        let map = prepare(&net, edits, fixed)?;
        if map.is_empty() {
            return Ok(self.clone());
        }
        self.check_seam(&net, &map)?;
        let mut points = self.points.clone();
        let mut weights = self.weights.clone();
        let count = net.points.len();
        for (&i, e) in &map {
            let p = translated(points[i], e.delta)?;
            let w = e.weight.unwrap_or(weights[i]);
            points[i] = p;
            weights[i] = w;
            if self.closed_u && i < self.nv {
                points[i + count] = p;
                weights[i + count] = w;
            }
        }
        if self.closed_u {
            self.verify_seam_translation(&net, &points)?;
        }
        let mut edited = Self::new(
            self.nu,
            self.nv,
            self.pu,
            self.pv,
            self.ku.clone(),
            self.kv.clone(),
            points,
            weights,
        )?;
        edited.closed_u = self.closed_u;
        Ok(edited)
    }

    pub fn edit_points(&self) -> R<Vec<SurfaceEditPoint>> {
        let nu = self.logical_u_count()?;
        let [[ua, ub], [va, vb]] = self.native_domain();
        let us: Vec<_> = (0..nu)
            .map(|i| greville(&self.ku, self.pu, i).map(|t| ((t - ua) / (ub - ua)).clamp(0., 1.)))
            .collect::<R<_>>()?;
        let vs: Vec<_> = (0..self.nv)
            .map(|i| greville(&self.kv, self.pv, i).map(|t| ((t - va) / (vb - va)).clamp(0., 1.)))
            .collect::<R<_>>()?;
        let mut result = Vec::with_capacity(nu * self.nv);
        for (i, &u) in us.iter().enumerate() {
            for (j, &v) in vs.iter().enumerate() {
                result.push(SurfaceEditPoint {
                    control: i * self.nv + j,
                    uv: [u, v],
                    position: self.evaluate(u, v)?.point,
                });
            }
        }
        Ok(result)
    }

    /// Move one evaluated surface point without changing degrees, weights or
    /// knot vectors. Endpoint support bands on closed-U surfaces are treated
    /// as fixed; use an explicit common control translation to move the seam.
    pub fn move_edit_point(&self, u: f64, v: f64, delta: Point3, fixed: &[usize]) -> R<Self> {
        let (u, v) = (uv(u)?, uv(v)?);
        let net = self.control_net()?;
        if fixed.iter().any(|&i| i >= net.points.len()) {
            return fail("固定制御点が範囲外です。");
        }
        let before = self.evaluate(u, v)?.point;
        let coefficients = self.edit_coefficients(u, v, net.points.len())?;
        let mut locked = fixed.to_vec();
        locked.extend((0..net.points.len()).filter(|&i| self.seam_support(i / self.nv)));
        let edits = point_displacements(&coefficients, delta, &locked)?;
        let edited = self.edit_controls(&edits, &locked)?;
        verify_point(before, edited.evaluate(u, v)?.point, delta)?;
        Ok(edited)
    }

    /// Move an evaluated point with compact falloff along the control grid.
    /// All surface knot vectors are clamped. Freezing k rows therefore
    /// preserves the entire boundary jet of order k-1, including mixed terms.
    pub fn soft_move(&self, u: f64, v: f64, motion: SoftMove, stop: &dyn Fn() -> bool) -> R<Self> {
        check_cancel(stop)?;
        let (u, v) = (uv(u)?, uv(v)?);
        let before = self.evaluate(u, v)?.point;
        let net = self.control_net()?;
        let coefficients = self.edit_coefficients(u, v, net.points.len())?;
        let layers = motion.locked_layers;
        let locked = |i: usize| {
            let (row, col) = (i / self.nv, i % self.nv);
            self.seam_support(row)
                || (!self.closed_u && row.min(self.nu - 1 - row) < layers)
                || col.min(self.nv - 1 - col) < layers
        };
        let edits = motion.edits(&net, before, &coefficients, locked, stop)?;
        let out = self.edit_controls(&edits, &[])?;
        verify_point(before, out.evaluate(u, v)?.point, motion.delta)?;
        check_cancel(stop)?;
        Ok(out)
    }

    fn edit_coefficients(&self, u: f64, v: f64, count: usize) -> R<Vec<(usize, f64)>> {
        let (mut ku, mut kv) = (None, None);
        let uc = normalized_axis_chart(&self.ku, self.nu, self.pu, u, &mut ku)?;
        let vc = normalized_axis_chart(&self.kv, self.nv, self.pv, v, &mut kv)?;
        let (bu, _) = basis(uc.knots, self.nu, self.pu, uc.t);
        let (bv, _) = basis(vc.knots, self.nv, self.pv, vc.t);
        let us = support_window(uc.knots, self.nu, self.pu, uc.t);
        let vs = support_window(vc.knots, self.nv, self.pv, vc.t);
        let mut sum = 0.;
        let mut coefficients = BTreeMap::<usize, f64>::new();
        for i in us {
            for j in vs.clone() {
                let raw = i * self.nv + j;
                let a = bu[i] * bv[j] * self.weights[raw];
                if !a.is_finite() || a < 0. {
                    return fail("曲面編集点の基底係数が無効です。");
                }
                sum += a;
                *coefficients.entry(raw % count).or_default() += a;
            }
        }
        if !sum.is_finite() || sum <= 0. {
            return fail("曲面編集点の分母が無効です。");
        }
        Ok(coefficients
            .into_iter()
            .map(|(i, a)| (i, a / sum))
            .collect())
    }
}

impl Surface {
    fn editable_nurbs(&self) -> R<&NurbsSurface> {
        match &self.0 {
            Geometry::Nurbs(n) => Ok(n),
            _ => fail("NURBS 曲面のみ制御点編集に対応しています。"),
        }
    }

    pub fn control_net(&self) -> R<ControlNet> {
        self.editable_nurbs()?.control_net()
    }

    pub fn edit_controls(&self, edits: &[ControlEdit], fixed: &[usize]) -> R<Self> {
        Ok(Self::nurbs(
            self.editable_nurbs()?.edit_controls(edits, fixed)?,
        ))
    }

    pub fn edit_points(&self) -> R<Vec<SurfaceEditPoint>> {
        self.editable_nurbs()?.edit_points()
    }

    pub fn soft_move(&self, u: f64, v: f64, motion: SoftMove, stop: &dyn Fn() -> bool) -> R<Self> {
        check_cancel(stop)?;
        if let Geometry::Plane(plane) = &self.0 {
            // Linear precision: Greville coordinates reproduce the affine UV
            // map of the original plane exactly in real arithmetic. Quartic
            // splines with dyadic knots give dyadic abscissae and leave two
            // interior rows even with all three boundary layers fixed.
            let knots = vec![0., 0., 0., 0., 0., 0.25, 0.5, 0.75, 1., 1., 1., 1., 1.];
            let axis = (0..8)
                .map(|i| knots[i + 1..=i + 4].iter().sum::<f64>() * 0.25)
                .collect::<Vec<_>>();
            let mut points = Vec::with_capacity(64);
            for &x in &axis {
                for &y in &axis {
                    points.push(plane.evaluate(x, y)?.point);
                }
            }
            let spline = NurbsSurface::new(8, 8, 4, 4, knots.clone(), knots, points, vec![1.; 64])?;
            let edited = spline.soft_move(u, v, motion, stop)?;
            if motion.delta == [0.; 3] {
                return Ok(self.clone());
            }
            let before = plane.evaluate(u, v)?.point;
            let after = edited.evaluate(u, v)?.point;
            let target = translated(before, motion.delta)?;
            for axis in 0..3 {
                let scale = plane.origin[axis]
                    .abs()
                    .max(plane.u[axis].abs())
                    .max(plane.v[axis].abs())
                    .max(target[axis].abs());
                if (after[axis] - target[axis]).abs()
                    > 128. * f64::EPSILON * scale + 1e-9 * motion.delta[axis].abs()
                {
                    return fail("平面の変形を指定精度で表現できません。");
                }
            }
            return Ok(Self::nurbs(edited));
        }
        Ok(Self::nurbs(
            self.editable_nurbs()?.soft_move(u, v, motion, stop)?,
        ))
    }

    pub fn move_edit_point(&self, u: f64, v: f64, delta: Point3, fixed: &[usize]) -> R<Self> {
        Ok(Self::nurbs(
            self.editable_nurbs()?.move_edit_point(u, v, delta, fixed)?,
        ))
    }
}

impl SurfaceValue {
    /// Rebuild the preview using the existing tessellation API before the
    /// caller commits the new value. Failure/cancellation leaves self untouched.
    pub fn edit_nurbs_controls(
        &self,
        edits: &[ControlEdit],
        fixed: &[usize],
        stop: &dyn Fn() -> bool,
    ) -> R<Self> {
        check_cancel(stop)?;
        let geometry = self.geometry().edit_controls(edits, fixed)?;
        if geometry == *self.geometry() {
            return Ok(self.clone());
        }
        let value = Self::new(geometry, stop)?;
        check_cancel(stop)?;
        Ok(value)
    }

    pub fn move_nurbs_edit_point(
        &self,
        u: f64,
        v: f64,
        delta: Point3,
        fixed: &[usize],
        stop: &dyn Fn() -> bool,
    ) -> R<Self> {
        check_cancel(stop)?;
        let geometry = self.geometry().move_edit_point(u, v, delta, fixed)?;
        if geometry == *self.geometry() {
            return Ok(self.clone());
        }
        let value = Self::new(geometry, stop)?;
        check_cancel(stop)?;
        Ok(value)
    }
}
