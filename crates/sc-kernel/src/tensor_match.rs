//! Local, control-net-preserving matching of compatible clamped tensor patches.
//!
//! This is deliberately not a bridge or a surface rebuild. Matching homogeneous
//! boundary jets under an affine change of cross parameter is sufficient for
//! geometric continuity when both charts are regular. It is more restrictive than
//! general G matching, but preserves the source knot vectors and every untouched
//! control point exactly.

use mt::ParametricSurface;
use solidcraft_geom::Vec3;
use solidcraft_geom::bspline::{HPoint, NurbsSurface, Side, local_basis};
use truck_modeling as mt;

use crate::{Continuity, KernelError, Result, guard};

/// A full, untrimmed isoparametric boundary of a tensor surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TensorMatchSide {
    UMin,
    UMax,
    VMin,
    VMax,
}

impl TensorMatchSide {
    fn cross(self) -> usize {
        match self {
            Self::UMin | Self::UMax => 0,
            Self::VMin | Self::VMax => 1,
        }
    }

    fn reversed(self) -> bool {
        matches!(self, Self::UMax | Self::VMax)
    }

    fn index(self, count: [usize; 2], row: usize, along: usize, reverse_along: bool) -> usize {
        let d = self.cross();
        let c = if self.reversed() { count[d] - 1 - row } else { row };
        let a = if reverse_along { count[1 - d] - 1 - along } else { along };
        if d == 0 { a * count[0] + c } else { c * count[0] + a }
    }

    fn uv(self, domain: [[f64; 2]; 2], t: f64, reverse_along: bool) -> [f64; 2] {
        let d = self.cross();
        let mut uv = [0.0; 2];
        uv[d] = domain[d][self.reversed() as usize];
        uv[1 - d] = lerp(domain[1 - d], if reverse_along { 1.0 - t } else { t });
        uv
    }
}

/// User-controlled bounds and correspondence. All distances are in model units.
/// Curvature is measured in inverse model units, not percent of radius.
#[derive(Clone, Copy, Debug)]
pub struct TensorMatchOptions {
    pub order: Continuity,
    pub preserve_opposite: Continuity,
    pub reverse_target_along: bool,
    /// Magnitude of target inward parameter per source inward parameter, both normalized.
    /// The inward directions are opposite across the seam.
    pub cross_scale: f64,
    pub max_rows: usize,
    pub max_control_displacement: f64,
    /// Conservative whole-patch bound, not just a sampled distance.
    pub max_surface_displacement: f64,
    pub position_tolerance: f64,
    pub angle_tolerance_deg: f64,
    pub curvature_tolerance: f64,
}

impl Default for TensorMatchOptions {
    fn default() -> Self {
        Self {
            order: Continuity::G2,
            preserve_opposite: Continuity::G0,
            reverse_target_along: false,
            cross_scale: 1.0,
            max_rows: 4,
            max_control_displacement: f64::INFINITY,
            max_surface_displacement: f64::INFINITY,
            position_tolerance: 1e-6,
            angle_tolerance_deg: 0.01,
            curvature_tolerance: 1e-6,
        }
    }
}

/// Quantitative report. Sampled metrics are not global error certificates.
#[derive(Clone, Debug)]
pub struct TensorMatchReport {
    pub surface: NurbsSurface,
    pub changed_rows: usize,
    pub changed_control_points: usize,
    pub max_control_displacement: f64,
    pub displacement_bound: f64,
    pub sampled_max_displacement: f64,
    pub sampled_rms_displacement: f64,
    pub max_position_error: f64,
    pub max_normal_angle_deg: Option<f64>,
    /// Max absolute difference of the three independent normal-curvature tensor entries
    /// in the aligned orthonormal boundary frames.
    pub max_curvature_error: Option<f64>,
    /// Relative residual in the homogeneous coefficient jets, including third order for G3.
    pub max_jet_residual: f64,
    pub seam_samples: usize,
}

fn invalid(msg: impl Into<String>) -> KernelError {
    KernelError::Invalid(format!("tensor match: {}", msg.into()))
}

fn lerp(d: [f64; 2], t: f64) -> f64 {
    if t == 0.0 {
        d[0]
    } else if t == 1.0 {
        d[1]
    } else {
        d[0] + (d[1] - d[0]) * t
    }
}

