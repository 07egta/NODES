//! Differential geometry from an exact surface's first and second derivatives.
//! Uses the orientation Su × Sv and II=(n·Suu, n·Suv, n·Svv).
//! Thus an outward-oriented sphere has negative mean curvature (-1/r).
use crate::surface_kernel::{Point3, Sample, Surface};

type R<T> = Result<T, String>;
fn dot(a: Point3, b: Point3) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
fn norm(v: Point3) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}
fn cross(a: Point3, b: Point3) -> Point3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Derivatives are with respect to the same normalized UV parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceJet2 {
    pub first: Sample,
    pub duu: Point3,
    pub duv: Point3,
    pub dvv: Point3,
}
impl SurfaceJet2 {
    pub(crate) fn checked(self) -> R<Self> {
        if [
            self.first.point,
            self.first.du,
            self.first.dv,
            self.duu,
            self.duv,
            self.dvv,
        ]
        .iter()
        .flatten()
        .any(|x| !x.is_finite())
        {
            Err("曲面の二階微分が有限値になりません。".into())
        } else {
            Ok(self)
        }
    }

    /// Fundamental forms expressed in an orthonormal tangent basis. Scaling the
    /// parameter directions first avoids overflow in E*G and its cancellation
    /// against F*F. The symmetric shape operator has real eigenvalues by construction.
    pub fn curvature(self) -> R<Curvature> {
        let TangentShape {
            normal,
            q: [q11, q12, q22],
            ..
        } = self.tangent_shape()?;
        let mean = q11 / 2. + q22 / 2.;
        let spread = (q11 / 2. - q22 / 2.).hypot(q12);
        let gaussian = q11.mul_add(q22, -q12 * q12);
        let principal = [mean - spread, mean + spread];
        if [gaussian, mean, principal[0], principal[1]]
            .iter()
            .any(|x| !x.is_finite())
        {
            return Err("曲率が有限値になりません。寸法または接線を確認してください。".into());
        }
        Ok(Curvature {
            normal,
            gaussian,
            mean,
            principal,
        })
    }

    fn tangent_shape(self) -> R<TangentShape> {
        self.checked()?;
        let a = norm(self.first.du);
        let b = norm(self.first.dv);
        if a == 0. || b == 0. || !a.is_finite() || !b.is_finite() {
            return Err("曲面の特異点では曲率を定義できません。".into());
        }
        let u = self.first.du.map(|x| x / a);
        let v = self.first.dv.map(|x| x / b);
        let normal_vector = cross(u, v);
        let sine = norm(normal_vector);
        if !sine.is_finite() || sine <= 1e-10 {
            return Err("曲面の接線が平行または悪条件のため曲率を評価できません。".into());
        }
        let cosine = dot(u, v).clamp(-1., 1.);
        let normal = normal_vector.map(|x| x / sine);
        let e = dot(normal, self.duu) / a / a;
        let f = dot(normal, self.duv) / a / b;
        let g = dot(normal, self.dvv) / b / b;
        let q11 = e;
        let q12 = (f - cosine * e) / sine;
        let q22 = (g - 2. * cosine * f + cosine * cosine * e) / sine / sine;
        if [q11, q12, q22].iter().any(|x| !x.is_finite()) {
            return Err("曲率が有限値になりません。寸法または接線を確認してください。".into());
        }
        Ok(TangentShape {
            normal,
            u,
            v: cross(normal, u),
            q: [q11, q12, q22],
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curvature {
    pub normal: Point3,
    pub gaussian: f64,
    pub mean: f64,
    /// Signed principal curvatures, sorted in ascending order.
    pub principal: [f64; 2],
}

/// Shape operator in an orthonormal tangent basis, with the oriented unit normal.
struct TangentShape {
    normal: Point3,
    u: Point3,
    v: Point3,
    q: [f64; 3],
}

impl TangentShape {
    /// Extend the shape operator by zero in the normal direction, in world coordinates.
    fn tensor(&self) -> [[f64; 3]; 3] {
        let [a, b, c] = self.q;
        std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                a * self.u[i] * self.u[j]
                    + b * (self.u[i] * self.v[j] + self.v[i] * self.u[j])
                    + c * self.v[i] * self.v[j]
            })
        })
    }
}

