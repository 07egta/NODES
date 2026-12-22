//! Integrate unoriented principal directions using model-space arc length.
//! No display mesh, finite differencing or nearest-point reprojection.
use super::{
    Curve, Geometry, Point3, R, Surface, check_cancel, cross, dot, fail, mul, norm, sub, uv,
};

type Uv = [f64; 2];

#[derive(Clone, Copy)]
struct Frame {
    p: Point3,
    tangent: Point3,
    rate: Uv,
}

struct Field<'a> {
    surface: &'a Surface,
    family: usize,
    wrap: [bool; 2],
    bounds: [Uv; 2],
    stop: &'a dyn Fn() -> bool,
}

// Never step across an internal knot at which second derivatives are
// undefined. At the knot itself derivatives2 also enforces this condition.
fn smooth_interval(knots: &[f64], n: usize, degree: usize, seed: f64) -> Uv {
    let mut interval = [0., 1.];
    let lo = knots[degree];
    let mut start = degree + 1;
    while start < n {
        let mut end = start + 1;
        while end < n && knots[end] == knots[start] {
            end += 1;
        }
        if degree.saturating_sub(end - start) < 2 {
            let t = (knots[start] - lo) / (knots[n] - lo);
            if t < seed {
                interval[0] = t;
            } else {
                interval[1] = t;
                break;
            }
        }
        start = end;
    }
    interval
}

impl Field<'_> {
    fn sample(&self, q: Uv, previous: Option<Point3>) -> R<Frame> {
        check_cancel(self.stop)?;
        let [u, v]: Uv = std::array::from_fn(|i| {
            if self.wrap[i] {
                q[i].rem_euclid(1.)
            } else {
                q[i]
            }
        });
        let jet = self.surface.derivatives2(u, v, self.stop)?;
        let mut tangent = jet.principal_directions()?[self.family];
        let du = jet.first.du;
        let dv = jet.first.dv;
        let (a, b) = (norm(du), norm(dv));
        let u = du.map(|x| x / a);
        let v = dv.map(|x| x / b);
        let area = cross(u, v);
        let sine = norm(area);
        if !sine.is_finite() || sine <= 1e-10 {
            return fail("UV の接線が平行なため曲率線を追跡できません。");
        }
        let n = area.map(|x| x / sine);
        // Eigenvectors define lines. Choose a reproducible initial sign and
        // transport it at every substage to avoid spurious 180 degree turns.
        let alignment = if let Some(prior) = previous {
            dot(prior, tangent)
        } else {
            let x = dot(u, tangent);
            let y = dot(cross(n, u), tangent);
            if x.abs() >= y.abs() { x } else { y }
        };
        if alignment < 0. {
            tangent = mul(tangent, -1.);
        }
        // Dual tangent basis; forming and inverting J^T J here would square
        // the condition number of a skew or stretched parameterization.
        let rate = [
            dot(cross(tangent, v), n) / sine / a,
            dot(cross(u, tangent), n) / sine / b,
        ];
        if rate.iter().any(|x| !x.is_finite()) {
            return fail("曲率線の速度が有限値になりません。");
        }
        Ok(Frame {
            p: jet.first.point,
            tangent,
            rate,
        })
    }

    fn inside(&self, q: Uv) -> bool {
        (0..2).all(|i| q[i] >= self.bounds[i][0] && q[i] <= self.bounds[i][1])
    }

    fn limit(&self, q: Uv, rate: Uv, mut step: f64) -> R<f64> {
        for i in 0..2 {
            if rate[i] == 0. {
                continue;
            }
            let end = self.bounds[i][usize::from(rate[i] > 0.)];
            let travel = (end - q[i]) / rate[i];
            if !self.wrap[i] && end > 0. && end < 1. && travel <= step {
                return fail(
                    "二階微分が連続でないノットを通過します。追跡距離を短くしてください。",
                );
            }
            step = step.min(travel).min(0.04 / rate[i].abs());
        }
        Ok(step)
    }

    // Two midpoint half steps and a full step give a second-order error
    // estimate in world space. Reject large turns even if endpoints agree.
    fn trial(&self, q: Uv, a: Frame, h: f64, tol: f64) -> R<Option<(Uv, Frame)>> {
        let advance = |from: Uv, rate: Uv, dt: f64| -> Uv {
            std::array::from_fn(|i| rate[i].mul_add(dt, from[i]))
        };
        let stage = |q: Uv, prev: Frame| -> R<Option<Frame>> {
            if !self.inside(q) {
                return Ok(None);
            }
            let f = self.sample(q, Some(prev.tangent))?;
            Ok((dot(prev.tangent, f.tangent) > 0.8).then_some(f))
        };
        let Some(b) = stage(advance(q, a.rate, 0.25 * h), a)? else {
            return Ok(None);
        };
        let middle = advance(q, b.rate, 0.5 * h);
        let Some(m) = stage(middle, b)? else {
            return Ok(None);
        };
        let Some(c) = stage(advance(middle, m.rate, 0.25 * h), m)? else {
            return Ok(None);
        };
        let next = advance(middle, c.rate, 0.5 * h);
        let Some(end) = stage(next, c)? else {
            return Ok(None);
        };
        let Some(coarse) = stage(advance(q, m.rate, h), m)? else {
            return Ok(None);
        };
        let chord_mid_error = norm(mul(sub(sub(m.p, a.p), sub(end.p, m.p)), 0.5));
        if norm(sub(end.p, coarse.p)) > tol
            || chord_mid_error > tol
            || norm(sub(end.p, a.p)) > h * 1.05
            || dot(a.tangent, end.tangent) < 0.7
        {
            return Ok(None);
        }
        Ok(Some((next, end)))
    }
}

