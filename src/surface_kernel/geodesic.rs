//! Initial-value geodesics. Length is measured on the original parametric
//! surface. This is not a shortest-path solver between two endpoints.
use super::{
    Curve, Geometry, Point3, R, Surface, add, check_cancel, cross, dot, fail, mul, norm, sub, uv,
};

const MAX_POINTS: usize = 8192;

// Exact spherical exponential map. Use the sagitta to choose the sample
// count without subtracting the cosine of a very small angle from one.
// The ambient formula remains regular even while passing through a UV pole.
fn great_circle(
    start: Point3,
    tangent: Point3,
    radius: f64,
    length: f64,
    tol: f64,
    stop: &dyn Fn() -> bool,
) -> R<Curve> {
    let angle = length / radius;
    let max_angle = (4. * (0.5 * tol / radius).sqrt().min(1.).asin()).min(0.25);
    let count = (angle / max_angle).ceil().max(1.);
    if count >= MAX_POINTS as f64 {
        return fail("測地線の点数が上限を超えます。距離を短くするか許容差を広げてください。");
    }
    let mut points = vec![start];
    let count = count as usize;
    for i in 1..=count {
        check_cancel(stop)?;
        let (s, c) = (angle * (i as f64 / count as f64)).sin_cos();
        points.push(add(mul(start, c), mul(tangent, radius * s)));
    }
    Ok(Curve {
        points,
        closed: false,
        geometry: None,
    })
}

// Keep the velocity in world space. Its covariant derivative vanishes
// exactly when its ambient derivative is the normal component of S''.
#[derive(Clone, Copy)]
struct State {
    q: [f64; 2],
    t: Point3,
}
impl State {
    fn advance(self, rate: Self, step: f64) -> Self {
        Self {
            q: std::array::from_fn(|i| rate.q[i].mul_add(step, self.q[i])),
            t: std::array::from_fn(|i| rate.t[i].mul_add(step, self.t[i])),
        }
    }
}
#[derive(Clone, Copy)]
struct Sample {
    p: Point3,
    state: State,
    rate: State,
}

struct Chart<'a> {
    surface: &'a Surface,
    bounds: [[f64; 2]; 2],
    stop: &'a dyn Fn() -> bool,
}

// The next interval with an undefined two-jet must not be skipped even
// when it is narrower than an integration step.
fn span(knots: &[f64], n: usize, degree: usize, start: f64) -> [f64; 2] {
    let mut result = [0., 1.];
    let mut i = degree + 1;
    while i < n {
        let x = knots[i];
        let mut j = i + 1;
        while j < n && knots[j] == x {
            j += 1;
        }
        if degree < j - i + 2 {
            let q = (x - knots[degree]) / (knots[n] - knots[degree]);
            if q > start {
                result[1] = q;
                break;
            }
            result[0] = q;
        }
        i = j;
    }
    result
}

impl Chart<'_> {
    fn eval(&self, mut state: State) -> R<Option<Sample>> {
        check_cancel(self.stop)?;
        let mut uv = state.q;
        for (i, x) in uv.iter_mut().enumerate() {
            let [lo, hi] = self.bounds[i];
            if !x.is_finite() {
                return fail("測地線の座標を計算できません。");
            }
            if lo.is_infinite() {
                *x = x.rem_euclid(1.);
            } else if *x < lo || *x > hi {
                return Ok(None);
            }
        }
        let jet = self.surface.derivatives2(uv[0], uv[1], self.stop)?;
        let n = jet.first.normal()?;
        let projected = sub(state.t, mul(n, dot(n, state.t)));
        let speed = norm(projected);
        if !(0.75..=1.25).contains(&speed) {
            return Ok(None);
        }
        state.t = mul(projected, 1. / speed);
        // Reciprocal basis without forming the ill-conditioned normal equations.
        let (a, b) = (jet.first.du, jet.first.dv);
        let area = dot(cross(a, b), n);
        if !area.is_finite() || area <= 1e-10 * norm(a) * norm(b) {
            return fail("接線がほぼ平行なため測地線を計算できません。");
        }
        let du = dot(cross(state.t, b), n) / area;
        let dv = dot(cross(a, state.t), n) / area;
        let k = du.mul_add(dot(n, jet.duu), dv * dot(n, jet.duv)) * du
            + dv.mul_add(dot(n, jet.dvv), du * dot(n, jet.duv)) * dv;
        if ![du, dv, k].into_iter().all(f64::is_finite) {
            return fail("測地線の微分が有限値になりません。");
        }
        Ok(Some(Sample {
            p: jet.first.point,
            state,
            rate: State {
                q: [du, dv],
                t: mul(n, k),
            },
        }))
    }

    fn step(&self, a: Sample, h: f64) -> R<Option<Sample>> {
        let stage = |s: State| -> R<Option<Sample>> {
            if (0..2).any(|i| (s.q[i] - a.state.q[i]).abs() > 0.05) || dot(s.t, a.state.t) < 0.9 {
                return Ok(None);
            }
            self.eval(s)
        };
        let Some(b) = stage(a.state.advance(a.rate, h / 2.))? else {
            return Ok(None);
        };
        let Some(c) = stage(a.state.advance(b.rate, h / 2.))? else {
            return Ok(None);
        };
        let Some(d) = stage(a.state.advance(c.rate, h))? else {
            return Ok(None);
        };
        let rate = State {
            q: [0.; 2],
            t: [0.; 3],
        }
        .advance(a.rate, 1.)
        .advance(b.rate, 2.)
        .advance(c.rate, 2.)
        .advance(d.rate, 1.);
        stage(a.state.advance(rate, h / 6.))
    }

    fn trial(&self, a: Sample, h: f64, tol: f64) -> R<Option<Sample>> {
        let Some(full) = self.step(a, h)? else {
            return Ok(None);
        };
        let Some(mid) = self.step(a, h / 2.)? else {
            return Ok(None);
        };
        let Some(end) = self.step(mid, h / 2.)? else {
            return Ok(None);
        };
        let sag = norm(sub(sub(mid.p, a.p), sub(end.p, mid.p))) / 2.;
        let delta = norm(sub(end.p, full.p)) + h * norm(sub(end.state.t, full.state.t));
        // Bound step doubling error independently of the polyline deflection.
        if sag > tol || delta > tol.min(h * 1e-7) || norm(sub(end.p, a.p)) > 1.01 * h {
            return Ok(None);
        }
        Ok(Some(end))
    }
}