impl SurfaceJet2 {
    /// Unit principal directions, in ascending signed-curvature order. Signs
    /// of eigenvectors are arbitrary. At umbilics there is no unique direction.
    pub fn principal_directions(self) -> R<[Point3; 2]> {
        let shape = self.tangent_shape()?;
        let [q11, q12, q22] = shape.q;
        let delta = q11 / 2. - q22 / 2.;
        let spread = delta.hypot(q12);
        let scale = q11.abs().max(q22.abs()).max(q12.abs());
        if spread <= scale * 1e-10 || spread == 0. {
            return Err("臍点付近では主曲率方向を一意に選べません。".into());
        }
        let (s, c) = (0.5 * q12.atan2(delta)).sin_cos();
        Ok([
            std::array::from_fn(|i| -s * shape.u[i] + c * shape.v[i]),
            std::array::from_fn(|i| c * shape.u[i] + s * shape.v[i]),
        ])
    }

    /// Signed normal curvature at an angle in the orthonormal tangent frame
    /// (zero is the increasing-U direction).
    pub fn normal_curvature(self, angle_deg: f64) -> R<f64> {
        if !angle_deg.is_finite() {
            return Err("角度が有限値ではありません。".into());
        }
        let [q11, q12, q22] = self.tangent_shape()?.q;
        let (s, c) = angle_deg.rem_euclid(360.).to_radians().sin_cos();
        let k = q11 * c * c + q12 * (2. * c * s) + q22 * s * s;
        if !k.is_finite() {
            return Err("法曲率が有限値になりません。".into());
        }
        Ok(k)
    }
}

/// Condition number of the normalized-UV Jacobian (sigma_max/sigma_min).
/// One means isotropic local stretch, not equal-area parameterization.
pub fn uv_condition(sample: Sample) -> R<f64> {
    let a = norm(sample.du);
    let b = norm(sample.dv);
    if a == 0. || b == 0. || !a.is_finite() || !b.is_finite() {
        return Err("UVの接線が特異です。".into());
    }
    let u = sample.du.map(|x| x / a);
    let v = sample.dv.map(|x| x / b);
    let sine = norm(cross(u, v));
    if sine <= 1e-10 || !sine.is_finite() {
        return Err("UVの接線が平行または悪条件です。".into());
    }
    let scale = a.max(b);
    let (a, b) = (a / scale, b / scale);
    let (aa, bb) = (a * a, b * b);
    let ab = a * b * dot(u, v).clamp(-1., 1.);
    let largest = aa / 2. + bb / 2. + (aa / 2. - bb / 2.).hypot(ab);
    let ratio = largest / (a * b * sine);
    if !ratio.is_finite() {
        return Err("UVの歪みが有限値になりません。".into());
    }
    Ok(ratio.max(1.))
}

/// One side of an untrimmed surface's normalized UV rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoundarySide {
    UMin,
    UMax,
    VMin,
    VMax,
}

impl BoundarySide {
    fn uv(self, t: f64) -> (f64, f64) {
        match self {
            Self::UMin => (0., t),
            Self::UMax => (1., t),
            Self::VMin => (t, 0.),
            Self::VMax => (t, 1.),
        }
    }
}

/// Explicit linear correspondence between normalized boundary parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundaryPair {
    pub a: BoundarySide,
    pub b: BoundarySide,
    pub reverse_b: bool,
}

/// Independent tolerances for the sampled position, tangent plane, and curvature tests.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoundaryTolerances {
    pub gap_mm: f64,
    pub angle_deg: f64,
    pub curvature_per_mm: f64,
}

/// Highest continuity supported by the sampled metrics, not a proof over the entire seam.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampledContinuity {
    Disconnected,
    G0,
    G1,
    G2,
}

