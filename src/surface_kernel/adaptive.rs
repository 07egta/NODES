//! Bounded, sampled-error refinement of a single untrimmed surface.
//! Tensor-grid line propagation prevents hanging vertices. This is not a
//! certified Hausdorff bound or a multi-face B-rep mesher.
use super::*;

const MAX_INTERVALS: usize = 256;
const MAX_EVALUATIONS: usize = 2_000_000;

#[derive(Debug)]
pub struct AdaptiveMesh {
    pub mesh: Mesh,
    /// Largest corresponding-UV linear interpolation error among final probes.
    pub sampled_deviation: f64,
    /// Largest face-to-surface normal angle at final interior probes, if enabled.
    pub sampled_normal_angle_degrees: Option<f64>,
    /// Surface evaluations across all refinement passes, including rejected grids.
    pub evaluations: usize,
    pub u_intervals: usize,
    pub v_intervals: usize,
}

struct Grid {
    mesh: Mesh,
    indices: Vec<u32>,
    stride: usize,
}

pub(super) fn seed(steps: usize, knots: &[f64], degree: usize, count: usize) -> Vec<f64> {
    let mut values = vec![0., 1.];
    if !knots.is_empty() {
        let (lo, hi) = (knots[degree], knots[count]);
        values.extend(
            knots
                .iter()
                .filter(|k| **k > lo && **k < hi)
                .map(|k| (k - lo) / (hi - lo)),
        );
        values.sort_by(f64::total_cmp);
        values.dedup();
    }
    let mandatory = values.clone();
    for i in 1..steps {
        let t = i as f64 / steps as f64;
        if !mandatory
            .iter()
            .any(|k| (t - k).abs() <= 32. * f64::EPSILON)
        {
            values.push(t);
        }
    }
    values.sort_by(f64::total_cmp);
    values.dedup();
    values
}

fn refine(values: &[f64], split: &[bool]) -> R<Vec<f64>> {
    if values.len() - 1 + split.iter().filter(|&&b| b).count() > MAX_INTERVALS {
        return fail("曲面メッシュの分割上限に達しました。公差を緩めてください。");
    }
    let mut next = Vec::with_capacity(values.len() * 2);
    for (pair, &divide) in values.windows(2).zip(split) {
        next.push(pair[0]);
        if divide {
            let mid = pair[0] + (pair[1] - pair[0]) * 0.5;
            if !(pair[0] < mid && mid < pair[1]) {
                return fail("曲面メッシュのUV分割が数値精度の限界に達しました。");
            }
            next.push(mid);
        }
    }
    next.push(1.);
    Ok(next)
}

struct Probes<'a> {
    surface: &'a Surface,
    stop: &'a dyn Fn() -> bool,
    evaluations: usize,
}

impl Probes<'_> {
    fn evaluate(&mut self, uv: [f64; 2]) -> R<Sample> {
        if self.evaluations >= MAX_EVALUATIONS {
            return fail("曲面メッシュの評価回数上限に達しました。公差を緩めてください。");
        }
        if self.evaluations.is_multiple_of(128) {
            check_cancel(self.stop)?;
        }
        self.evaluations += 1;
        self.surface.evaluate(uv[0], uv[1])
    }

    fn grid(&mut self, us: &[f64], vs: &[f64]) -> R<Grid> {
        let (pu, pv) = self.surface.periodic();
        let (uc, vc) = (us.len(), vs.len());
        let mut indices = Vec::with_capacity(uc * vc);
        let mut mesh = Mesh::default();
        for (j, &v) in vs.iter().enumerate() {
            check_cancel(self.stop)?;
            for (i, &u) in us.iter().enumerate() {
                let pole = match &self.surface.0 {
                    Geometry::Sphere { r } if j == 0 => Some(-*r),
                    Geometry::Sphere { r } if j + 1 == vc => Some(*r),
                    _ => None,
                };
                let id = if pv && j + 1 == vc {
                    indices[i]
                } else if i > 0 && (pole.is_some() || (pu && i + 1 == uc)) {
                    indices[j * uc]
                } else {
                    let point = if let Some(z) = pole {
                        [0., 0., z]
                    } else {
                        self.evaluate([u, v])?.point
                    };
                    let id = mesh.vertices.len() as u32;
                    mesh.vertices.push(point);
                    id
                };
                indices.push(id);
            }
        }
        for j in 0..vc - 1 {
            for i in 0..uc - 1 {
                let at = |x, y| indices[y * uc + x];
                let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
                for t in [[a, b, c], [a, c, d]] {
                    if t[0] != t[1] && t[1] != t[2] && t[2] != t[0] {
                        mesh.triangles.push(t);
                    }
                }
            }
        }
        Ok(Grid {
            mesh,
            indices,
            stride: uc,
        })
    }
}

#[derive(Default)]
struct ErrorSamples {
    deviation: f64,
    normal_angle: f64,
}

fn triangle_normal(p: [Point3; 3]) -> Option<Point3> {
    let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
    let length = norm(n);
    (length.is_finite() && length >= 1e-12).then(|| mul(n, 1. / length))
}

fn interpolate<const N: usize>(p: [[f64; N]; 3], w: [f64; 3]) -> [f64; N] {
    // Anchor at p[0] to avoid summing large absolute coordinates.
    std::array::from_fn(|k| {
        p[0][k] + w[1] * (p[1][k] - p[0][k]) + w[2] * (p[2][k] - p[0][k])
    })
}