impl Surface {
    /// Approximate a signed principal-curvature line, starting at normalized
    /// UV. Positive length follows the dominant positive local tangent axis.
    /// The tolerance controls local step error and sampled chord deviation;
    /// it is not a certified global distance bound. A complete revolution of
    /// an analytic principal circle is returned once, without a duplicate end.
    pub fn trace_principal(
        &self,
        seed: Uv,
        family: usize,
        length: f64,
        tolerance: f64,
        stop: &dyn Fn() -> bool,
    ) -> R<Curve> {
        check_cancel(stop)?;
        let seed = [uv(seed[0])?, uv(seed[1])?];
        if family > 1 || !(1e-6..=1e7).contains(&length.abs()) || !(1e-9..=1e3).contains(&tolerance)
        {
            return fail("方向は 0 または 1、追跡距離と許容差は範囲内の有限な値にしてください。");
        }
        let mut bounds = [[0., 1.]; 2];
        let mut wrap = [false; 2];
        if let Geometry::Nurbs(n) = &self.0 {
            // Closed clamped surfaces need not have a C2 join.
            bounds = [
                smooth_interval(&n.ku, n.nu, n.pu, seed[0]),
                smooth_interval(&n.kv, n.nv, n.pv, seed[1]),
            ];
        } else {
            let periodic = self.periodic();
            wrap = [periodic.0, periodic.1];
            for i in 0..2 {
                if wrap[i] {
                    bounds[i] = [seed[i] - 1., seed[i] + 1.];
                }
            }
        }
        let field = Field {
            surface: self,
            family,
            wrap,
            bounds,
            stop,
        };
        let mut q = seed;
        let mut a = field.sample(q, None)?;
        if length < 0. {
            a.tangent = mul(a.tangent, -1.);
            a.rate = a.rate.map(|x| -x);
        }
        let mut points = vec![a.p];
        let mut remaining = length.abs();
        let mut step = remaining;
        let mut closed = false;
        let mut attempts = 0;
        while remaining > length.abs() * 1e-13 {
            check_cancel(stop)?;
            let mut h = field.limit(q, a.rate, step.min(remaining))?;
            if h <= length.abs() * 1e-14 {
                break;
            }
            if points.len() >= 8192 {
                return fail(
                    "曲率線が8192点を超えます。許容差を広げるか追跡距離を短くしてください。",
                );
            }
            let (next, end) = loop {
                attempts += 1;
                if attempts > 32768 || h <= length.abs() * 1e-15 {
                    return fail("曲率線を指定精度で追跡できません。");
                }
                if let Some(pair) = field.trial(q, a, h, tolerance)? {
                    break pair;
                }
                h *= 0.5;
            };
            if next == q || end.p == a.p {
                return fail("曲率線の変位が座標の精度を下回ります。");
            }
            q = next;
            a = end;
            remaining -= h;
            if (0..2).any(|i| wrap[i] && (q[i] - seed[i]).abs() >= 1. - 1e-12)
                && norm(sub(a.p, points[0])) <= tolerance
                && points.len() >= 3
            {
                closed = true;
                break;
            }
            points.push(a.p);
            step = h * 2.;
        }
        if points.len() < 2 {
            return fail("境界の外側へ進むため追跡できません。追跡距離の符号を反転してください。");
        }
        // A line-of-curvature trace is a sampled locus, not an exact NURBS.
        Ok(Curve {
            points,
            closed,
            geometry: None,
        })
    }
}