/// Worst sampled deviations; parameter is the fraction along the first boundary.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoundaryDeviation {
    pub value: f64,
    pub parameter: f64,
}

impl BoundaryDeviation {
    fn include(&mut self, value: f64, parameter: f64) -> R<()> {
        if !value.is_finite() {
            return Err("境界の偏差が有限値になりません。".into());
        }
        if value > self.value {
            *self = Self { value, parameter };
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoundaryReport {
    pub samples: usize,
    pub gap_mm: BoundaryDeviation,
    pub angle_deg: BoundaryDeviation,
    /// Frobenius norm of the difference of the world-space shape operators.
    /// Meaningful as a G2 metric after the position and tangent-plane tests pass.
    pub curvature_per_mm: BoundaryDeviation,
    pub achieved: SampledContinuity,
}

/// Compare explicitly corresponding untrimmed boundary stations, including both endpoints.
///
/// Normals are aligned for an unoriented sheet comparison. Different degrees, knot ranges
/// and parameter orientations are allowed; nonlinear boundary correspondence is not inferred.
/// A singular or unavailable second derivative aborts the report instead of silently dropping
/// stations. The sampled maximum is not a certified bound between samples.
pub fn compare_boundaries(
    a: &Surface,
    b: &Surface,
    pair: BoundaryPair,
    samples: usize,
    tolerances: BoundaryTolerances,
    stop: &dyn Fn() -> bool,
) -> R<BoundaryReport> {
    if !(3..=257).contains(&samples) {
        return Err("境界の測定点数は3〜257にしてください。".into());
    }
    if !tolerances.gap_mm.is_finite()
        || tolerances.gap_mm < 0.
        || !(0. ..=90.).contains(&tolerances.angle_deg)
        || !tolerances.curvature_per_mm.is_finite()
        || tolerances.curvature_per_mm < 0.
    {
        return Err("境界の許容差が無効です。".into());
    }
    let zero = BoundaryDeviation {
        value: 0.,
        parameter: 0.,
    };
    let mut report = BoundaryReport {
        samples,
        gap_mm: zero,
        angle_deg: zero,
        curvature_per_mm: zero,
        achieved: SampledContinuity::Disconnected,
    };
    for k in 0..samples {
        if stop() {
            return Err("境界の測定を中止しました。".into());
        }
        let t = k as f64 / (samples - 1) as f64;
        let (ua, va) = pair.a.uv(t);
        let (ub, vb) = pair.b.uv(if pair.reverse_b { 1. - t } else { t });
        let ja = a.derivatives2(ua, va, stop)?;
        let jb = b.derivatives2(ub, vb, stop)?;
        let sa = ja.tangent_shape()?;
        let sb = jb.tangent_shape()?;
        let gap = norm(std::array::from_fn(|i| {
            ja.first.point[i] - jb.first.point[i]
        }));
        let cosine = dot(sa.normal, sb.normal);
        let angle = norm(cross(sa.normal, sb.normal))
            .atan2(cosine.abs())
            .to_degrees();
        let sign = if cosine < 0. { -1. } else { 1. };
        let ta = sa.tensor();
        let tb = sb.tensor();
        let mut curvature = 0.0_f64;
        for (row_a, row_b) in ta.iter().zip(tb) {
            for (x, y) in row_a.iter().zip(row_b) {
                curvature = curvature.hypot(x - sign * y);
            }
        }
        report.gap_mm.include(gap, t)?;
        report.angle_deg.include(angle, t)?;
        report.curvature_per_mm.include(curvature, t)?;
    }
    report.achieved = if report.gap_mm.value > tolerances.gap_mm {
        SampledContinuity::Disconnected
    } else if report.angle_deg.value > tolerances.angle_deg {
        SampledContinuity::G0
    } else if report.curvature_per_mm.value > tolerances.curvature_per_mm {
        SampledContinuity::G1
    } else {
        SampledContinuity::G2
    };
    Ok(report)
}
