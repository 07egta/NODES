//! Compact falloff over the logical control net, calibrated at a point
//! on the rational spline. All distances are in model units.
use super::{ControlEdit, ControlNet, CurveGeometry, NurbsCurve, Point3, R, stopped, verify_point};
use std::{cmp::Reverse, collections::BinaryHeap};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoftMove {
    /// Radius measured from the evaluated point to its supporting controls,
    /// then along the control polygon or grid (not a surface geodesic).
    pub radius: f64,
    /// Requested movement of the evaluated point.
    pub delta: Point3,
    /// Fixed layers at each open boundary. For a clamped spline 1 fixes
    /// positions, 2 also fixes first derivatives and 3 fixes second derivatives.
    pub locked_layers: usize,
}

fn distance(a: Point3, b: Point3) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

impl SoftMove {
    pub(crate) fn edits(
        self,
        net: &ControlNet,
        anchor: Point3,
        basis: &[(usize, f64)],
        locked: impl Fn(usize) -> bool,
        stop: &dyn Fn() -> bool,
    ) -> R<Vec<ControlEdit>> {
        stopped(stop)?;
        if !self.radius.is_finite()
            || self.radius <= 0.
            || self.locked_layers > 3
            || self.delta.iter().any(|x| !x.is_finite())
        {
            return Err("半径は正の有限値、移動量は有限値、固定層は 0〜3 にしてください。".into());
        }
        if self.delta == [0.; 3] {
            return Ok(Vec::new());
        }
        let [nu, nv] = net.checked_dimensions()?;
        let mut distances = vec![self.radius; net.points.len()];
        // Dijkstra with a virtual source connected only to positive basis
        // support. A fold on another span must not create a shortcut. Keys
        // are finite, nonnegative f64 values, so their bits sort numerically.
        let mut queue = BinaryHeap::new();
        for &(i, a) in basis {
            if a > 0. && !locked(i) {
                let d = distance(anchor, net.points[i].position);
                if d < distances[i] {
                    distances[i] = d;
                    queue.push(Reverse((d.to_bits(), i)));
                }
            }
        }
        while let Some(Reverse((bits, i))) = queue.pop() {
            stopped(stop)?;
            let d = f64::from_bits(bits);
            if d != distances[i] {
                continue;
            }
            let mut relax = |j: usize| {
                if distances[j] <= d || locked(j) {
                    return;
                }
                let next = d + distance(net.points[i].position, net.points[j].position);
                if next < distances[j] {
                    distances[j] = next;
                    queue.push(Reverse((next.to_bits(), j)));
                }
            };
            let (u, v) = (i / nv, i % nv);
            if v > 0 {
                relax(i - 1);
            }
            if v + 1 < nv {
                relax(i + 1);
            }
            if u > 0 || net.wraps_u {
                relax(((u + nu - 1) % nu) * nv + v);
            }
            if u + 1 < nu || net.wraps_u {
                relax(((u + 1) % nu) * nv + v);
            }
        }
        // Wendland C2. The displacement at the handle is the *rational*
        // partition of unity applied to the scalar field, not its peak.
        for x in &mut distances {
            let r = *x / self.radius;
            *x = (1. - r).powi(4) * (4. * r + 1.);
        }
        let field = distances;
        let response: f64 = basis.iter().map(|&(i, a)| a * field[i]).sum();
        let peak = field.iter().copied().fold(0., f64::max);
        if response <= 0. || !response.is_finite() {
            return Err(
                "動かせる制御点がありません。半径を広げるか固定層を減らしてください。".into(),
            );
        }
        // Refuse ill-conditioned constraints (e.g. pulling very near a fixed
        // edge) instead of launching a control point far outside the model.
        if peak / response > 64. {
            return Err(
                "制御点の移動が指定量の64倍を超えます。固定境界から離してください。".into(),
            );
        }
        let mut edits = Vec::new();
        for (i, f) in field.into_iter().enumerate() {
            if f <= 0. {
                continue;
            }
            let mut delta = self.delta.map(|x| x * (f / response));
            // A sub-ulp tail can be lost at large world coordinates. The
            // handle itself is verified after applying all representable edits.
            for (x, p) in delta.iter_mut().zip(net.points[i].position) {
                if p + *x == p {
                    *x = 0.;
                }
            }
            if delta != [0.; 3] {
                edits.push(ControlEdit::translation(i, delta));
            }
        }
        stopped(stop)?;
        Ok(edits)
    }
}

impl NurbsCurve {
    fn lock_ends(&self, ends: [f64; 2], layers: usize, locked: &mut [bool]) {
        let n = self.h.len();
        let p = self.degree;
        let [lo, hi] = self.domain();
        for t in ends {
            if !self.periodic && t == lo && self.knots[..=p].iter().all(|&x| x == lo) {
                locked[..layers.min(n)].fill(true);
            } else if !self.periodic && t == hi && self.knots[n..].iter().all(|&x| x == hi) {
                locked[n - layers.min(n)..].fill(true);
            } else {
                // An interior trim need not interpolate a control. Freeze
                // both one-sided supports at repeated knots, conservatively.
                let left = self
                    .knots
                    .partition_point(|&x| x < t)
                    .saturating_sub(1)
                    .clamp(p, n - 1);
                let right = self
                    .knots
                    .partition_point(|&x| x <= t)
                    .saturating_sub(1)
                    .clamp(p, n - 1);
                let count = locked.len();
                for i in left - p..=right {
                    locked[i % count] = true;
                }
            }
        }
    }
}

impl CurveGeometry {
    /// Normalized on the oriented, possibly trimmed, interval. A complete
    /// periodic curve wraps without an artificial end lock.
    pub fn soft_move(&self, t: f64, motion: SoftMove, stop: &dyn Fn() -> bool) -> R<Self> {
        stopped(stop)?;
        let n = self.as_nurbs().ok_or("NURBS 曲線を接続してください。")?;
        let before = self.point(t)?;
        let net = n.control_net()?;
        let count = net.points.len();
        let [a, b] = self.domain();
        let full = [a.min(b), a.max(b)] == n.domain();
        let closed = self.closed()?;
        let mut locked = vec![false; count];
        let layers = motion.locked_layers.max(usize::from(closed));
        if layers > 0 && !(full && n.periodic) {
            n.lock_ends([a, b], layers, &mut locked);
        }
        let coefficients = if let Some((start, end)) = self.full_clamped_line_controls() {
            // The native clock of a complete line may have no representable
            // interior parameters. Use the same normalized chart as point().
            let (x, y) = ((1. - t) * start[3], t * end[3]);
            let i = usize::from(a > b);
            vec![(i, x / (x + y)), (1 - i, y / (x + y))]
        } else {
            n.edit_coefficients(self.native(t)?, count)?
        };
        let edits = motion.edits(&net, before, &coefficients, |i| locked[i], stop)?;
        let out = self.edit_controls(&edits, &[])?;
        verify_point(before, out.point(t)?, motion.delta)?;
        if closed != out.closed()? {
            return Err("曲線の開閉状態が変わる移動です。".into());
        }
        stopped(stop)?;
        Ok(out)
    }
}