impl Probes<'_> {
    fn triangle(
        &mut self,
        uv: [[f64; 2]; 3],
        p: [Point3; 3],
        normal: Point3,
    ) -> R<ErrorSamples> {
        let mut error = ErrorSamples::default();
        // Probe both halves of the emitted diagonal, not a bilinear patch.
        // Normals are only checked in triangle interiors: a knot line can
        // have distinct one-sided derivatives.
        for w in [
            [0.5, 0.5, 0.],
            [0., 0.5, 0.5],
            [0.5, 0., 0.5],
            [1. / 3.; 3],
            [0.6, 0.2, 0.2],
            [0.2, 0.6, 0.2],
            [0.2, 0.2, 0.6],
        ] {
            let sample = self.evaluate(interpolate(uv, w).map(|t| t.clamp(0., 1.)))?;
            error.deviation = error.deviation.max(norm(sub(sample.point, interpolate(p, w))));
            if w.iter().all(|&x| x > 0.) {
                let exact = match &self.surface.0 {
                    Geometry::Sphere { r } => mul(sample.point, 1. / r),
                    _ => sample.normal()?,
                };
                let angle = dot(normal, exact).clamp(-1., 1.).acos().to_degrees();
                error.normal_angle = error.normal_angle.max(angle);
            }
        }
        Ok(error)
    }
}

impl Surface {
    /// Opt-in manufacturing/explicit mesh approximation. Zero disables the
    /// corresponding sampled criterion; at least one must be positive.
    /// Interior probes must also agree in orientation even when the normal
    /// angle criterion is disabled. Singular normals are rejected.
    /// All requested tolerances must pass on the final grid, or this returns
    /// an error instead of silently emitting an under-resolved mesh.
    pub fn tessellate_adaptive(
        &self,
        nu: usize,
        nv: usize,
        chord_tolerance: f64,
        normal_angle_degrees: f64,
        stop: &dyn Fn() -> bool,
    ) -> R<AdaptiveMesh> {
        if !(4..=128).contains(&nu) || !(4..=128).contains(&nv) {
            return fail("曲面の分割数は4〜128です。");
        }
        if !(0.0..=1e6).contains(&chord_tolerance)
            || !(0.0..=90.).contains(&normal_angle_degrees)
            || (chord_tolerance == 0. && normal_angle_degrees == 0.)
        {
            return fail("距離公差と法線角度を確認してください（0は無効）。");
        }
        check_cancel(stop)?;
        let (mut us, mut vs) = match &self.0 {
            Geometry::Plane(_) => (vec![0., 1.], vec![0., 1.]),
            Geometry::Nurbs(n) => (
                seed(nu, &n.ku, n.pu, n.nu),
                seed(nv, &n.kv, n.pv, n.nv),
            ),
            _ => (seed(nu, &[], 0, 0), seed(nv, &[], 0, 0)),
        };
        let mut probes = Probes {
            surface: self,
            stop,
            evaluations: 0,
        };
        loop {
            let grid = probes.grid(&us, &vs)?;
            let mut split_u = vec![false; us.len() - 1];
            let mut split_v = vec![false; vs.len() - 1];
            let mut worst = ErrorSamples::default();
            for (j, v) in vs.windows(2).enumerate() {
                check_cancel(stop)?;
                for (i, u) in us.windows(2).enumerate() {
                    let at = |x, y| grid.indices[y * grid.stride + x];
                    let ids = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
                    let p = ids.map(|id| grid.mesh.vertices[id as usize]);
                    let uv = [[u[0], v[0]], [u[1], v[0]], [u[1], v[1]], [u[0], v[1]]];
                    let (p0, p1) = ([p[0], p[1], p[2]], [p[0], p[2], p[3]]);
                    let (n0, n1) = (triangle_normal(p0), triangle_normal(p1));
                    // At an analytic sphere pole one UV triangle collapses to
                    // a segment contained in the adjacent fan triangle. Use
                    // the fan normal for its probes and do not emit that face.
                    let (n0, n1) = match (n0, n1) {
                        (Some(a), Some(b)) => (a, b),
                        (None, Some(b)) if ids[0] == ids[1] => (b, b),
                        (Some(a), None) if ids[2] == ids[3] => (a, a),
                        _ => {
                            split_u[i] = true;
                            split_v[j] = true;
                            continue;
                        }
                    };
                    for (q, points, normal) in [
                        ([uv[0], uv[1], uv[2]], p0, n0),
                        ([uv[0], uv[2], uv[3]], p1, n1),
                    ] {
                        let e = probes.triangle(q, points, normal)?;
                        worst.deviation = worst.deviation.max(e.deviation);
                        worst.normal_angle = worst.normal_angle.max(e.normal_angle);
                        if e.normal_angle >= 90.
                            || (chord_tolerance > 0. && e.deviation > chord_tolerance)
                            || (normal_angle_degrees > 0. && e.normal_angle > normal_angle_degrees)
                        {
                            split_u[i] = true;
                            split_v[j] = true;
                        }
                    }
                }
            }
            if !split_u.iter().chain(&split_v).any(|&x| x) {
                crate::engine::validate_mesh(&grid.mesh, stop)?;
                return Ok(AdaptiveMesh {
                    mesh: grid.mesh,
                    sampled_deviation: worst.deviation,
                    sampled_normal_angle_degrees: (normal_angle_degrees > 0.)
                        .then_some(worst.normal_angle),
                    evaluations: probes.evaluations,
                    u_intervals: us.len() - 1,
                    v_intervals: vs.len() - 1,
                });
            }
            us = refine(&us, &split_u)?;
            vs = refine(&vs, &split_v)?;
        }
    }
}