/// Validate the entire axis, including clamping and representable normalized knots.
fn chart(s: &NurbsSurface, axis: usize, reverse: bool) -> Result<Vec<f64>> {
    let d = s.domain()[axis];
    let p = s.degree()[axis];
    let k = &s.knots()[axis];
    let span = d[1] - d[0];
    if !(span > 0.0 && span.is_finite())
        || k[..=p].iter().any(|x| *x != d[0])
        || k[k.len() - p - 1..].iter().any(|x| *x != d[1])
        || k[p + 1] <= d[0]
        || k[k.len() - p - 2] >= d[1]
    {
        return Err(invalid("only fully clamped finite tensor axes are supported"));
    }
    let mut normalized: Vec<f64> = k.iter().map(|x| (*x - d[0]) / span).collect();
    if reverse {
        normalized.reverse();
        for x in &mut normalized {
            *x = 1.0 - *x;
        }
    }
    let raw: Vec<f64> = if reverse { k.iter().rev().copied().collect() } else { k.clone() };
    if normalized.iter().any(|x| !x.is_finite()) || normalized.windows(2).zip(raw.windows(2)).any(|(a, b)| a[0] == a[1] && b[0] != b[1]) {
        return Err(invalid("normalization collapses a knot span"));
    }
    Ok(normalized)
}

/// Compare normalized along-edge knot vectors within the roundoff of their native
/// charts. Repeated knots must match as runs, and a tolerance that is not small
/// compared with either neighboring span is rejected rather than merging a narrow
/// span.
fn same_normalized_knots(source_domain: [f64; 2], source: &[f64], target_domain: [f64; 2], target: &[f64]) -> bool {
    if source.len() != target.len() {
        return false;
    }
    let source_span = source_domain[1] - source_domain[0];
    let target_span = target_domain[1] - target_domain[0];
    if source_span <= 0.0 || !source_span.is_finite() || target_span <= 0.0 || !target_span.is_finite() {
        return false;
    }
    // A knot refined in normalized coordinates and stored in a distant native
    // domain loses precision in proportion to |domain| / span. Cap the normalized
    // allowance at 128 eps (tested non-dyadic charts reach about 73 eps) so a
    // huge offset cannot absorb a material normalized knot shift.
    let source_scale = source_domain[0].abs().max(source_domain[1].abs()) / source_span;
    let target_scale = target_domain[0].abs().max(target_domain[1].abs()) / target_span;
    let tolerance = (4.0 * f64::EPSILON * (1.0 + source_scale + target_scale)).min(128.0 * f64::EPSILON);
    let mut i = 0;
    while i < source.len() {
        let mut source_end = i + 1;
        while source_end < source.len() && source[source_end] == source[i] {
            source_end += 1;
        }
        let mut target_end = i + 1;
        while target_end < target.len() && target[target_end] == target[i] {
            target_end += 1;
        }
        if source_end != target_end {
            return false;
        }
        let difference = (source[i] - target[i]).abs();
        if difference != 0.0 {
            if !tolerance.is_finite() || difference > tolerance {
                return false;
            }
            let mut gap = f64::INFINITY;
            if i > 0 {
                gap = gap.min(source[i] - source[i - 1]).min(target[i] - target[i - 1]);
            }
            if source_end < source.len() {
                gap = gap.min(source[source_end] - source[i]).min(target[target_end] - target[i]);
            }
            if !gap.is_finite() || tolerance > gap * 0.125 {
                return false;
            }
        }
        i = source_end;
    }
    true
}

fn check_along_continuity(knots: &[f64], degree: usize, order: usize) -> Result<()> {
    let mut i = 0;
    while i < knots.len() {
        let mut end = i + 1;
        while end < knots.len() && knots[end] == knots[i] {
            end += 1;
        }
        if knots[i] > 0.0 && knots[i] < 1.0 && end - i + order > degree {
            return Err(invalid("along-edge knot multiplicity does not guarantee the requested smoothness"));
        }
        i = end;
    }
    Ok(())
}

