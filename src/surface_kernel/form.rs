//! Boundary-preserving sculpting on open tensor-product patches.
//! The energy is measured on the control grid, not on a preview mesh.
use super::{
    Geometry, NurbsSurface, Point3, R, Surface, add, basis, check_cancel, fail, finite, mul, norm,
    normalized_axis_chart, sub, uv,
};
use crate::kernel_bridge::{kernel, p3, v3};
use solidcraft_geom::bspline::NurbsSurface as Tensor;
use solidcraft_kernel::{self as sk, TensorMatchOptions, TensorMatchSide};

fn inner(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

struct Grid {
    nu: usize,
    nv: usize,
    lock: usize,
    stiffness: f64,
}
impl Grid {
    fn free(&self, k: usize) -> bool {
        let (i, j) = (k / self.nv, k % self.nv);
        (self.lock..self.nu - self.lock).contains(&i)
            && (self.lock..self.nv - self.lock).contains(&j)
    }
    fn laplacian(&self, x: &[f64], y: &mut [f64]) {
        for (k, v) in y.iter_mut().enumerate() {
            let (i, j) = (k / self.nv, k % self.nv);
            *v = 4. * x[k];
            if i > 0 {
                *v -= x[k - self.nv];
            }
            if i + 1 < self.nu {
                *v -= x[k + self.nv];
            }
            if j > 0 {
                *v -= x[k - 1];
            }
            if j + 1 < self.nv {
                *v -= x[k + 1];
            }
        }
    }
    // Minimise ||Lx||² + stiffness ||x||² subject to r·x=1.
    // One conjugate-gradient solve for H^-1 r, reused for all three axes.
    // Apply the restriction AFTER the second Laplacian: boundary bending
    // contributes to the energy even though those variables are locked.
    fn response(&self, mut r: Vec<f64>, stop: &dyn Fn() -> bool) -> R<Vec<f64>> {
        let len = r.len();
        for (k, v) in r.iter_mut().enumerate() {
            if !self.free(k) {
                *v = 0.;
            }
        }
        let mut rr = inner(&r, &r);
        if !rr.is_finite() || rr < 1e-16 {
            return fail("指定点が固定する外周に近すぎます。内側の点を選んでください。");
        }
        let limit = rr * 1e-22;
        let mut residual = r.clone();
        let mut d = r.clone();
        let mut x = vec![0.; len];
        let mut tmp = vec![0.; len];
        let mut hd = vec![0.; len];
        for _ in 0..len * 2 {
            check_cancel(stop)?;
            self.laplacian(&d, &mut tmp);
            self.laplacian(&tmp, &mut hd);
            for k in 0..len {
                hd[k] = if self.free(k) {
                    hd[k] + self.stiffness * d[k]
                } else {
                    0.
                };
            }
            let denom = inner(&d, &hd);
            if !denom.is_finite() || denom <= 0. {
                break;
            }
            let step = rr / denom;
            for k in 0..len {
                x[k] += step * d[k];
                residual[k] -= step * hd[k];
            }
            let next = inner(&residual, &residual);
            if next <= limit {
                let gain = inner(&r, &x);
                if !gain.is_finite() || gain <= 0. {
                    break;
                }
                for xi in &mut x {
                    *xi /= gain;
                    if !xi.is_finite() || xi.abs() > 100. {
                        return fail("変形の増幅が大きすぎます。外周から離してください。");
                    }
                }
                return Ok(x);
            }
            for k in 0..len {
                d[k] = residual[k] + (next / rr) * d[k];
            }
            rr = next;
        }
        fail("フォームの曲げエネルギー計算が収束しません。")
    }
}

impl NurbsSurface {
    // Exact degree elevation of one rational Bézier direction. Elevate small
    // panels before adding knots so a smooth panel need not acquire creases.
    fn elevate_u(&self) -> R<Self> {
        let n = self.nu;
        let mut points = Vec::new();
        let mut weights = Vec::new();
        for i in 0..=n {
            for j in 0..self.nv {
                let a = i.saturating_sub(1) * self.nv + j;
                let b = i.min(n - 1) * self.nv + j;
                let f = i as f64 / n as f64;
                let w0 = f * self.weights[a];
                let w1 = (1. - f) * self.weights[b];
                let w = w0 + w1;
                points.push(add(
                    self.points[a],
                    mul(sub(self.points[b], self.points[a]), w1 / w),
                ));
                weights.push(w);
            }
        }
        let ku = (0..=n)
            .map(|_| self.ku[0])
            .chain((0..=n).map(|_| self.ku[n]))
            .collect();
        Self::new(
            n + 1,
            self.nv,
            n,
            self.pv,
            ku,
            self.kv.clone(),
            points,
            weights,
        )
    }

    fn refined(mut self, stop: &dyn Fn() -> bool) -> R<Self> {
        // Two transposes put the chart back in its original orientation.
        for _ in 0..2 {
            while self.nu == self.pu + 1 && self.pu < 4 {
                self = self.elevate_u()?;
            }
            // A quartic Bézier becomes eight equal spans. Its reflected
            // knot vector is identical, so adjacent edges can run in reverse.
            while self.nu < 12 {
                let knots = &self.ku[self.pu..=self.nu];
                let pair = knots
                    .windows(2)
                    .max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0])))
                    .unwrap();
                let lo = knots[0];
                let t = ((pair[0] - lo) + (pair[1] - lo)) * 0.5 / (self.ku[self.nu] - lo);
                self = self.insert_knot(true, t, stop)?;
            }
            self = self.transposed()?;
        }
        Ok(self)
    }

    fn influence(&self, at: [f64; 2]) -> R<Vec<f64>> {
        let mut ku = None;
        let mut kv = None;
        let u = normalized_axis_chart(&self.ku, self.nu, self.pu, at[0], &mut ku)?;
        let v = normalized_axis_chart(&self.kv, self.nv, self.pv, at[1], &mut kv)?;
        let bu = basis(u.knots, self.nu, self.pu, u.t).0;
        let bv = basis(v.knots, self.nv, self.pv, v.t).0;
        let mut r: Vec<_> = self
            .weights
            .iter()
            .enumerate()
            .map(|(k, w)| w * bu[k / self.nv] * bv[k % self.nv])
            .collect();
        let sum = r.iter().sum::<f64>();
        for x in &mut r {
            *x /= sum;
        }
        Ok(r)
    }

    fn tensor(&self) -> R<Tensor> {
        // SolidCraft stores U fastest, the NODES net stores V fastest.
        let mut p = Vec::new();
        let mut w = Vec::new();
        for j in 0..self.nv {
            for i in 0..self.nu {
                let k = i * self.nv + j;
                p.push(v3(self.points[k]));
                w.push(self.weights[k]);
            }
        }
        Tensor::new(
            [self.pu, self.pv],
            [self.ku.clone(), self.kv.clone()],
            &p,
            &w,
        )
        .map_err(|e| format!("制御格子を変換できません。{e:?}"))
    }
}