impl Surface {
    /// Trace a geodesic from normalized UV. The angle is measured from +Su
    /// towards N × Su. Returns an open sampled path, stopping at the chart
    /// boundary. Tolerance is local, not a bound on accumulated drift.
    pub fn geodesic(
        &self,
        seed: [f64; 2],
        angle_deg: f64,
        length: f64,
        tolerance: f64,
        stop: &dyn Fn() -> bool,
    ) -> R<Curve> {
        check_cancel(stop)?;
        let [u, v] = [uv(seed[0])?, uv(seed[1])?];
        if !angle_deg.is_finite()
            || !(1e-6..=1e7).contains(&length)
            || !(1e-9..=1e3).contains(&tolerance)
        {
            return fail("測地線の角度、距離、許容差を確認してください。");
        }
        let start = self.evaluate(u, v)?;
        let n = start.normal()?;
        let x = mul(start.du, 1. / norm(start.du));
        let y = cross(n, x);
        let (s, c) = match angle_deg.rem_euclid(360.) {
            0. => (0., 1.),
            90. => (1., 0.),
            180. => (0., -1.),
            270. => (-1., 0.),
            a => a.to_radians().sin_cos(),
        };
        let t = add(mul(x, c), mul(y, s));
        if let Geometry::Sphere { r } = self.0 {
            return great_circle(start.point, t, r, length, tolerance, stop);
        }
        let bounds = if let Geometry::Nurbs(p) = &self.0 {
            [span(&p.ku, p.nu, p.pu, u), span(&p.kv, p.nv, p.pv, v)]
        } else {
            let (pu, pv) = self.periodic();
            [pu, pv].map(|wrap| {
                if wrap {
                    [f64::NEG_INFINITY, f64::INFINITY]
                } else {
                    [0., 1.]
                }
            })
        };
        let chart = Chart {
            surface: self,
            bounds,
            stop,
        };
        let mut a = chart
            .eval(State { q: seed, t })?
            .ok_or("測地線の始点を確認してください。")?;
        let mut points = vec![start.point];
        let mut remaining = length;
        let mut h = length;
        let mut attempts = 0;
        while remaining > length * 1e-14 {
            check_cancel(stop)?;
            h = h.min(remaining);
            let mut edge = None;
            for (i, [lo, hi]) in bounds.iter().copied().enumerate() {
                let rate = a.rate.q[i];
                if rate == 0. {
                    continue;
                }
                h = h.min(0.04 / rate.abs());
                let limit = if rate > 0. { hi } else { lo };
                let dist = (limit - a.state.q[i]) / rate;
                if dist <= h {
                    h = dist;
                    edge = Some(limit);
                }
            }
            if h <= length * 1e-15
                && let Some(limit) = edge
            {
                if limit > 0. && limit < 1. {
                    return fail("二階微分が連続でないノットに到達しました。");
                }
                break;
            }
            attempts += 1;
            if h < length * 1e-16 || attempts > 32768 || points.len() >= MAX_POINTS {
                return fail("測地線の追跡限界です。距離を短くするか許容差を広げてください。");
            }
            let Some(end) = chart.trial(a, h, tolerance)? else {
                h *= 0.5;
                continue;
            };
            if end.p == a.p {
                return fail("測地線の移動量が座標精度を下回りました。");
            }
            remaining -= h;
            points.push(end.p);
            a = end;
            h *= 2.;
        }
        if points.len() < 2 {
            return fail("曲面の外へ向かっています。始点か角度を変えてください。");
        }
        Ok(Curve {
            points,
            closed: false,
            geometry: None,
        })
    }
}