fn coefficients(knots: &[f64], degree: usize, order: usize) -> Result<Vec<Vec<f64>>> {
    let mut matrix = vec![vec![0.0; degree + 1]; order + 1];
    for i in 0..=degree {
        let ds = local_basis(&knots[i..i + degree + 2], 0.0, Side::Right, order);
        for (row, value) in matrix.iter_mut().zip(ds) {
            row[i] = value;
        }
    }
    if matrix.iter().flatten().any(|x| !x.is_finite()) {
        return Err(invalid("endpoint derivatives overflow"));
    }
    Ok(matrix)
}

fn relative(h: HPoint, origin: Vec3) -> HPoint {
    HPoint { x: h.x - origin.x * h.w, y: h.y - origin.y * h.w, z: h.z - origin.z * h.w, w: h.w }
}

fn absolute(h: HPoint, origin: Vec3) -> HPoint {
    relative(h, origin * -1.0)
}

fn hnorm(h: HPoint) -> f64 {
    h.x.abs().max(h.y.abs()).max(h.z.abs()).max(h.w.abs())
}

fn jet(row: &[f64], controls: &[HPoint]) -> HPoint {
    row.iter().zip(controls).fold(HPoint::ZERO, |acc, (a, h)| acc + *h * *a)
}

fn project(h: HPoint) -> Result<Vec3> {
    h.project().ok_or_else(|| invalid("a control point cannot be projected"))
}

/// Edit a source patch against an adjacent fixed target. Matching requires identical
/// normalized along-edge spline spaces (allowing reversal and swapped axes).
/// The requested jet is imposed with exactly order+1 boundary rows; if this overlaps
/// the opposite fixed rows or exceeds either displacement budget, no result is returned.
/// No new knots, degrees, bridge surface or trim topology are created.
pub fn match_tensor_surface(
    source: &NurbsSurface,
    source_side: TensorMatchSide,
    target: &NurbsSurface,
    target_side: TensorMatchSide,
    options: &TensorMatchOptions,
) -> Result<TensorMatchReport> {
    guard("local tensor surface match", || match_impl(source, source_side, target, target_side, options))
}