impl Surface {
    fn open_form(&self) -> R<NurbsSurface> {
        match &self.0 {
            Geometry::Plane(p) => NurbsSurface::bilinear(
                p.origin,
                add(p.origin, p.v),
                add(p.origin, p.u),
                add(add(p.origin, p.u), p.v),
            ),
            Geometry::Nurbs(n) if !n.closed_u => Ok(n.clone()),
            _ => fail("開いた NURBS 曲面または平面を指定してください。"),
        }
    }

    /// Locking the first k+1 rows from every side keeps all parameter
    /// derivatives up to order k wherever they exist, including mixed ones.
    pub fn form_move(
        &self,
        at: [f64; 2],
        delta: Point3,
        grade: usize,
        stiffness: f64,
        stop: &dyn Fn() -> bool,
    ) -> R<Self> {
        check_cancel(stop)?;
        let [u, v] = [uv(at[0])?, uv(at[1])?];
        if grade > 3 || !finite(delta) || !(0.0..=100.).contains(&stiffness) {
            return fail("外周条件は0〜3、硬さは0〜100、移動量は有限値にしてください。");
        }
        let before = self.evaluate(u, v)?.point;
        let mut n = self.open_form()?;
        if delta == [0.; 3] {
            return Ok(self.clone());
        }
        n = n.refined(stop)?;
        let grid = Grid {
            nu: n.nu,
            nv: n.nv,
            lock: grade + 1,
            stiffness,
        };
        let x = grid.response(n.influence(at)?, stop)?;
        for (p, amount) in n.points.iter_mut().zip(x) {
            if amount != 0. {
                *p = add(*p, mul(delta, amount));
                if !finite(*p) {
                    return fail("変形後の制御点が範囲外です。");
                }
            }
        }
        check_cancel(stop)?;
        let measured = sub(n.evaluate(u, v)?.point, before);
        if measured == [0.; 3] || norm(sub(measured, delta)) > 1e-8 * norm(delta).max(1.) {
            return fail("指定した移動量を座標精度内で再現できません。");
        }
        Ok(Self::nurbs(n))
    }

    /// Match compatible full edges, preserving the source parameterization
    /// and leaving the opposite edge fixed through the requested order.
    pub fn form_match(
        &self,
        target: &Self,
        edges: [usize; 2],
        orders: [usize; 2],
        reverse: bool,
        cross_scale: f64,
        stop: &dyn Fn() -> bool,
    ) -> R<Self> {
        use TensorMatchSide::{UMax, UMin, VMax, VMin};
        use sk::Continuity::{G0, G1, G2, G3};
        check_cancel(stop)?;
        if edges.iter().chain(orders.iter()).any(|&x| x > 3)
            || !cross_scale.is_finite()
            || cross_scale <= 0.
        {
            return fail("辺と連続性は0〜3、倍率は正の値を指定してください。");
        }
        let sides = [UMin, UMax, VMin, VMax];
        let grades = [G0, G1, G2, G3];
        let opt = TensorMatchOptions {
            order: grades[orders[0]],
            preserve_opposite: grades[orders[1]],
            reverse_target_along: reverse,
            cross_scale,
            ..Default::default()
        };
        let prep = |surface: &Self| -> R<NurbsSurface> {
            let n = surface.open_form()?;
            if n.nu == n.pu + 1 && n.nv == n.pv + 1 && n.pu <= 4 && n.pv <= 4 {
                n.refined(stop)
            } else {
                Ok(n)
            }
        };
        let mut source = prep(self)?;
        let a = source.tensor()?;
        let b = prep(target)?.tensor()?;
        let result = kernel(
            "曲面マッチ（辺方向の次数・ノット・固定列を確認）",
            stop,
            || sk::match_tensor_surface(&a, sides[edges[0]], &b, sides[edges[1]], &opt),
        )?;
        for i in 0..source.nu {
            for j in 0..source.nv {
                let h = result.surface.point(i, j);
                if h == a.point(i, j) {
                    continue;
                }
                let k = i * source.nv + j;
                source.points[k] = p3(h.project().ok_or("制御点を投影できません。")?);
                source.weights[k] = h.w;
                if !finite(source.points[k]) || !(1e-6..=1e6).contains(&h.w) {
                    return fail("マッチ後の座標または重みが範囲外です。");
                }
            }
        }
        Ok(Self::nurbs(source))
    }
}