fn match_impl(
    source: &NurbsSurface,
    ss: TensorMatchSide,
    target: &NurbsSurface,
    ts: TensorMatchSide,
    o: &TensorMatchOptions,
) -> Result<TensorMatchReport> {
    let order = o.order.conditions() - 1;
    let rows = order + 1;
    let sd = ss.cross();
    let td = ts.cross();
    let sc = source.count();
    let tc = target.count();
    let sp = source.degree()[sd];
    let tp = target.degree()[td];
    if !o.cross_scale.is_finite()
        || o.cross_scale <= 0.0
        || [o.position_tolerance, o.angle_tolerance_deg, o.curvature_tolerance].into_iter().any(|x| !x.is_finite() || x < 0.0)
        || [o.max_control_displacement, o.max_surface_displacement].into_iter().any(|x| x.is_nan() || x < 0.0)
    {
        return Err(invalid("invalid scale or tolerance"));
    }
    let fixed = o.preserve_opposite.conditions();
    if rows > o.max_rows || sp < order || sp + 1 < fixed || rows + fixed > sc[sd] {
        return Err(invalid("insufficient editable rows or conflict with fixed opposite boundary"));
    }
    let n = sc[1 - sd];
    if n != tc[1 - td] || n > 1024 || source.degree()[1 - sd] != target.degree()[1 - td] {
        return Err(invalid("incompatible or excessive along-edge control counts or degrees"));
    }
    let along = chart(source, 1 - sd, false)?;
    let target_along = chart(target, 1 - td, o.reverse_target_along)?;
    if !same_normalized_knots(source.domain()[1 - sd], &along, target.domain()[1 - td], &target_along) {
        return Err(invalid("normalized along-edge knot vectors differ; refine explicitly before matching"));
    }
    check_along_continuity(&along, source.degree()[1 - sd], order)?;
    let a = coefficients(&chart(source, sd, ss.reversed())?, sp, order)?;
    let b = coefficients(&chart(target, td, ts.reversed())?, tp, order)?;
    for (k, row) in a.iter().enumerate() {
        if row[k] == 0.0 || row.iter().skip(k + 1).any(|x| *x != 0.0) {
            return Err(invalid("endpoint jet system is not triangular"));
        }
    }
    let src = source.homogeneous();
    let tgt = target.homogeneous();
    let first_s = src[ss.index(sc, 0, 0, false)];
    let first_t = tgt[ts.index(tc, 0, 0, o.reverse_target_along)];
    let origin = project(first_s)?;
    let weight_scale = first_s.w / first_t.w;
    if !weight_scale.is_finite() || weight_scale <= 0.0 {
        return Err(invalid("weight scale overflow or underflow"));
    }
    let mut ctrl = src.to_vec();
    let mut max_residual = 0.0_f64;
    for j in 0..n {
        let t: Vec<_> = (0..=tp).map(|i| relative(tgt[ts.index(tc, i, j, o.reverse_target_along)], origin) * weight_scale).collect();
        let mut s: Vec<_> = (0..=sp).map(|i| relative(src[ss.index(sc, i, j, false)], origin)).collect();
        for k in 0..rows {
            let want = jet(&b[k], &t) * (-o.cross_scale).powi(k as i32);
            let partial = jet(&a[k][..k], &s[..k]);
            let h = (want - partial) * (1.0 / a[k][k]);
            let h = absolute(h, origin);
            if !h.is_finite() || h.w <= 0.0 || h.project().is_none() {
                return Err(invalid("matching requires nonpositive or nonfinite control weights/coordinates"));
            }
            ctrl[ss.index(sc, k, j, false)] = h;
            // Check the actually stored coefficient (including world-coordinate roundoff).
            s[k] = relative(h, origin);
        }
        for k in 0..rows {
            let want = jet(&b[k], &t) * (-o.cross_scale).powi(k as i32);
            let have = jet(&a[k], &s);
            let residual = hnorm(have - want) / hnorm(have).max(hnorm(want)).max(1.0);
            if !want.is_finite() || !have.is_finite() || !residual.is_finite() || residual > 1e-9 {
                return Err(invalid("endpoint jet residual exceeds numerical tolerance"));
            }
            max_residual = max_residual.max(residual);
        }
    }
    let (mut lo, mut hi) = (origin, origin);
    let (mut max_cv, mut max_dw, mut min_w) = (0.0_f64, 0.0_f64, f64::INFINITY);
    let mut changed = 0;
    for (old, new) in src.iter().zip(&ctrl) {
        let p = project(*old)?;
        let q = project(*new)?;
        lo = lo.min(p);
        hi = hi.max(p);
        max_cv = max_cv.max(p.dist(q));
        max_dw = max_dw.max((new.w - old.w).abs());
        min_w = min_w.min(new.w);
        changed += (old != new) as usize;
    }
    // Positive rational basis functions sum to one. For A/W and A'/W',
    // S'-S = sum N_i w'_i(P'_i-P_i)/W' + sum N_i(w'_i-w_i)(P_i-S)/W'.
    // The first term is bounded by max_cv; the second by the old control
    // hull's bounding-box diameter times max_dw/min_w.
    let bound = if max_dw == 0.0 { max_cv } else { max_cv + (max_dw / min_w) * lo.dist(hi) };
    if !bound.is_finite() || max_cv > o.max_control_displacement || bound > o.max_surface_displacement {
        return Err(invalid(format!("displacement budget exceeded: control {max_cv:e}, surface bound {bound:e}")));
    }
    let made = NurbsSurface::from_homogeneous(source.degree(), source.knots().clone(), ctrl).map_err(|e| invalid(e.to_string()))?;
    let mut report = TensorMatchReport {
        surface: made,
        changed_rows: rows,
        changed_control_points: changed,
        max_control_displacement: max_cv,
        displacement_bound: bound,
        sampled_max_displacement: 0.0,
        sampled_rms_displacement: 0.0,
        max_position_error: 0.0,
        max_normal_angle_deg: (order >= 1).then_some(0.0),
        max_curvature_error: (order >= 2).then_some(0.0),
        max_jet_residual: max_residual,
        seam_samples: 0,
    };
    verify_seam(&mut report, ss, target, ts, &along, o)?;
    let domain = source.domain();
    let mut rms = 0.0_f64;
    for i in 0..=16 {
        for j in 0..=16 {
            let u = lerp(domain[0], i as f64 / 16.0);
            let v = lerp(domain[1], j as f64 / 16.0);
            let p = source.eval(u, v).map_err(|e| invalid(e.to_string()))?;
            let q = report.surface.eval(u, v).map_err(|e| invalid(e.to_string()))?;
            let d = p.dist(q);
            if !d.is_finite() || d > o.max_surface_displacement {
                return Err(invalid("nonfinite or excessive sampled displacement"));
            }
            report.sampled_max_displacement = report.sampled_max_displacement.max(d);
            rms = rms.hypot(d / 17.0);
        }
    }
    report.sampled_rms_displacement = rms;
    Ok(report)
}

fn vector(v: mt::Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// Curvature tensor in the orthonormal (along, transverse) tangent frame.
/// Using all three entries catches mixed curvature mismatches that a single
/// cross-section curvature test would miss.
fn frame(s: &mt::Surface, side: TensorMatchSide, uv: [f64; 2], reverse_along: bool, is_target: bool, second: bool) -> Result<(Vec3, [f64; 3])> {
    let [u, v] = uv;
    let sign_a = if reverse_along { -1.0 } else { 1.0 };
    let sign_b = if side.reversed() != is_target { -1.0 } else { 1.0 };
    let su = vector(s.uder(u, v));
    let sv = vector(s.vder(u, v));
    let (a, b) = if side.cross() == 0 { (sv * sign_a, su * sign_b) } else { (su * sign_a, sv * sign_b) };
    let l = a.len();
    let e = a.normalized().ok_or_else(|| invalid("singular along-edge derivative"))?;
    let proj = e.dot(b);
    let transverse = b - e * proj;
    let m = transverse.len();
    if !l.is_finite() || !m.is_finite() || m <= b.len() * 1e-12 {
        return Err(invalid("singular or ill-conditioned seam chart"));
    }
    let normal = e.cross(transverse * (1.0 / m));
    if !normal.is_finite() {
        return Err(invalid("nonfinite seam normal"));
    }
    if !second {
        return Ok((normal, [0.0; 3]));
    }
    let uu = vector(s.uuder(u, v));
    let uv = vector(s.uvder(u, v)) * (sign_a * sign_b);
    let vv = vector(s.vvder(u, v));
    let (aa, bb) = if side.cross() == 0 { (vv, uu) } else { (uu, vv) };
    let (ii, ij, jj) = (normal.dot(aa), normal.dot(uv), normal.dot(bb));
    let (c, d) = (-proj / (l * m), 1.0 / m);
    let k = [ii / (l * l), (ii * c + ij * d) / l, ii * c * c + 2.0 * ij * c * d + jj * d * d];
    if k.iter().any(|x| !x.is_finite()) {
        return Err(invalid("nonfinite seam curvature"));
    }
    Ok((normal, k))
}

fn verify_seam(
    report: &mut TensorMatchReport,
    ss: TensorMatchSide,
    target: &NurbsSurface,
    ts: TensorMatchSide,
    knots: &[f64],
    o: &TensorMatchOptions,
) -> Result<()> {
    // Independent truck surface evaluation at uniform stations and within every
    // nonzero knot span, rather than only the control-point jet solve.
    let s = crate::spline_conv::surface(&report.surface)?;
    let t = crate::spline_conv::surface(target)?;
    let mut samples: Vec<f64> = (0..=64).map(|i| i as f64 / 64.0).collect();
    for w in knots.windows(2) {
        if w[1] > w[0] {
            for f in [0.0, 0.25, 0.5, 0.75, 1.0] {
                samples.push(lerp([w[0], w[1]], f));
            }
        }
    }
    samples.sort_by(f64::total_cmp);
    samples.dedup();
    let order = o.order.conditions() - 1;
    for &x in &samples {
        let a = ss.uv(report.surface.domain(), x, false);
        let b = ts.uv(target.domain(), x, o.reverse_target_along);
        let p = crate::body::from_p3(s.subs(a[0], a[1]));
        let q = crate::body::from_p3(t.subs(b[0], b[1]));
        let gap = p.dist(q);
        if !gap.is_finite() || gap > o.position_tolerance {
            return Err(invalid(format!("seam position residual {gap:e} exceeds tolerance at {x}")));
        }
        report.max_position_error = report.max_position_error.max(gap);
        if order >= 1 {
            let (na, ka) = frame(&s, ss, a, false, false, order >= 2)?;
            let (nb, kb) = frame(&t, ts, b, o.reverse_target_along, true, order >= 2)?;
            let angle = na.cross(nb).len().atan2(na.dot(nb)).to_degrees();
            if !angle.is_finite() || angle > o.angle_tolerance_deg {
                return Err(invalid(format!("seam angle residual {angle:e} exceeds tolerance at {x}")));
            }
            report.max_normal_angle_deg = Some(report.max_normal_angle_deg.unwrap_or(0.0).max(angle));
            if order >= 2 {
                let err = ka.into_iter().zip(kb).map(|(a, b)| (a - b).abs()).fold(0.0_f64, f64::max);
                if !err.is_finite() || err > o.curvature_tolerance {
                    return Err(invalid(format!("seam curvature residual {err:e} exceeds tolerance at {x}")));
                }
                report.max_curvature_error = Some(report.max_curvature_error.unwrap_or(0.0).max(err));
            }
        }
    }
    report.seam_samples = samples.len();
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn patches(rational: bool, reverse: bool) -> (NurbsSurface, NurbsSurface) {
        let k = vec![0.0, 0.0, 0.0, 0.0, 0.4, 0.7, 1.0, 1.0, 1.0, 1.0];
        let linear = vec![0.0, 0.0, 1.0, 1.0];
        let cubic = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let mut source = Vec::new();
        let mut target = Vec::new();
        for j in 0..2 {
            for i in 0..6 {
                // Greville abscissae represent x = 3u exactly.
                let x = k[i + 1] + k[i + 2] + k[i + 3];
                source.push(HPoint::weighted(Vec3::new(x, j as f64, 0.05), 1.0));
            }
            for (i, z) in [0.9, 0.3, 0.0, 0.0].into_iter().enumerate() {
                let y = if reverse { 1 - j } else { j };
                target.push(HPoint::weighted(Vec3::new(i as f64 - 3.0, y as f64, z), if rational { 1.0 + y as f64 } else { 1.0 }));
            }
        }
        (
            NurbsSurface::from_homogeneous([3, 1], [k, linear.clone()], source).unwrap(),
            NurbsSurface::from_homogeneous([3, 1], [cubic, linear], target).unwrap(),
        )
    }

    #[test]
    fn local_g0_through_g3_keep_knots_and_opposite_rows() {
        let (s, t) = patches(false, false);
        for order in [Continuity::G0, Continuity::G1, Continuity::G2, Continuity::G3] {
            let o = TensorMatchOptions { order, preserve_opposite: Continuity::G1, ..Default::default() };
            let r = match_tensor_surface(&s, TensorMatchSide::UMin, &t, TensorMatchSide::UMax, &o).unwrap();
            assert_eq!(r.surface.knots(), s.knots());
            assert_eq!(r.surface.degree(), s.degree());
            assert_eq!(r.changed_rows, order.conditions());
            assert!(r.max_position_error < 1e-8);
            assert!(r.max_jet_residual < 1e-9);
            assert!(r.sampled_max_displacement <= r.displacement_bound + 1e-12);
            for j in 0..2 {
                for i in order.conditions()..6 {
                    assert_eq!(r.surface.point(i, j), s.point(i, j));
                }
            }
            if order.conditions() >= 2 {
                assert!(r.max_normal_angle_deg.unwrap() < 1e-6);
            }
            if order.conditions() >= 3 {
                assert!(r.max_curvature_error.unwrap() < 1e-8);
                // Independent analytic parabola: curvature at x=0 is 0.2.
                let p = crate::spline_conv::surface(&r.surface).unwrap();
                let (_, k) = frame(&p, TensorMatchSide::UMin, [0.0, 0.5], false, false, true).unwrap();
                assert!((k[2].abs() - 0.2).abs() < 1e-8);
            }
        }
    }

    #[test]
    fn rational_reversed_seam_and_displacement_bound() {
        let (s, t) = patches(true, true);
        let o = TensorMatchOptions { reverse_target_along: true, ..Default::default() };
        let r = match_tensor_surface(&s, TensorMatchSide::UMin, &t, TensorMatchSide::UMax, &o).unwrap();
        assert!(r.max_position_error < 1e-8);
        assert!(r.max_curvature_error.unwrap() < 1e-8);
        assert!(r.sampled_max_displacement <= r.displacement_bound + 1e-12);
        assert_eq!(r.surface.point(5, 1), s.point(5, 1));
    }

    #[test]
    fn budgets_and_incompatible_constraints_fail_without_mutation() {
        let (s, t) = patches(false, false);
        let original = s.clone();
        for o in [
            TensorMatchOptions { max_rows: 2, ..Default::default() },
            TensorMatchOptions { max_control_displacement: 0.001, ..Default::default() },
            TensorMatchOptions { max_surface_displacement: 0.001, ..Default::default() },
            TensorMatchOptions { cross_scale: f64::NAN, ..Default::default() },
            TensorMatchOptions { order: Continuity::G3, preserve_opposite: Continuity::G2, ..Default::default() },
        ] {
            assert!(match_tensor_surface(&s, TensorMatchSide::UMin, &t, TensorMatchSide::UMax, &o).is_err());
        }
        assert!(match_tensor_surface(&s, TensorMatchSide::UMin, &t, TensorMatchSide::VMax, &Default::default()).is_err());
        assert_eq!(s, original);
    }

    #[test]
    fn reverse_cross_and_swapped_axes() {
        let (s, t) = patches(false, false);
        // Reorient source: new u = old v, new v = 1 - old u.
        let mut h = Vec::new();
        for j in 0..6 {
            for i in 0..2 {
                h.push(s.point(5 - j, i));
            }
        }
        let k = s.knots()[0].iter().rev().map(|x| 1.0 - x).collect();
        let swapped = NurbsSurface::from_homogeneous([1, 3], [s.knots()[1].clone(), k], h).unwrap();
        let r = match_tensor_surface(&swapped, TensorMatchSide::VMax, &t, TensorMatchSide::UMax, &Default::default()).unwrap();
        assert!(r.max_position_error < 1e-8);
        assert!(r.max_curvature_error.unwrap() < 1e-8);
        assert_eq!(r.surface.point(0, 0), swapped.point(0, 0));
    }

    #[test]
    fn normalized_knots_allow_roundoff_but_keep_multiplicity_and_narrow_spans() {
        let unit = [0.0, 1.0];
        let exact = [0.0, 0.0, 0.0, 0.0, 0.0, 0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875, 1.0, 1.0, 1.0, 1.0, 1.0];
        let mut nudged = exact;
        nudged[5] = 0.125_f64.next_up();
        nudged[11] = 0.875_f64.next_down();
        assert!(same_normalized_knots(unit, &exact, unit, &nudged));
        nudged[10] += 1e-9;
        assert!(!same_normalized_knots(unit, &exact, unit, &nudged));

        let repeated = [0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0];
        let split = [0.0, 0.0, 0.0, 0.5, 0.5_f64.next_up(), 1.0, 1.0, 1.0];
        assert!(!same_normalized_knots(unit, &repeated, unit, &split));

        let narrow = [0.0, 0.0, 0.0, 0.5, 0.5_f64.next_up(), 1.0, 1.0, 1.0];
        let next = 0.5_f64.next_up();
        let shifted = [0.0, 0.0, 0.0, next, next.next_up(), 1.0, 1.0, 1.0];
        assert!(!same_normalized_knots(unit, &narrow, unit, &shifted));
        assert!(same_normalized_knots(unit, &narrow, unit, &narrow));
    }

    #[test]
    fn large_offset_domain_rejects_material_normalized_knot_shift() {
        let unit = [0.0, 1.0];
        let offset = [1e9, 1e9 + 1.0];
        let exact = [0.0, 0.0, 0.0, 0.0, 0.0, 0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875, 1.0, 1.0, 1.0, 1.0, 1.0];
        assert!(same_normalized_knots(offset, &exact, unit, &exact));
        let mut shifted = exact;
        shifted[8] += 1e-7;
        assert!(!same_normalized_knots(offset, &exact, unit, &shifted));
        shifted[8] = exact[8] + 1e-15;
        assert!(same_normalized_knots(offset, &exact, unit, &shifted));
    }
}
