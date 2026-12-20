//! More exact operations on the vendored SolidCraft kernel, adapted for NODES (see
//! `kernel_bridge` for the conventions: tolerance policy, limits, cancel, Japanese errors):
//! exact surface/surface intersection curves, planar trimming, curved shells, variable-radius
//! fillets, offset surfaces, draft, mirror / arrays, pipes and planar patches, plus NODES-native
//! curve tools (blend curves, curve matching, continuity and curvature analysis).
use crate::curve_geometry::{CurveGeometry, NurbsCurve};
use crate::kernel_bridge::{
    self as kb, BrepValue, R, Stop, brep, kernel, p3, positive, stopped, tol, v3,
};
use crate::model::Curve;
use solidcraft_geom::{Plane, Vec3};
use solidcraft_kernel::{self as sk, Body};

type P3 = [f64; 3];

fn add(a: P3, b: P3) -> P3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: P3, s: f64) -> P3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: P3, b: P3) -> P3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: P3) -> f64 {
    dot(a, a).sqrt()
}
fn unit(a: P3) -> Option<P3> {
    let l = norm(a);
    (l > 1e-300 && l.is_finite()).then(|| scale(a, 1. / l))
}

/// Most points kept on one exact intersection curve before it is fitted.
const MAX_FIT_POINTS: usize = 120;

// ---------------------------------------------------------------------------------------------
// Exact surface/surface intersection
// ---------------------------------------------------------------------------------------------

/// The curves where two closed solids' surfaces cross, from the kernel's boolean: the edges of
/// the intersection whose history says two faces meet there (truck's intersection curves, held
/// on both surfaces by Newton projection). Each is sampled and fitted with a cubic NURBS.
/// Analytic face pairs are checked against both underlying surfaces; other face pairs are
/// explicitly unsupported here. This is a sampled residual check, not a global certificate.
/// An empty list means no transverse meet edges were found, not proof of no tangency.
pub fn exact_intersection(a: &BrepValue, b: &BrepValue, stop: Stop) -> R<Vec<Curve>> {
    kb::require_closed_brep("面どうしの交線", a, stop)?;
    kb::require_closed_brep("面どうしの交線", b, stop)?;
    let Some(both) = kernel("面どうしの交線", stop, || {
        sk::boolean(a.body(), b.body(), sk::BoolOp::Intersect)
    })?
    else {
        return Ok(Vec::new());
    };
    kb::require_brep_topology("面どうしの交線", &both, stop)?;
    meet_curves(&both, stop)
}

fn meet_curves(body: &Body, stop: Stop) -> R<Vec<Curve>> {
    let history = body
        .history()
        .ok_or("交線の由来が記録されていません。")?
        .clone();
    let fine = (tol::body_chord(body) * 0.05).max(1e-4);
    let edges = kernel("交線の取得", stop, || body.edges(fine))?;
    if edges.len() != history.edges.len() {
        return Err("交線の記録と稜線の数が一致しません。".into());
    }
    let mut curves = Vec::new();
    for (edge, prov) in edges.iter().zip(&history.edges) {
        stopped(stop)?;
        let meets = prov
            .origins
            .iter()
            .any(|o| matches!(o, sk::history::EdgeOrigin::Meet { .. }));
        if !meets {
            continue;
        }
        // Even spacing along the curve keeps the interpolation from wiggling where the
        // tessellation left long chords.
        let raw: Vec<P3> = edge.points.iter().map(|p| p3(*p)).collect();
        let mut pts = resample(&raw, MAX_FIT_POINTS);
        // Analytic faces on both sides (planes, cylinders, cones, spheres, tori): pull every
        // sample onto both surfaces by alternating projection.
        let [fa, fb] = prov.faces.as_slice() else {
            return Err("交線の両側の面を特定できません。".into());
        };
        let (Some(sa), Some(sb)) = kernel("交線の面", stop, || {
            Ok((sk::face_surface(body, *fa), sk::face_surface(body, *fb)))
        })?
        else {
            return Err("この自由曲面の交線は両面の残差を検証できないため未対応です。".into());
        };
        for p in &mut pts {
            stopped(stop)?;
            *p = onto_both(&sa, &sb, *p);
        }
        fit_accurate(&pts, FIT_TOLERANCE, 4, (&sa, &sb), &mut curves, stop)?;
    }
    Ok(curves)
}

/// Maximum movement from a Boolean-derived intersection seed. Keep the existing
/// local-search contract: never jump to a different distant branch.
const INTERSECTION_SEED_LIMIT: f64 = 0.5;
const INTERSECTION_PROJECTION_TOL: f64 = 1e-7;

/// Normal of an analytic support at its projected point, not at the input seed.
/// At singularities (or signed spindle tori) leave refinement to the existing
/// alternating projection rather than inventing a direction.
fn intersection_normal(surface: &sk::FaceSurface, q: Vec3) -> Option<Vec3> {
    match *surface {
        sk::FaceSurface::Plane { normal, .. } => Some(normal.vec()),
        sk::FaceSurface::Cylinder { origin, axis, .. } => {
            let w = q - origin;
            (w - axis * w.dot(axis)).normalized()
        }
        sk::FaceSurface::Sphere { center, .. } => (q - center).normalized(),
        sk::FaceSurface::Cone {
            apex,
            axis,
            half_angle,
        } => {
            let w = q - apex;
            if w.dot(axis) <= 0.0 {
                return None;
            }
            let radial = (w - axis * w.dot(axis)).normalized()?;
            (radial * half_angle.cos() - axis * half_angle.sin()).normalized()
        }
        sk::FaceSurface::Torus {
            center,
            axis,
            major,
            ..
        } if major > 0.0 => {
            let w = q - center;
            let ring = (w - axis * w.dot(axis)).normalized()? * major;
            (w - ring).normalized()
        }
        _ => None,
    }
}

fn intersection_residual(a: &sk::FaceSurface, b: &sk::FaceSurface, x: Vec3) -> Option<f64> {
    let ra = a.nearest(x)?.dist(x);
    let rb = b.nearest(x)?.dist(x);
    (ra.is_finite() && rb.is_finite()).then_some(ra.max(rb))
}

/// Solve the two linearized signed-distance constraints in their normal plane.
/// Orthogonalizing the second normal avoids subtracting nearly equal squared
/// dot products (1 - cos²(angle)) at shallow transverse intersections.
fn refine_intersection_seed(a: &sk::FaceSurface, b: &sk::FaceSurface, seed: Vec3) -> Option<Vec3> {
    let mut x = seed;
    for _ in 0..24 {
        let qa = a.nearest(x)?;
        let qb = b.nearest(x)?;
        let ra = qa.dist(x);
        let rb = qb.dist(x);
        if !ra.is_finite() || !rb.is_finite() {
            return None;
        }
        let residual = ra.max(rb);
        if residual <= 1e-10 {
            return Some(x);
        }
        let (Some(na), Some(nb)) = (intersection_normal(a, qa), intersection_normal(b, qb)) else {
            break;
        };
        let cosine = na.dot(nb);
        let orthogonal = nb - na * cosine;
        let sine = orthogonal.len();
        if !sine.is_finite() || sine <= 1e-10 {
            break;
        }
        let da = (qa - x).dot(na);
        let db = (qb - x).dot(nb);
        let mut step = na * da + orthogonal * ((db - cosine * da) / (sine * sine));
        if !step.is_finite() {
            break;
        }
        // Backtrack against the actual geometric residual and seed trust region.
        // The residual need not decrease under a full Newton step on curved supports.
        let mut next = None;
        for _ in 0..16 {
            let candidate = x + step;
            if candidate.dist(seed) <= INTERSECTION_SEED_LIMIT
                && intersection_residual(a, b, candidate).is_some_and(|r| r < residual)
            {
                next = Some(candidate);
                break;
            }
            step = step * 0.5;
        }
        let Some(candidate) = next else { break };
        x = candidate;
    }
    intersection_residual(a, b, x)
        .filter(|r| *r <= INTERSECTION_PROJECTION_TOL)
        .map(|_| x)
}

/// A point on both surfaces near `p`: try a bounded local Newton correction
/// first; fall back to alternating projections when normals are singular or
/// the step cannot be validated. The later curve-fit residual check remains mandatory.
fn onto_both(a: &sk::FaceSurface, b: &sk::FaceSurface, p: P3) -> P3 {
    if let Some(q) = refine_intersection_seed(a, b, v3(p)) {
        return p3(q);
    }
    let mut x = v3(p);
    for _ in 0..400 {
        let Some(pa) = a.nearest(x) else { return p };
        let Some(pb) = b.nearest(pa) else { return p };
        let step = pb.dist(x);
        x = pb;
        if step < 1e-13 {
            break;
        }
    }
    match (a.nearest(x), b.nearest(x)) {
        (Some(qa), Some(qb))
            if qa.dist(x) < INTERSECTION_PROJECTION_TOL
                && qb.dist(x) < INTERSECTION_PROJECTION_TOL
                && x.dist(v3(p)) < INTERSECTION_SEED_LIMIT =>
        {
            p3(x)
        }
        _ => p,
    }
}

/// `count` points evenly spaced along a polyline (by length), ends kept.
fn resample(pts: &[P3], count: usize) -> Vec<P3> {
    if pts.len() < 2 || count < 2 {
        return pts.to_vec();
    }
    let mut acc = vec![0.];
    for w in pts.windows(2) {
        if let (Some(a), Some(b)) = (w.first(), w.get(1)) {
            let last = acc.last().copied().unwrap_or(0.);
            acc.push(last + norm(sub(*b, *a)));
        }
    }
    let total = acc.last().copied().unwrap_or(0.);
    if total <= 0. {
        return pts.to_vec();
    }
    let mut out = Vec::with_capacity(count);
    let mut j = 0usize;
    for i in 0..count {
        let s = total * i as f64 / (count - 1) as f64;
        while j + 2 < acc.len() && acc.get(j + 1).is_some_and(|&x| x < s) {
            j += 1;
        }
        let (a0, a1) = (
            acc.get(j).copied().unwrap_or(0.),
            acc.get(j + 1).copied().unwrap_or(total),
        );
        let t = if a1 > a0 {
            ((s - a0) / (a1 - a0)).clamp(0., 1.)
        } else {
            0.
        };
        let (Some(&p), Some(&q)) = (pts.get(j), pts.get(j + 1)) else {
            continue;
        };
        out.push(add(p, scale(sub(q, p), t)));
    }
    out
}

/// How far a fitted intersection curve may stray from its samples (mm).
pub const FIT_TOLERANCE: f64 = 1e-4;

/// Fit the samples, splitting an inadequate fit. Even the degree-one fallback must
/// satisfy the two-surface residual test (including interior points of each span).
fn fit_accurate(
    pts: &[P3],
    tolerance: f64,
    depth: usize,
    surfaces: (&sk::FaceSurface, &sk::FaceSurface),
    out: &mut Vec<Curve>,
    stop: Stop,
) -> R<()> {
    stopped(stop)?;
    let fitted = fit_points(pts, stop)?;
    if deviation(&fitted, pts, stop)? <= tolerance
        && surface_residual(&fitted, surfaces, stop)? <= tolerance
    {
        out.push(fitted);
        return Ok(());
    }
    if depth == 0 || pts.len() < 8 {
        let polyline = kb::curve_value(
            CurveGeometry::nurbs(NurbsCurve::polyline(pts.to_vec(), false)?),
            stop,
        )?;
        let residual = surface_residual(&polyline, surfaces, stop)?;
        if residual > tolerance || deviation(&polyline, pts, stop)? > tolerance {
            return Err(format!(
                "交線の近似が許容誤差 {tolerance} mm を満たしません（両面残差 {residual} mm）。"
            ));
        }
        out.push(polyline);
        return Ok(());
    }
    let mid = pts.len() / 2;
    let (Some(first), Some(second)) = (pts.get(..=mid), pts.get(mid..)) else {
        return Err("交線を分割できません。".into());
    };
    fit_accurate(first, tolerance, depth - 1, surfaces, out, stop)?;
    fit_accurate(second, tolerance, depth - 1, surfaces, out, stop)
}

/// Sample both surfaces at fixed subdivisions of every Bézier span. This estimates
/// residual; it does not certify the entire continuous span or trimmed-face membership.
fn surface_residual(
    curve: &Curve,
    (a, b): (&sk::FaceSurface, &sk::FaceSurface),
    stop: Stop,
) -> R<f64> {
    let (pieces, _) = kb::curve_pieces(curve, stop)?;
    let mut worst = 0.0f64;
    for piece in &pieces {
        stopped(stop)?;
        let n = 16 * piece.degree().max(1);
        for i in 0..=n {
            let p = v3(piece.point_at(i as f64 / n as f64));
            for surface in [a, b] {
                let q = surface.nearest(p).ok_or("交線の面への投影ができません。")?;
                let d = q.dist(p);
                if !d.is_finite() {
                    return Err("交線の残差が有限ではありません。".into());
                }
                worst = worst.max(d);
            }
        }
    }
    Ok(worst)
}

/// Largest distance from the points to the curve (to its fine polyline).
fn deviation(c: &Curve, points: &[P3], stop: Stop) -> R<f64> {
    let dense = kb::sample_curve(c, 24, stop)?;
    let mut worst = 0f64;
    for p in points {
        stopped(stop)?;
        let mut best = f64::INFINITY;
        for w in dense.windows(2) {
            let (Some(a), Some(b)) = (w.first(), w.get(1)) else {
                continue;
            };
            let ab = sub(*b, *a);
            let l2 = dot(ab, ab);
            let t = if l2 > 0. {
                (dot(sub(*p, *a), ab) / l2).clamp(0., 1.)
            } else {
                0.
            };
            best = best.min(norm(sub(*p, add(*a, scale(ab, t)))));
        }
        worst = worst.max(best);
    }
    Ok(worst)
}

/// A curve through points: a cubic NURBS interpolation through at most [`MAX_FIT_POINTS`] of
/// them (evenly picked), a polyline for fewer than four.
pub fn fit_points(points: &[P3], stop: Stop) -> R<Curve> {
    let mut pts: Vec<P3> = Vec::with_capacity(points.len());
    for p in points {
        if pts.last().is_none_or(|q| norm(sub(*p, *q)) > tol::ABS) {
            pts.push(*p);
        }
    }
    let closed = pts.len() > 3
        && pts
            .first()
            .zip(pts.last())
            .is_some_and(|(a, b)| norm(sub(*a, *b)) <= tol::ABS * 10.);
    if pts.len() > MAX_FIT_POINTS {
        let n = pts.len() - 1;
        pts = (0..MAX_FIT_POINTS)
            .map(|i| {
                let k = (i * n) / (MAX_FIT_POINTS - 1);
                pts.get(k).copied().unwrap_or([0.; 3])
            })
            .collect();
    }
    let geometry = if pts.len() >= 4 {
        let nurbs = if closed {
            // Closed: drop the repeated end and use a periodic cubic through the points'
            // control polygon (smooth across the seam).
            let mut ring = pts.clone();
            ring.pop();
            NurbsCurve::interpolate(&pts, 3, stop)
                .or_else(|_| NurbsCurve::uniform(ring, 3, true))?
        } else {
            NurbsCurve::interpolate(&pts, 3, stop)?
        };
        CurveGeometry::nurbs(nurbs)
    } else {
        CurveGeometry::nurbs(NurbsCurve::polyline(pts.clone(), false)?)
    };
    kb::curve_value(geometry, stop)
}

// ---------------------------------------------------------------------------------------------
// Trim, shell, fillet, offset, draft, transforms
// ---------------------------------------------------------------------------------------------

/// Cut a solid with the horizontal plane `z = height` and keep the part below (`keep_above` false)
/// or above. The cut face is exact (the plane).
pub fn trim_by_plane(b: &BrepValue, height: f64, keep_above: bool, stop: Stop) -> R<BrepValue> {
    kb::require_closed_brep("平面で切る", b, stop)?;
    if !height.is_finite() || height.abs() > kb::limits::MAX_COORDINATE {
        return Err("切る高さが無効です。".into());
    }
    let plane =
        Plane::from_normal(Vec3::new(0., 0., height), Vec3::Z).ok_or("平面を作れません。")?;
    let parts = kernel("平面で切る", stop, || {
        sk::split_by_plane(b.body(), &plane)
    })?;
    let mut best: Option<Body> = None;
    for part in parts {
        let m = kernel("体積", stop, || sk::measure(&part))?;
        let above = m.centroid.z > height;
        if above == keep_above {
            best = Some(match best {
                None => part,
                Some(acc) => kernel("平面で切る", stop, || {
                    sk::boolean(&acc, &part, sk::BoolOp::Union)
                })?
                .ok_or("平面で切る: 複数の部分を結合できませんでした。")?,
            });
        }
    }
    match best {
        Some(body) => kb::solid_result("平面で切る", body, stop),
        None => Err(format!(
            "平面 z = {height} の{}に残る部分がありません。高さを変えてください。",
            if keep_above { "上" } else { "下" }
        )),
    }
}

/// Shell uses positive thickness inward (the original convention), negative outward.
fn shell_thickness(thickness: f64) -> R<f64> {
    positive("厚みの絶対値", thickness.abs())?;
    Ok(thickness)
}

/// The offset kernel already detects local folds and unsupported corner joins. Keep its
/// diagnostic intact and add operation-specific advice; cancellation is not a geometry error.
fn thickness_refusal(message: String) -> String {
    if message == kb::STOPPED {
        return message;
    }
    let advice = if message.contains("fold the face over") || message.contains("curvature") {
        "局所曲率に対して厚みが大きすぎます。厚みを減らすか、方向を反転してください。"
    } else if message.contains("inside corner") || message.contains("gap does not close flat") {
        "角部でオフセット面を接合できません。厚みの方向や開口面を変更してください。"
    } else {
        "厚み、オフセット方向、境界の接続を確認してください。"
    };
    format!("{message} {advice}")
}

/// Reuse the kernel's existing planar-loop check. This is not a global surface/surface
/// intersection certificate, and does not replace the shared offset validation.
fn check_thickness_loops(what: &str, body: &Body, stop: Stop) -> R<()> {
    let crossed = kernel(what, stop, || body.crossed_face_loops())?;
    if crossed != 0 {
        return Err(format!(
            "{what}: 結果に自己交差した平面ループが {crossed} 個あります。厚みを減らしてください。"
        ));
    }
    Ok(())
}

pub(crate) fn shell_checked_result(what: &str, body: Body, stop: Stop) -> R<BrepValue> {
    check_thickness_loops(what, &body, stop)?;
    kb::solid_result(what, body, stop)
}

/// Construct only the requested remaining sheet, then delegate both the offset and its
/// boundary walls to Thicken. Do not reinterpret an index as a spatial face pick.
fn shell_thickened_sheet(
    b: &BrepValue,
    faces: &[usize],
    thickness: f64,
    stop: Stop,
) -> R<BrepValue> {
    stopped(stop)?;
    if b.body().shell_count() != 1 {
        return Err("シェル: 曲面・外向き経路は単一の閉じたシェルが必要です。".into());
    }
    let sheet = kernel("シェル（面を外す）", stop, || {
        sk::remove_faces(b.body(), faces)
    })?;
    let sheet_is_closed = kernel("シェル（残した面の検証）", stop, || {
        Ok(kb::has_closed_brep_topology(&sheet))
    })?;
    if sheet.face_count() != b.face_count() - faces.len() || sheet_is_closed {
        return Err("シェル: 指定した面を外した開いたシートを確認できません。".into());
    }
    let solid = kernel("シェル（厚みづけ）", stop, || {
        sk::thicken(&sheet, -thickness, false)
    })
    .map_err(thickness_refusal)?;
    shell_checked_result("シェル", solid, stop)
}

/// Hollow a solid with curved faces by removing exactly the selected native face and
/// thickening the remaining sheet inward.
pub fn shell_curved(b: &BrepValue, thickness: f64, open: usize, stop: Stop) -> R<BrepValue> {
    let t = positive("厚み", thickness)?;
    kb::require_closed_brep("シェル", b, stop)?;
    if open >= b.face_count() {
        return Err(format!(
            "面番号 {open} はありません（0〜{}）。",
            b.face_count().saturating_sub(1)
        ));
    }
    if b.face_count() == 1 {
        return Err("シェル: 少なくとも1面を残してください。".into());
    }
    shell_thickened_sheet(b, &[open], t, stop)
}

/// Open the listed faces of a closed solid. Positive thickness retains the existing
/// inward planar shell path; negative thickness thickens the remaining sheet outward
/// with the kernel's existing boundary and corner joins (not a sharp-miter guarantee).
pub fn shell_faces(b: &BrepValue, thickness: f64, faces: &[usize], stop: Stop) -> R<BrepValue> {
    let t = shell_thickness(thickness)?;
    kb::require_closed_brep("複数面シェル", b, stop)?;
    if faces.is_empty() {
        return Err("複数面シェル: 開ける面番号を 1 つ以上指定してください。".into());
    }
    if faces.len() > 64 {
        return Err(format!(
            "複数面シェル: 開ける面は 64 個までです（{} 個指定されました）。",
            faces.len()
        ));
    }
    let mut seen: Vec<usize> = Vec::with_capacity(faces.len());
    for &face in faces {
        stopped(stop)?;
        if seen.contains(&face) {
            return Err(format!(
                "複数面シェル: 面番号 {face} が重複しています。面番号は 1 つずつ指定してください。"
            ));
        }
        seen.push(face);
    }
    let count = b.face_count();
    if let Some(face) = faces.iter().copied().find(|face| *face >= count) {
        return Err(format!(
            "複数面シェル: 面番号 {face} はありません（0〜{} を指定してください）。",
            count.saturating_sub(1)
        ));
    }
    if faces.len() == count {
        return Err("複数面シェル: 少なくとも1面を残してください。".into());
    }
    if t < 0.0 {
        return shell_thickened_sheet(b, faces, t, stop);
    }
    match kernel("複数面シェル", stop, || {
        sk::shell_convex_by_face_indices(b.body(), faces, t)
    }) {
        Ok(body) => shell_checked_result("複数面シェル", body, stop),
        Err(e) if e == kb::STOPPED => Err(e),
        Err(e) if e.contains("selected opening is too narrow for the requested thickness") => {
            Err("複数面シェル: この厚みでは指定した面に開口が残りません。厚みを減らすか、開ける面を変えてください。".into())
        }
        Err(e) if e.contains("indexed shell did not cut the cavity") => {
            Err("複数面シェル: 空洞を切り抜けませんでした。厚みや指定した面を確認してください。".into())
        }
        Err(planar) if planar.contains("bodies with curved faces")
            || planar.contains("shell and draft of non-convex bodies")
            || planar.contains("cannot open only part of a coplanar support") =>
        {
            // Only an unsupported planar route may fall back. A failed cavity construction
            // or internal error must not become a different apparently successful operation.
            match shell_thickened_sheet(b, faces, t, stop) {
                Ok(result) => Ok(result),
                Err(e) if e == kb::STOPPED => Err(e),
                Err(curved) => Err(format!(
                    "複数面シェル: 平面の方法でも曲面の方法でも作れませんでした（平面: {planar}／曲面: {curved}）。厚みを変えるか、開ける面を減らしてください。"
                )),
            }
        }
        Err(e) => Err(thickness_refusal(e)),
    }
}

/// The number of the highest face (the usual one to open for a cup).
pub fn top_face(b: &BrepValue, stop: Stop) -> R<usize> {
    let faces = kernel("面の取得", stop, || {
        b.body().faces(tol::body_chord(b.body()))
    })?;
    faces
        .iter()
        .enumerate()
        .max_by(|x, y| x.1.centroid.z.total_cmp(&y.1.centroid.z))
        .map(|(i, _)| i)
        .ok_or_else(|| "面がありません。".to_string())
}

/// Fillet one edge with radius `r0` at its start and `r1` at its end. A straight edge between two
/// planar faces takes the exact straight-edge blend. A curved edge (an arc, or a NURBS edge from a
/// boolean) is rolled by a ball whose radius follows the same law along it, as long as the kernel
/// can fit that blend; where it cannot, the error says why and what to change.
pub fn fillet_variable(b: &BrepValue, edge: usize, r0: f64, r1: f64, stop: Stop) -> R<BrepValue> {
    let (r0, r1) = (positive("始点の半径", r0)?, positive("終点の半径", r1)?);
    kb::require_closed_brep("可変フィレット", b, stop)?;
    let edges = kernel("稜線の取得", stop, || {
        b.body().edges(tol::body_chord(b.body()))
    })?;
    let e = edges.get(edge).ok_or_else(|| {
        format!(
            "稜線番号 {edge} はありません（0〜{}）。",
            edges.len().saturating_sub(1)
        )
    })?;
    let start = e.points.first().copied().ok_or("稜線が空です。")?;
    let body = kernel("可変フィレット", stop, || {
        sk::fillet_variable(b.body(), e.mid, start, r0, r1)
    })
    .map_err(variable_fillet_refusal)?;
    kb::solid_result("可変フィレット", body, stop)
}

/// The refusal of a variable fillet in Japanese, with the way out. The kernel names the cause in
/// English inside `message`; the cases a user can change get their own advice.
fn variable_fillet_refusal(message: String) -> String {
    let advice = if message.contains("runs to zero along a curved edge") {
        "曲線の稜線では、端の半径を 0 にできません。端の半径を正の値にするか、直線の稜線で試してください。"
    } else if message.contains("accuracy and section limits") {
        "曲線に沿って半径が変わる形を、許容差の中で作れませんでした。両端の半径の差を小さくするか、稜線を分けて別々に丸めてください。"
    } else if message.contains("larger than the neighbouring faces") {
        // The law is carried past each end of the edge with its own end slope,
        // so a steep law can push the end of the blend beyond the side faces.
        "曲線の稜線では、半径の変化に沿って端の先まで伸ばした丸めが両側の面に収まりません。両端の半径の差を小さくするか、半径を小さくしてください。"
    } else {
        "曲線の稜線では、稜線の形と両側の面の組み合わせによって計算できない場合があります。両側の面を確かめるか、半径を変えて試してください。"
    };
    format!("{message} {advice}")
}

/// Every face offset by `distance` along its outward normal (negative: inward), as one sheet.
pub fn offset_surface(b: &BrepValue, distance: f64, stop: Stop) -> R<BrepValue> {
    if !distance.is_finite() || distance.abs() > kb::limits::MAX_COORDINATE {
        return Err("オフセット距離が無効です。".into());
    }
    let faces: Vec<usize> = (0..b.face_count()).collect();
    let body = kernel("オフセット面", stop, || {
        sk::offset_surface(b.body(), &faces, distance, 0.01)
    })?;
    brep(body, stop)
}

/// Tilt the vertical walls by `angle_deg` about their line on `z = 0`, leaning inward going up
/// (a draft for moulds and prints).
pub fn draft(b: &BrepValue, angle_deg: f64, stop: Stop) -> R<BrepValue> {
    if !angle_deg.is_finite() || angle_deg.abs() >= 89. {
        return Err("ドラフト角は -89° より大きく 89° より小さくしてください。".into());
    }
    let faces = kernel("面の取得", stop, || {
        b.body().faces(tol::body_chord(b.body()))
    })?;
    let walls: Vec<Vec3> = faces
        .iter()
        .filter(|f| f.plane_normal.is_some_and(|n| n.z.abs() < 1e-6))
        .map(|f| f.centroid)
        .collect();
    if walls.is_empty() {
        return Err("垂直な側面がありません。ドラフト角は垂直な壁に付けます。".into());
    }
    let neutral = Plane::XY;
    let body = kernel("ドラフト角", stop, || {
        sk::draft(b.body(), &walls, &neutral, Vec3::Z, angle_deg.to_radians())
    })?;
    brep(body, stop)
}

/// Column-major 4x4 matrix of a linear map plus translation.
fn matrix(m: [[f64; 3]; 3], t: P3) -> [[f64; 4]; 4] {
    [
        [m[0][0], m[1][0], m[2][0], 0.],
        [m[0][1], m[1][1], m[2][1], 0.],
        [m[0][2], m[1][2], m[2][2], 0.],
        [t[0], t[1], t[2], 1.],
    ]
}

/// Mirror across the plane `axis = 0` (0 = X, 1 = Y, 2 = Z), optionally keeping the original
/// (joined with a union when they touch, else both bodies in one).
pub fn mirror(b: &BrepValue, axis: usize, keep: bool, stop: Stop) -> R<Vec<BrepValue>> {
    if axis > 2 {
        return Err("軸は 0（X）・1（Y）・2（Z）にしてください。".into());
    }
    let mut m = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
    if let Some(row) = m.get_mut(axis)
        && let Some(x) = row.get_mut(axis)
    {
        *x = -1.;
    }
    let mirrored = kernel("ミラー", stop, || {
        sk::transform_matrix(b.body(), matrix(m, [0.; 3]))
    })?;
    let mirrored = brep(mirrored, stop)?;
    if !keep {
        return Ok(vec![mirrored]);
    }
    match kb::boolean(b, &mirrored, kb::Bool::Union, stop) {
        Ok(u) => Ok(vec![u]),
        Err(_) => Ok(vec![b.clone(), mirrored]),
    }
}

/// `count` copies, each moved by `step` from the one before.
pub fn linear_array(b: &BrepValue, step: P3, count: usize, stop: Stop) -> R<Vec<BrepValue>> {
    if !(1..=500).contains(&count) || step.iter().any(|x| !x.is_finite()) {
        return Err("個数は 1〜500、間隔は有限な値にしてください。".into());
    }
    if b.weight().saturating_mul(count) > 40_000_000 {
        return Err("配列が大きすぎます。個数を減らしてください。".into());
    }
    let mats: Vec<[[f64; 4]; 4]> = (1..count)
        .map(|i| {
            matrix(
                [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
                scale(step, i as f64),
            )
        })
        .collect();
    let mut out = vec![b.clone()];
    out.extend(transformed_copies(b, &mats, "配列", stop)?);
    Ok(out)
}

/// `count` copies turned evenly about the Z axis over `angle_deg`.
pub fn polar_array(b: &BrepValue, count: usize, angle_deg: f64, stop: Stop) -> R<Vec<BrepValue>> {
    if !(1..=500).contains(&count) || !angle_deg.is_finite() || angle_deg.abs() > 360. {
        return Err("個数は 1〜500、角度は -360〜360 にしてください。".into());
    }
    if b.weight().saturating_mul(count) > 40_000_000 {
        return Err("配列が大きすぎます。個数を減らしてください。".into());
    }
    let full = (angle_deg.abs() - 360.).abs() < 1e-9;
    let steps = if full || count == 1 {
        count.max(1)
    } else {
        count - 1
    };
    let mats: Vec<[[f64; 4]; 4]> = (1..count)
        .map(|i| {
            let a = (angle_deg * i as f64 / steps as f64).to_radians();
            let (s, c) = a.sin_cos();
            matrix([[c, -s, 0.], [s, c, 0.], [0., 0., 1.]], [0.; 3])
        })
        .collect();
    let mut out = vec![b.clone()];
    out.extend(transformed_copies(b, &mats, "円形配列", stop)?);
    Ok(out)
}

/// Worker threads for independent copies (the machine's cores, at most 8).
fn workers() -> usize {
    std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .clamp(1, 8)
}

mod preview_batch;

/// Transformed copies of a body, meshed with a bounded, ordered shape dispatcher.
/// The caller's cancellation predicate stays on the evaluation thread. Workers
/// see its mirrored flag between existing kernel calls; native triangulation
/// already in progress is not forcibly interrupted.
pub fn transformed_copies(
    b: &BrepValue,
    mats: &[[[f64; 4]; 4]],
    what: &str,
    stop: Stop,
) -> R<Vec<BrepValue>> {
    preview_batch::run(mats.len(), workers(), what, stop, |index, cancelled| {
        let body = kernel(what, cancelled, || {
            sk::transform_matrix(b.body(), mats[index])
        })?;
        brep(body, cancelled)
    })
}

/// A round pipe of `radius` along a rail: an exact circle at the rail's start, swept.
pub fn pipe(rail: &Curve, radius: f64, stop: Stop) -> R<BrepValue> {
    let r = positive("半径", radius)?;
    let pts = kb::sample_curve(rail, 6, stop)?;
    let (Some(&start), Some(&next)) = (pts.first(), pts.get(1)) else {
        return Err("レール曲線が短すぎます。".into());
    };
    let is_polyline = rail
        .geometry
        .as_ref()
        .is_none_or(|geometry| geometry.as_nurbs().is_some_and(|nurbs| nurbs.degree() == 1));
    if is_polyline {
        reject_crossing_pipe_rail(&pts, stop)?;
    }
    // A closed non-planar rail (a knot, a saddle loop) has no corner at its start: the
    // circle stands square to the tangent through it, as the sweep's stations do. Planar
    // rails keep the leading chord, unchanged.
    let before = match pts.as_slice() {
        [.., before, last] if pts.len() > 3 && norm(sub(*last, start)) <= tol::ABS => Some(*before),
        _ => None,
    }
    .filter(|_| kb::fit_plane(&pts, None).is_err());
    let tangent =
        unit(sub(next, before.unwrap_or(start))).ok_or("レールの向きを決められません。")?;
    let circle = CurveGeometry::circle(start, tangent, r)?;
    let profile = kb::curve_value(circle, stop)?;
    kb::sweep1(&profile, rail, stop)
}

/// A self-crossing polygonal centerline cannot define an embedded pipe.
fn reject_crossing_pipe_rail(points: &[P3], stop: Stop) -> R<()> {
    let closed = points
        .first()
        .zip(points.last())
        .is_some_and(|(a, b)| norm(sub(*a, *b)) <= tol::ABS);
    let mut bounds: Vec<_> = points
        .windows(2)
        .enumerate()
        .map(|(index, edge)| {
            let low: P3 = std::array::from_fn(|axis| edge[0][axis].min(edge[1][axis]));
            let high: P3 = std::array::from_fn(|axis| edge[0][axis].max(edge[1][axis]));
            (index, low, high)
        })
        .collect();
    let extent: P3 = std::array::from_fn(|axis| {
        let lo = bounds
            .iter()
            .map(|(_, low, _)| low[axis])
            .fold(f64::INFINITY, f64::min);
        let hi = bounds
            .iter()
            .map(|(_, _, high)| high[axis])
            .fold(f64::NEG_INFINITY, f64::max);
        hi - lo
    });
    let axis = (0..3)
        .max_by(|&i, &j| extent[i].total_cmp(&extent[j]))
        .ok_or("レールの範囲を取得できません。")?;
    let last = bounds.len() - 1;
    bounds.sort_unstable_by(|a, b| a.1[axis].total_cmp(&b.1[axis]));
    for (offset, &(a, a_lo, a_hi)) in bounds.iter().enumerate() {
        stopped(stop)?;
        for &(b, b_lo, b_hi) in &bounds[offset + 1..] {
            if b_lo[axis] > a_hi[axis] + tol::ABS {
                break;
            }
            let separation = a.abs_diff(b);
            if separation <= 1 || (closed && separation == last) {
                continue;
            }
            if (0..3).any(|i| a_lo[i] > b_hi[i] + tol::ABS || b_lo[i] > a_hi[i] + tol::ABS) {
                continue;
            }
            let (p, q) = crate::gh_curve_surface::closest_segments(
                points[a],
                points[a + 1],
                points[b],
                points[b + 1],
            );
            if norm(sub(p, q)) <= tol::ABS {
                return Err(
                    "精密パイプのレールが自己交差しています。交差しない曲線に変更してください。"
                        .into(),
                );
            }
        }
    }
    Ok(())
}

/// A planar face filling a closed planar curve (a patch).
pub fn planar_patch(c: &Curve, stop: Stop) -> R<BrepValue> {
    let (plane, lp) = kb::profile(c, None, stop)?;
    let region = solidcraft_geom::Region2 {
        outer: lp,
        holes: Vec::new(),
    };
    let body = kernel("パッチ", stop, || sk::patch_region(&plane, &region))?;
    brep(body, stop)
}

/// Fill a picked, closed loop of native B-rep edges as a separate trimmed sheet.
/// The kernel supports G0/G1/G2 per edge and interior points through `PatchSpec`.
/// `max_sampled_curvature_mismatch` is an optional limit in 1/mm on the kernel's
/// reported cross-boundary curvature residual (not a certification of full G2).
/// Preview contact checks are bounded, approximate, and intentionally fail closed.
/// Neither the source body nor the legacy planar ExactPatch node is changed.
pub fn multi_sided_patch(
    source: &BrepValue,
    picks: &[P3],
    spec: &sk::PatchSpec,
    max_sampled_curvature_mismatch: Option<f64>,
    stop: Stop,
) -> R<(BrepValue, sk::PatchReport)> {
    stopped(stop)?;
    if picks.is_empty()
        || picks.len() > solidcraft_geom::fill::MAX_LOOP_POINTS / 32
        || picks.iter().flatten().any(|x| !x.is_finite())
    {
        return Err("多辺パッチ: 有効な閉じた境界の稜線を指定してください。".into());
    }
    if max_sampled_curvature_mismatch.is_some_and(|x| !x.is_finite() || x < 0.0) {
        return Err("多辺パッチ: 曲率誤差の上限は有限の非負値を指定してください。".into());
    }
    let picks: Vec<Vec3> = picks.iter().copied().map(v3).collect();
    let (body, report) = kernel("多辺パッチ", stop, || {
        sk::patch_edges_report(source.body(), &picks, spec)
    })?;
    if let Some(limit) = max_sampled_curvature_mismatch
        && (!report.general
            || report.curvature_samples == 0
            || !report.curvature_mismatch.is_finite()
            || report.curvature_mismatch > limit)
    {
        return Err("多辺パッチ: 指定した曲率誤差上限を確認できません。".into());
    }
    let patch = brep(body, stop)?;
    if patch.face_count() != 1 || patch.preview().triangles.is_empty() {
        return Err("多辺パッチ: 有効な単一の面を生成できませんでした。".into());
    }
    let contacts = crate::mesh_geometry_checks::nonadjacent_contacts(patch.preview(), stop)?;
    if contacts != 0 {
        return Err(format!(
            "多辺パッチ: プレビューに自己接触の候補が {contacts} 件あります。"
        ));
    }
    stopped(stop)?;
    Ok((patch, report))
}

// ---------------------------------------------------------------------------------------------
// Curve tools (NODES-native, exact NURBS)
// ---------------------------------------------------------------------------------------------

fn geometry(c: &Curve) -> R<CurveGeometry> {
    match &c.geometry {
        Some(g) => Ok(g.clone()),
        None => Ok(CurveGeometry::nurbs(NurbsCurve::polyline(
            c.points.clone(),
            c.closed,
        )?)),
    }
}

/// Position, unit tangent and curvature vector at normalized parameter `t`.
fn frame(g: &CurveGeometry, t: f64) -> R<(P3, P3, P3)> {
    let [p, d1, d2] = g.derivatives(t)?;
    let speed2 = dot(d1, d1);
    let tangent = unit(d1).ok_or("曲線の向きを決められません（速さが 0）。")?;
    let k = scale(sub(d2, scale(tangent, dot(d2, tangent))), 1. / speed2);
    Ok((p, tangent, k))
}

// Continuity diagnostics use their own stable length and one-sided jets.
// The frame used for constructing blends and matching curves is unchanged.
fn continuity_norm(v: P3) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}

/// Convert a regular one-sided parameter jet to derivatives in oriented arc length.
/// The initial affine rescaling makes the local speed one. A, B and C below
/// are the first three derivatives of speed in that rescaled parameter.
fn continuity_arc_jet(
    g: &CurveGeometry,
    t: f64,
    order: usize,
    side: crate::curve_geometry::KnotSide,
    line_direction: Option<P3>,
) -> R<Vec<P3>> {
    if let Some(direction) = line_direction {
        // Evaluate the point on the same side but do not obtain tangent
        // direction by subtracting nearly coincident rounded derivatives.
        let mut jet = vec![[0.; 3]; order + 1];
        jet[0] = g.derivative_jet(t, 0, side)?[0];
        jet[1] = scale(direction, 1. / continuity_norm(direction));
        return Ok(jet);
    }
    let mut jet = g.derivative_jet(t, order, side)?;
    let speed = continuity_norm(jet[1]);
    if !(speed > 0. && speed.is_finite()) {
        return Err("連続性を判定できません（接線の速さが 0 または非有限）。".into());
    }
    for (k, d) in jet.iter_mut().enumerate().skip(1) {
        for _ in 0..k {
            *d = d.map(|x| x / speed);
        }
    }
    let tangent = jet[1];
    let a = jet[2];
    let ds = dot(tangent, a);
    jet[2] = sub(a, scale(tangent, ds));
    if order >= 3 {
        let b = jet[3];
        let dds = dot(a, a) + dot(tangent, b) - ds * ds;
        let inv3 = 3. * ds * ds - dds;
        jet[3] = add(sub(b, scale(a, 3. * ds)), scale(tangent, inv3));
        if order >= 4 {
            let c = jet[4];
            let ddds = 3. * dot(a, b) + dot(tangent, c) - 3. * ds * dds;
            let inv4 = -15. * ds * ds * ds + 10. * ds * dds - ddds;
            jet[4] = add(
                add(
                    sub(c, scale(b, 6. * ds)),
                    scale(a, 15. * ds * ds - 4. * dds),
                ),
                scale(tangent, inv4),
            );
        }
    }
    if jet.iter().flatten().any(|x| !x.is_finite()) {
        return Err("連続性の弧長微分が有限ではありません。".into());
    }
    Ok(jet)
}

/// Absolute residual and a symmetric, analysis-local relative/absolute tolerance.
/// The 1e-4 floor is in the units of the compared derivative (mm^(1-order)).
fn continuity_residual(a: P3, b: P3) -> R<(f64, bool)> {
    let delta = continuity_norm(sub(a, b));
    let magnitude = continuity_norm(a).max(continuity_norm(b));
    if !(delta.is_finite() && magnitude.is_finite()) {
        return Err("連続性の微分差が有限ではありません。".into());
    }
    Ok((delta, delta <= 1e-4 * (1. + magnitude)))
}

/// How two regular curves meet: the end of `a` against the start of `b`.
/// Returns [grade (-1 = apart, 0..=4 = G0..G4), gap (mm), tangent angle (degrees),
/// curvature-vector difference (1/mm)]. Higher orders compare oriented arc-length
/// derivatives, not raw parameter derivatives. Unavailable or nonfinite required
/// jets are errors, not zero derivatives or a guessed lower grade.
pub fn continuity(a: &Curve, b: &Curve) -> R<[f64; 4]> {
    use crate::curve_geometry::KnotSide;

    let (ga, gb) = (geometry(a)?, geometry(b)?);
    let line_a = ga.certified_regular_linear_direction(1., KnotSide::Left)?;
    let line_b = gb.certified_regular_linear_direction(0., KnotSide::Right)?;
    let ja = continuity_arc_jet(&ga, 1., 2, KnotSide::Left, line_a)?;
    let jb = continuity_arc_jet(&gb, 0., 2, KnotSide::Right, line_b)?;
    let gap = if line_a.is_some() && line_b.is_some() && ga.same_continuous_nurbs_join(&gb) {
        // One mathematical point, even when separately recentered
        // one-sided jets round its position differently.
        0.
    } else {
        continuity_norm(sub(ja[0], jb[0]))
    };
    let angle = continuity_norm(cross(ja[1], jb[1]))
        .atan2(dot(ja[1], jb[1]))
        .to_degrees();
    let (dk, g2) = continuity_residual(ja[2], jb[2])?;
    if !(gap.is_finite() && angle.is_finite()) {
        return Err("連続性の位置差または角度が有限ではありません。".into());
    }

    let mut level = if gap > tol::ABS {
        -1.
    } else if angle > 0.01 {
        0.
    } else if !g2 {
        1.
    } else {
        2.
    };
    if level == 2. && line_a.is_some() && line_b.is_some() {
        // Both inward regular lines have zero higher arc-length derivatives.
        level = 4.;
    } else if level == 2. {
        // Do not require a fourth derivative merely to prove a third-order break.
        for order in 3..=4 {
            let ja = continuity_arc_jet(&ga, 1., order, KnotSide::Left, line_a)?;
            let jb = continuity_arc_jet(&gb, 0., order, KnotSide::Right, line_b)?;
            if !continuity_residual(ja[order], jb[order])?.1 {
                break;
            }
            level = order as f64;
        }
    }
    Ok([level, gap, angle, dk])
}

/// A blend curve from the end of `a` to the start of `b`: a cubic Bézier with matching tangents
/// (G1) or a quintic with matching tangents and curvature (G2). `bulge` scales the tangents.
pub fn blend_curve(a: &Curve, b: &Curve, g2: bool, bulge: f64, stop: Stop) -> R<Curve> {
    if !(bulge.is_finite() && bulge > 0.01 && bulge <= 10.) {
        return Err("ふくらみは 0.01〜10 にしてください。".into());
    }
    let (pa, ta, ka) = frame(&geometry(a)?, 1.)?;
    let (pb, tb, kb_) = frame(&geometry(b)?, 0.)?;
    let d = norm(sub(pb, pa));
    if d <= tol::ABS {
        return Err("2 本の曲線の端がすでに重なっています。".into());
    }
    let speed = d * bulge;
    let points = if g2 {
        let (v0, v1) = (scale(ta, speed), scale(tb, speed));
        let (a0, a1) = (scale(ka, speed * speed), scale(kb_, speed * speed));
        let p1 = add(pa, scale(v0, 0.2));
        let p2 = add(sub(scale(p1, 2.), pa), scale(a0, 0.05));
        let p4 = sub(pb, scale(v1, 0.2));
        let p3 = add(sub(scale(p4, 2.), pb), scale(a1, 0.05));
        vec![pa, p1, p2, p3, p4, pb]
    } else {
        vec![
            pa,
            add(pa, scale(ta, speed / 3.)),
            sub(pb, scale(tb, speed / 3.)),
            pb,
        ]
    };
    kb::curve_value(CurveGeometry::nurbs(NurbsCurve::bezier(points)?), stop)
}

/// Change the end of `a` so that it meets the start of `b` with G0, G1 or G2 continuity, by
/// moving the last one, two or three control points of `a` (a non-rational NURBS with a clamped end).
pub fn match_curve(a: &Curve, b: &Curve, level: usize, stop: Stop) -> R<Curve> {
    let ga = geometry(a)?;
    let n = ga
        .as_nurbs()
        .ok_or("合わせる曲線は NURBS にしてください（「曲線を再構築」を通すと確実です）。")?;
    if ga.domain() != n.domain() {
        return Err("向きを反転した・切り出した曲線は、先に「曲線を再構築」してください。".into());
    }
    let p = n.degree();
    let mut pts = n.control_points();
    let weights = n.weights();
    let knots = n.knots().to_vec();
    if weights.iter().any(|w| (w - 1.).abs() > 1e-12) {
        return Err(
            "重み付き（有理）曲線は合わせられません。「曲線を再構築」を通してください。".into(),
        );
    }
    let count = pts.len();
    if level > 2 || count < level + 2 || p < level.max(1) {
        return Err("制御点が足りません。G2 には制御点 4 個以上・次数 2 以上が必要です。".into());
    }
    let last = count - 1;
    let end = n.domain()[1];
    // With an unclamped end, the last control is not the actual endpoint;
    // applying these formulas would silently miss the requested continuity.
    if knots.iter().rev().take(p + 1).any(|&k| k != end) {
        return Err("曲線 A の終端をクランプしてください。".into());
    }
    let target = geometry(b)?;
    let set = |pts: &mut Vec<P3>, i: usize, v: P3| {
        if let Some(slot) = pts.get_mut(i) {
            *slot = v;
        }
    };
    if level == 0 {
        // A position match does not require the target's tangent or curvature.
        set(&mut pts, last, target.point(0.)?);
    } else {
        let (pb, tb, kb_) = frame(&target, 0.)?;
        let k = |i: usize| knots.get(i).copied().unwrap_or(0.);
        // Native end derivative of `a` now; its length is kept.
        let [_, d1, _] = n.derivatives(end)?;
        let speed = norm(d1).max(tol::ABS);
        set(&mut pts, last, pb);
        let q1 = scale(tb, speed);
        let span = k(last + p) - k(last);
        if span <= 0. {
            return Err("曲線の端のノットが重なっています。".into());
        }
        let p_prev = sub(pb, scale(q1, span / p as f64));
        set(&mut pts, last - 1, p_prev);
        if level >= 2 {
            let c2 = scale(kb_, speed * speed);
            let span2 = k(last + p - 1) - k(last);
            let span3 = k(last + p - 1) - k(last - 1);
            if span2 <= 0. || span3 <= 0. || p < 2 {
                return Err("曲線の端のノットが重なっています。".into());
            }
            let q0 = sub(q1, scale(c2, span2 / (p - 1) as f64));
            set(&mut pts, last - 2, sub(p_prev, scale(q0, span3 / p as f64)));
        }
    }
    let curve = NurbsCurve::new(p, pts, weights, knots)?;
    kb::curve_value(CurveGeometry::nurbs(curve), stop)
}

/// A curvature comb: at `count` points, a line from the curve along the curvature vector,
/// `scale_mm` long per 1/mm of curvature (Rhino's CurvatureGraph).
pub fn curvature_comb(c: &Curve, count: usize, scale_mm: f64, stop: Stop) -> R<Vec<Curve>> {
    if !(2..=1000).contains(&count) || !(scale_mm.is_finite() && scale_mm > 0.) {
        return Err("本数は 2〜1000、倍率は 0 より大きくしてください。".into());
    }
    let g = geometry(c)?;
    let mut out = Vec::with_capacity(count + 1);
    let mut tips = Vec::with_capacity(count);
    for i in 0..count {
        stopped(stop)?;
        let t = i as f64 / (count - 1) as f64;
        let (p, _, k) = frame(&g, t)?;
        let tip = sub(p, scale(k, scale_mm));
        tips.push(tip);
        out.push(Curve {
            points: vec![p, tip],
            closed: false,
            geometry: None,
        });
    }
    out.push(Curve {
        points: tips,
        closed: false,
        geometry: None,
    });
    Ok(out)
}

mod curve_offset;

/// Offset a planar curve: analytic lines and verified circular conics retain their
/// rational representation. Other smooth curves use a bounded, sampled NURBS fit.
pub fn offset_curve(c: &Curve, distance: f64, stop: Stop) -> R<Curve> {
    curve_offset::run(c, distance, stop)
}

// ---------------------------------------------------------------------------------------------
// Analysis meshes and diagnostics
// ---------------------------------------------------------------------------------------------

/// Area-weighted vertex normals of a triangle mesh.
fn vertex_normals(m: &crate::model::Mesh) -> Vec<P3> {
    let mut n = vec![[0.; 3]; m.vertices.len()];
    for t in &m.triangles {
        let p = |i: u32| m.vertices.get(i as usize).copied().unwrap_or([0.; 3]);
        let f = cross(sub(p(t[1]), p(t[0])), sub(p(t[2]), p(t[0])));
        for &i in t {
            if let Some(slot) = n.get_mut(i as usize) {
                *slot = add(*slot, f);
            }
        }
    }
    n.into_iter()
        .map(|v| unit(v).unwrap_or([0., 0., 1.]))
        .collect()
}

/// The parts of each triangle where the linear scalar `f` (given at its corners) lies in a band
/// `[k, k + 0.5)` for an integer k (Sutherland–Hodgman clipping against the band's levels).
fn bands(m: &crate::model::Mesh, f: &[f64], stop: Stop) -> R<crate::model::Mesh> {
    let mut out = crate::model::Mesh::default();
    for t in &m.triangles {
        stopped(stop)?;
        let poly: Vec<(P3, f64)> = t
            .iter()
            .map(|&i| {
                (
                    m.vertices.get(i as usize).copied().unwrap_or([0.; 3]),
                    f.get(i as usize).copied().unwrap_or(0.),
                )
            })
            .collect();
        let lo = poly.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
        let hi = poly.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
        if !(lo.is_finite() && hi.is_finite()) || hi - lo > 1e4 {
            continue;
        }
        let mut k = lo.floor();
        while k <= hi {
            let clip = |poly: Vec<(P3, f64)>, level: f64, keep_above: bool| -> Vec<(P3, f64)> {
                let inside = |v: f64| if keep_above { v >= level } else { v < level };
                let mut res = Vec::with_capacity(poly.len() + 2);
                for i in 0..poly.len() {
                    let (Some(&a), Some(&b)) = (poly.get(i), poly.get((i + 1) % poly.len())) else {
                        continue;
                    };
                    if inside(a.1) {
                        res.push(a);
                    }
                    if inside(a.1) != inside(b.1) && (b.1 - a.1).abs() > 1e-300 {
                        let s = (level - a.1) / (b.1 - a.1);
                        res.push((add(a.0, scale(sub(b.0, a.0), s)), level));
                    }
                }
                res
            };
            let piece = clip(clip(poly.clone(), k, true), k + 0.5, false);
            if piece.len() >= 3 {
                let base = out.vertices.len() as u32;
                out.vertices.extend(piece.iter().map(|p| p.0));
                for j in 1..piece.len() as u32 - 1 {
                    out.triangles.push([base, base + j, base + j + 1]);
                }
            }
            k += 1.;
        }
        if out.triangles.len() > kb::limits::MAX_TRIANGLES {
            return Err("縞が細かすぎます。本数を減らしてください。".into());
        }
    }
    Ok(out)
}

/// Zebra stripes (isophotes): the dark stripes of the reflection of parallel light bars along
/// `axis` (0 = X, 1 = Y, 2 = Z), as a mesh lifted slightly off the surface. Stripes that break
/// or kink across an edge show where the surfaces are not G1 or G2.
pub fn zebra(b: &BrepValue, stripes: f64, axis: usize, stop: Stop) -> R<crate::model::Mesh> {
    if !(stripes.is_finite() && (1. ..=200.).contains(&stripes)) || axis > 2 {
        return Err("縞の本数は 1〜200、向きは 0〜2 にしてください。".into());
    }
    let m = b.preview();
    let normals = vertex_normals(m);
    let mut dir = [0.; 3];
    if let Some(d) = dir.get_mut(axis) {
        *d = 1.;
    }
    let f: Vec<f64> = normals
        .iter()
        .map(|n| stripes * dot(*n, dir).clamp(-1., 1.).acos() / std::f64::consts::PI)
        .collect();
    let lift = tol::body_chord(b.body()) * 0.5;
    let lifted = crate::model::Mesh {
        vertices: m
            .vertices
            .iter()
            .zip(&normals)
            .map(|(p, n)| add(*p, scale(*n, lift)))
            .collect(),
        triangles: m.triangles.clone(),
    };
    bands(&lifted, &f, stop)
}

/// The surface that is steeper than `angle_deg` from the pull direction +Z (walls that would
/// need a draft for a mould, or overhangs for printing when negative angles are wanted).
pub fn draft_analysis(b: &BrepValue, angle_deg: f64, stop: Stop) -> R<crate::model::Mesh> {
    if !angle_deg.is_finite() || !(0. ..=89.).contains(&angle_deg) {
        return Err("角度は 0〜89° にしてください。".into());
    }
    let m = b.preview();
    let limit = angle_deg.to_radians().sin();
    let mut out = crate::model::Mesh::default();
    for t in &m.triangles {
        stopped(stop)?;
        let p = |i: u32| m.vertices.get(i as usize).copied().unwrap_or([0.; 3]);
        let Some(n) = unit(cross(sub(p(t[1]), p(t[0])), sub(p(t[2]), p(t[0])))) else {
            continue;
        };
        // Draft angle of a face: its tilt from the pull direction, asin(|n·z|).
        if n[2].abs() < limit {
            let base = out.vertices.len() as u32;
            out.vertices.extend([p(t[0]), p(t[1]), p(t[2])]);
            out.triangles.push([base, base + 1, base + 2]);
        }
    }
    if out.triangles.is_empty() {
        return Err(format!("抜き勾配 {angle_deg}° 未満の面はありません。"));
    }
    Ok(out)
}

/// Tolerance and validity check of a B-rep: [closed (1/0), faces, edges, shells, open mesh edges,
/// mesh watertight (1/0), crossed face loops, faces that did not mesh, volume (mm³, 0 if open),
/// chord tolerance used (mm), linear tolerance (mm)].
pub fn diagnose(b: &BrepValue, stop: Stop) -> R<Vec<f64>> {
    let body = b.body();
    let crossed = kernel("診断", stop, || body.crossed_face_loops()).unwrap_or(usize::MAX);
    let open = kb::boundary_edges(b.preview()).len();
    Ok(vec![
        f64::from(u8::from(b.is_closed())),
        b.face_count() as f64,
        b.edge_count() as f64,
        body.shell_count() as f64,
        open as f64,
        f64::from(u8::from(b.mesh_is_watertight())),
        if crossed == usize::MAX {
            -1.
        } else {
            crossed as f64
        },
        body.unmeshed_faces() as f64,
        b.volume().unwrap_or(0.),
        tol::body_chord(body),
        tol::ABS,
    ])
}

/// A sheet thickened into a closed solid (SolidCraft `thicken`: planes and cylinders exactly,
/// other faces fitted within 0.01 mm).
pub fn thicken(b: &BrepValue, thickness: f64, both: bool, stop: Stop) -> R<BrepValue> {
    if !thickness.is_finite()
        || thickness.abs() <= tol::ABS
        || thickness.abs() > kb::limits::MAX_COORDINATE
    {
        return Err("厚みは 0 以外の有限な値にしてください。".into());
    }
    stopped(stop)?;
    if b.body().is_mesh() {
        return Err("厚みをつける: B-rep の開いた面を指定してください。".into());
    }
    if b.native_is_closed() || b.is_closed() {
        return Err(
            "閉じた立体には厚みをつけられません。中空にするときは「シェル」を使ってください。"
                .into(),
        );
    }
    let body = kernel("厚みをつける", stop, || {
        sk::thicken(b.body(), thickness, both)
    })
    .map_err(thickness_refusal)?;
    check_thickness_loops("厚みをつける", &body, stop)?;
    // Preserve the native-closure contract for very thin bodies whose display mesh
    // may not resolve the separation between the two sides.
    kb::brep_solid("厚みをつける", body, stop)
}

// ---------------------------------------------------------------------------------------------
// Advanced solid editing (kernel evolution omega 07)
// ---------------------------------------------------------------------------------------------

fn edit_index(value: f64, count: usize, name: &str) -> R<usize> {
    if !value.is_finite() || value < 0. || value.fract() != 0. || value >= count as f64 {
        return Err(format!(
            "{name}番号 {value} は無効です（個数 {count}）。整数を指定してください。"
        ));
    }
    Ok(value as usize)
}

fn edit_edge_picks(b: &BrepValue, edge: f64, stop: Stop) -> R<Vec<Vec3>> {
    let only = if edge == -1. {
        Vec::new()
    } else {
        vec![edit_index(edge, b.edge_count(), "稜線")?]
    };
    let picks = kb::edge_picks(b, &only, stop)?;
    if !(1..=1000).contains(&picks.len()) {
        return Err("稜線は1〜1000本選択してください。".into());
    }
    Ok(picks)
}

fn require_solid_edit(b: &BrepValue, stop: Stop) -> R<()> {
    stopped(stop)?;
    if !b.is_closed() {
        return Err("閉じた B-rep 立体を接続してください。".into());
    }
    Ok(())
}

/// Require closed display topology and reject crossed individual face loops.
/// This is not a global face/face self-intersection certificate.
fn checked_solid_edit(body: Body, stop: Stop) -> R<BrepValue> {
    let crossed = kernel("編集結果の面ループ検査", stop, || {
        body.crossed_face_loops()
    })?;
    if crossed != 0 {
        return Err(format!(
            "編集結果に自己交差した面ループが {crossed} 個あります。"
        ));
    }
    let result = brep(body, stop)?;
    if !result.is_closed() {
        return Err("編集結果が閉じた立体になりません。元の形状は変更していません。".into());
    }
    Ok(result)
}

pub fn advanced_fillet(b: &BrepValue, size: f64, edge: f64, g2: bool, stop: Stop) -> R<BrepValue> {
    require_solid_edit(b, stop)?;
    let size = positive("フィレット寸法", size)?;
    let picks = edit_edge_picks(b, edge, stop)?;
    let body = kernel("高度なフィレット", stop, || {
        if g2 {
            sk::fillet_g2(b.body(), &picks, size)
        } else {
            sk::fillet_chord(b.body(), &picks, size)
        }
    })?;
    checked_solid_edit(body, stop)
}

pub fn fillet_each_edit(b: &BrepValue, edges: &[f64], radii: &[f64], stop: Stop) -> R<BrepValue> {
    require_solid_edit(b, stop)?;
    if edges.len() != radii.len() || !(1..=1000).contains(&edges.len()) {
        return Err("稜線と半径は同じ長さ（1〜1000）にしてください。".into());
    }
    let mut seen = std::collections::HashSet::new();
    let mut indices = Vec::with_capacity(edges.len());
    for &edge in edges {
        stopped(stop)?;
        let index = edit_index(edge, b.edge_count(), "稜線")?;
        if !seen.insert(index) {
            return Err(format!("稜線番号 {index} が重複しています。"));
        }
        indices.push(index);
    }
    for &radius in radii {
        positive("フィレット半径", radius)?;
    }
    let picks = kb::edge_picks(b, &indices, stop)?;
    let body = kernel("稜線別フィレット", stop, || {
        sk::fillet_each(b.body(), &picks, radii)
    })?;
    checked_solid_edit(body, stop)
}

pub fn advanced_chamfer(
    b: &BrepValue,
    distance: f64,
    second: f64,
    edge: f64,
    flip: f64,
    angle_mode: bool,
    stop: Stop,
) -> R<BrepValue> {
    require_solid_edit(b, stop)?;
    let distance = positive("第一面取り距離", distance)?;
    let side = if angle_mode {
        if !second.is_finite() || !(0.1..=179.9).contains(&second) {
            return Err("面取り角度は 0.1〜179.9 度にしてください。".into());
        }
        sk::ChamferSide::Angle(second.to_radians())
    } else {
        sk::ChamferSide::Distance(positive("第二面取り距離", second)?)
    };
    if flip != 0. && flip != 1. {
        return Err("基準面反転は 0 または 1 にしてください。".into());
    }
    let picks = edit_edge_picks(b, edge, stop)?;
    let body = kernel("角度・二距離面取り", stop, || {
        sk::chamfer_sides(b.body(), &picks, distance, side, flip == 1.)
    })?;
    checked_solid_edit(body, stop)
}

fn edit_distance(distance: f64) -> R<f64> {
    if !distance.is_finite() || distance.abs() > kb::limits::MAX_COORDINATE {
        return Err("距離は有限かつ ±1000000 mm 以内にしてください。".into());
    }
    Ok(distance)
}

pub fn offset_solid_edit(
    b: &BrepValue,
    face: Option<f64>,
    distance: f64,
    stop: Stop,
) -> R<BrepValue> {
    require_solid_edit(b, stop)?;
    let distance = edit_distance(distance)?;
    let selected = face
        .map(|v| edit_index(v, b.face_count(), "面"))
        .transpose()?;
    if distance == 0. {
        return Ok(b.clone());
    }
    let indices = selected.map(|i| [i]);
    let body = kernel("ソリッド・面オフセット", stop, || {
        sk::offset_solid_faces(b.body(), indices.as_ref().map(|a| a.as_slice()), distance)
    })?;
    checked_solid_edit(body, stop)
}

/// Volume, surface area and volume centroid from the kernel's refined tessellation.
#[derive(Clone, Copy, Debug)]
pub struct MassProperties {
    pub volume: f64,
    pub area: f64,
    pub centroid: P3,
}

/// Surface area for the ExactArea node: planar faces whose borders are read as straight lines
/// and circular arcs under a machine-scale bound derived from the body size and face plane
/// origin are summed analytically, as are cylinder patches whose control net proves a straight
/// axial extrusion of one circular arc and whose trims unroll to straight lines. Any other body
/// keeps the existing tessellated measurement.
/// The certified-area route does not populate or read the tessellated mass result.
pub fn exact_area(b: &BrepValue, stop: Stop) -> R<f64> {
    stopped(stop)?;
    if !b.body().is_mesh()
        && let Some(area) = b.body().certified_area(stop)
    {
        stopped(stop)?;
        if area.is_finite() && area >= 0.0 {
            return Ok(area);
        }
    }
    Ok(mass_properties(b, stop)?.area)
}

/// Mass properties of an exact body (`sk::measure_mass`, divergence theorem over a fine
/// tessellation). The volume and centroid are meaningful for closed bodies only.
pub fn mass_properties(b: &BrepValue, stop: Stop) -> R<MassProperties> {
    stopped(stop)?;
    if b.body().is_mesh() {
        return Err("メッシュではなく厳密 B-rep を接続してください。".into());
    }
    if let Some(value) = b.cached_native_mass() {
        // Apply the same explicit and ambient cancellation checks even on a warm hit.
        return kernel("質量特性", stop, || Ok(value));
    }
    let m = kernel("質量特性", stop, || sk::measure_mass(b.body()))?;
    let centroid = p3(m.centroid);
    if !(m.volume.is_finite() && m.area.is_finite() && centroid.iter().all(|c| c.is_finite())) {
        return Err("質量特性が有限の値になりませんでした。形状を確認してください。".into());
    }
    let value = MassProperties {
        volume: m.volume.abs(),
        area: m.area,
        centroid,
    };
    // An open sheet retains its current measurement semantics, without memoizing it.
    if b.native_is_closed() {
        b.remember_native_mass(value);
    }
    Ok(value)
}

pub fn delete_face_healed(b: &BrepValue, face: f64, stop: Stop) -> R<BrepValue> {
    require_solid_edit(b, stop)?;
    let face = edit_index(face, b.face_count(), "面")?;
    let body = kernel("面を削除して修復", stop, || {
        sk::delete_faces(b.body(), &[face])
    })?;
    checked_solid_edit(body, stop)
}

pub fn extend_surface_edit(
    b: &BrepValue,
    edge: f64,
    distance: f64,
    mode: f64,
    stop: Stop,
) -> R<BrepValue> {
    stopped(stop)?;
    if b.is_closed() {
        return Err("境界が開いている曲面を指定してください。".into());
    }
    let distance = positive("延長距離", distance)?;
    let mode = match mode {
        0. => sk::ExtendMode::Natural,
        1. => sk::ExtendMode::Tangent,
        2. => sk::ExtendMode::Curvature,
        _ => return Err("延長方式は 0、1、2 のいずれかにしてください。".into()),
    };
    let edge = edit_index(edge, b.edge_count(), "稜線")?;
    let picks = kb::edge_picks(b, &[edge], stop)?;
    let opts = sk::ExtendOptions {
        mode,
        limit: sk::ExtendLimit::Distance(distance),
        neighbours: true,
    };
    let body = kernel("曲面延長", stop, || {
        sk::extend_surface(b.body(), &picks, &opts)
    })?;
    brep(body, stop)
}

fn edit_tolerance(value: f64, minimum: f64) -> R<f64> {
    if !value.is_finite() || !(minimum..=1.).contains(&value) {
        return Err(format!("許容差は {minimum}〜1 mm にしてください。"));
    }
    Ok(value)
}

pub fn stitch_surfaces(a: &BrepValue, b: &BrepValue, tolerance: f64, stop: Stop) -> R<BrepValue> {
    stopped(stop)?;
    if a.is_closed() || b.is_closed() {
        return Err("開いた B-rep 曲面を2個接続してください。".into());
    }
    if a.face_count().saturating_add(b.face_count()) > 512 {
        return Err("縫合する面は合計512面以下にしてください。".into());
    }
    let tolerance = edit_tolerance(tolerance, tol::ABS)?;
    let body = kernel("曲面縫合", stop, || {
        sk::stitch(&[a.body(), b.body()], tolerance)
    })?;
    brep(body, stop)
}

mod heal_workflow;
pub use heal_workflow::{HealReport, HealState, preview_brep_heal};

/// Run the same conservative, non-mutating repair used by the report node.
pub fn heal_brep(b: &BrepValue, tolerance: f64, stop: Stop) -> R<BrepValue> {
    preview_brep_heal(b, tolerance, stop).map(|(candidate, _)| candidate)
}

pub fn offset_selected_surface(
    b: &BrepValue,
    face: f64,
    distance: f64,
    tolerance: f64,
    stop: Stop,
) -> R<BrepValue> {
    stopped(stop)?;
    let face = edit_index(face, b.face_count(), "面")?;
    let distance = edit_distance(distance)?;
    let tolerance = edit_tolerance(tolerance, 1e-5)?;
    let body = kernel("選択面オフセット", stop, || {
        sk::offset_surface(b.body(), &[face], distance, tolerance)
    })?;
    brep(body, stop)
}

// ---------------------------------------------------------------------------------------------
// Blend / match surfaces, trimming by any plane, seam analysis, curvature map
// ---------------------------------------------------------------------------------------------

/// A whole-number input (an edge or face number) as an index.
fn whole(name: &str, v: f64) -> R<usize> {
    if v.is_finite() && (0. ..1e9).contains(&v) {
        Ok(v as usize)
    } else {
        Err(format!("{name}は 0 以上の整数にしてください。"))
    }
}

/// 0 → G0 (position), 1 → G1 (tangent plane), 2 or more → G2 (curvature).
fn grade(v: f64) -> sk::Continuity {
    if v < 0.5 {
        sk::Continuity::G0
    } else if v < 1.5 {
        sk::Continuity::G1
    } else {
        sk::Continuity::G2
    }
}

/// A point on edge number `edge` (its middle), the way the kernel picks an edge again.
fn edge_point(b: &BrepValue, edge: f64, stop: Stop) -> R<Vec3> {
    let index = whole("稜線番号", edge)?;
    let edges = kernel("稜線の取得", stop, || {
        b.body().edges(tol::body_chord(b.body()))
    })?;
    edges.get(index).map(|e| e.mid).ok_or_else(|| {
        format!(
            "稜線番号 {index} はありません（0〜{}）。",
            edges.len().saturating_sub(1)
        )
    })
}

/// A blend surface between edge `edge_a` of `a` and edge `edge_b` of `b`. `grades` are 0 (G0),
/// 1 (G1) or 2 (G2) for each side; `crown` is how full the middle is.
pub fn blend_surface(
    a: &BrepValue,
    edge_a: f64,
    b: &BrepValue,
    edge_b: f64,
    grades: (f64, f64),
    crown: f64,
    stop: Stop,
) -> R<BrepValue> {
    if !crown.is_finite() || crown.abs() > 10. {
        return Err("ふくらみは -10〜10 の範囲にしてください。".into());
    }
    let pa = edge_point(a, edge_a, stop)?;
    let pb = edge_point(b, edge_b, stop)?;
    let (body, _gap) = kernel("ブレンド曲面", stop, || {
        sk::blend_between(
            a.body(),
            &[pa],
            b.body(),
            &[pb],
            [grade(grades.0), grade(grades.1)],
            [crown, crown],
            None,
            None,
            33,
            false,
        )
    })?;
    brep(body, stop)
}

/// Rebuild face `face` of the sheet so that its edge nearest `edge` of `target` takes that edge's
/// place and continues the target's surface up to `order` (0 = G0, 1 = G1, 2 = G2).
pub fn match_sheet(
    sheet: &BrepValue,
    face: f64,
    target: &BrepValue,
    edge: f64,
    order: f64,
    stop: Stop,
) -> R<BrepValue> {
    if sheet.is_closed() {
        return Err(
            "曲面のマッチは開いた面（シート）に使います。閉じた立体では「面を外す」などで開いてください。"
                .into(),
        );
    }
    let index = whole("面番号", face)?;
    let faces = kernel("面の取得", stop, || {
        sheet.body().faces(tol::body_chord(sheet.body()))
    })?;
    let at = faces.get(index).map(|f| f.centroid).ok_or_else(|| {
        format!(
            "面番号 {index} はありません（0〜{}）。",
            faces.len().saturating_sub(1)
        )
    })?;
    let on_target = edge_point(target, edge, stop)?;
    let body = kernel("曲面のマッチ", stop, || {
        sk::match_surface(
            sheet.body(),
            &[at],
            target.body(),
            &[on_target],
            grade(order),
        )
    })?;
    brep(body, stop)
}

/// Cut by the plane through `origin` with normal `normal`; keep the normal's side (`keep_normal`)
/// or the other side. The cut face is the exact plane.
pub fn trim_by_any_plane(
    b: &BrepValue,
    origin: P3,
    normal: P3,
    keep_normal: bool,
    stop: Stop,
) -> R<BrepValue> {
    if origin
        .iter()
        .any(|v| !v.is_finite() || v.abs() > kb::limits::MAX_COORDINATE)
    {
        return Err("平面の点が無効です。".into());
    }
    let n = unit(normal).ok_or("平面の法線が 0 です。X・Y・Z のどれかを 0 以外にしてください。")?;
    let plane = Plane::from_normal(v3(origin), v3(n)).ok_or("平面を作れません。")?;
    let (part, _tool) = kernel("平面で切る", stop, || {
        sk::half_space(b.body(), &plane, keep_normal)
    })?;
    match part {
        Some(body) => brep(body, stop),
        None => Err(format!(
            "平面の{}に残る部分がありません。平面の位置か向きを変えてください。",
            if keep_normal {
                "法線側"
            } else {
                "反対側"
            }
        )),
    }
}

/// Cut `b` by the extended surface of face `face` of `tool`, keeping the side that `keep` is on.
/// The result may be an open trimmed sheet; it is returned as it is (not refused for being open).
pub fn trim_by_face(
    b: &BrepValue,
    tool: &BrepValue,
    face: usize,
    keep: P3,
    stop: Stop,
) -> R<BrepValue> {
    if keep
        .iter()
        .any(|v| !v.is_finite() || v.abs() > kb::limits::MAX_COORDINATE)
    {
        return Err(
            "残す点が無効です。X・Y・Z を有限の範囲（±1000000 mm）で指定してください。".into(),
        );
    }
    let faces = tool.face_count();
    if face >= faces {
        return Err(format!(
            "ツールの面番号 {face} はありません（0〜{}）。",
            faces.saturating_sub(1)
        ));
    }
    let body = kernel("面でトリム", stop, || {
        sk::trim(
            b.body(),
            &sk::SplitTool::Face {
                body: tool.body(),
                face,
            },
            v3(keep),
        )
    })
    .map_err(trim_face_refusal)?;
    brep(body, stop)
}

/// Cut `b` by the extended surface of face `face` of `tool`, keeping every region the points in
/// `keep` pick (each point keeps the piece it lands on). The result may be an open trimmed sheet;
/// it is returned as it is (not refused for being open).
pub fn trim_by_face_regions(
    b: &BrepValue,
    tool: &BrepValue,
    face: usize,
    keep: &[P3],
    stop: Stop,
) -> R<BrepValue> {
    if keep.is_empty() || keep.len() > 64 {
        return Err(format!(
            "残す点は 1〜64 個にしてください（{} 個指定されました）。",
            keep.len()
        ));
    }
    if keep.iter().any(|p| {
        p.iter()
            .any(|v| !v.is_finite() || v.abs() > kb::limits::MAX_COORDINATE)
    }) {
        return Err(
            "残す点が無効です。X・Y・Z を有限の範囲（±1000000 mm）で指定してください。".into(),
        );
    }
    let faces = tool.face_count();
    if face >= faces {
        return Err(format!(
            "ツールの面番号 {face} はありません（0〜{}）。",
            faces.saturating_sub(1)
        ));
    }
    let points: Vec<Vec3> = keep.iter().map(|p| v3(*p)).collect();
    let body = kernel("面でトリム（複数領域）", stop, || {
        sk::trim_keep(
            b.body(),
            &sk::SplitTool::Face {
                body: tool.body(),
                face,
            },
            sk::TrimKeep::Regions(&points),
        )
    })
    .map_err(trim_regions_refusal)?;
    brep(body, stop)
}

/// Cut `b` by the surface a planar curve sweeps along `along` (zero: the curve's plane normal),
/// keeping every region a point in `keep` picks. The curve may be open or closed. A straight
/// curve leaves its plane free: with no direction it is swept along the world axis nearest Z,
/// and with a direction its plane is chosen so the direction crosses it. The result may be an
/// open trimmed sheet; it is returned as it is (not refused for being open).
pub fn trim_by_curve(
    b: &BrepValue,
    curve: &Curve,
    along: P3,
    keep: &[P3],
    stop: Stop,
) -> R<BrepValue> {
    if keep.is_empty() || keep.len() > 64 {
        return Err(format!(
            "残す点は 1〜64 個にしてください（{} 個指定されました）。",
            keep.len()
        ));
    }
    if keep.iter().any(|p| {
        p.iter()
            .any(|v| !v.is_finite() || v.abs() > kb::limits::MAX_COORDINATE)
    }) {
        return Err(
            "残す点が無効です。X・Y・Z を有限の範囲（±1000000 mm）で指定してください。".into(),
        );
    }
    if along.iter().any(|v| !v.is_finite()) {
        return Err(
            "掃引方向が無効です。X・Y・Z を有限の数値にしてください（0,0,0 で曲線の平面の法線）。"
                .into(),
        );
    }
    if !keep.iter().all(|p| within_extent(b, *p)) {
        return Err(
            "残す点が対象の範囲外です。対象の B-rep の上、または残したい領域の内側に点を置いてください。"
                .into(),
        );
    }
    let points = kb::sample_curve(curve, 8, stop)?;
    let (pieces, closed) = kb::curve_pieces(curve, stop)?;
    let (plane, sweep) = curve_plane(&points, along)?;
    let segs = kb::pieces_to_segs(&plane, &pieces, closed)?;
    let at: Vec<Vec3> = keep.iter().map(|p| v3(*p)).collect();
    // One point is a side of the curve, which stays exact for a closed loop; several points need
    // the kernel's region grouping.
    let wanted = match keep {
        [p] => sk::TrimKeep::Side(v3(*p)),
        _ => sk::TrimKeep::Regions(&at),
    };
    let body = kernel("曲線でトリム", stop, || {
        sk::trim_keep(
            b.body(),
            &sk::SplitTool::Curves {
                plane,
                curves: vec![segs],
                along: Some(sweep),
            },
            wanted,
        )
    })
    .map_err(trim_curve_refusal)?;
    brep(body, stop)
}

/// Whether `p` is within the body's display-mesh bounds, so it can pick a region there.
fn within_extent(b: &BrepValue, p: P3) -> bool {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for q in &b.preview().vertices {
        for (k, value) in q.iter().enumerate() {
            lo[k] = lo[k].min(*value);
            hi[k] = hi[k].max(*value);
        }
    }
    if !lo.iter().chain(hi.iter()).all(|v| v.is_finite()) {
        return true;
    }
    let size = (0..3).fold(0f64, |m, k| m.max(hi[k] - lo[k]));
    let margin = tol::ABS.max(size * 1e-9);
    (0..3).all(|k| p[k] >= lo[k] - margin && p[k] <= hi[k] + margin)
}

/// The sketch plane of `points` and the direction to sweep it. A straight curve has no single
/// plane; one containing it is chosen through the world axis nearest Z when `along` is zero.
fn curve_plane(points: &[P3], along: P3) -> R<(Plane, Vec3)> {
    if points.len() < 2 {
        return Err("曲線に長さがありません。点が重なっていないか確認してください。".into());
    }
    if points.iter().any(|p| {
        p.iter()
            .any(|v| !v.is_finite() || v.abs() > kb::limits::MAX_COORDINATE)
    }) {
        return Err(
            "曲線に無効な座標があります。X・Y・Z を有限の範囲（±1000000 mm）で指定してください。"
                .into(),
        );
    }
    let p0 = points[0];
    let far = points.iter().copied().fold(p0, |best, p| {
        if norm(sub(p0, p)) > norm(sub(p0, best)) {
            p
        } else {
            best
        }
    });
    let Some(line) = unit(sub(far, p0)) else {
        return Err("曲線の点が重なっていて、平面を決められません。".into());
    };
    let size = points.iter().fold(0f64, |m, p| m.max(norm(sub(*p, p0))));
    let allowed = tol::PLANAR.max(size * 1e-7);
    let straight = points
        .iter()
        .all(|p| norm(cross(sub(*p, p0), line)) <= allowed);
    let hint = if norm(along) > 0. {
        Some(unit(along).ok_or("掃引方向が無効です。0 以外の長さにしてください。")?)
    } else {
        None
    };
    if straight {
        let base = match hint {
            Some(d) => d,
            None if line[2].abs() < 0.9 => [0., 0., 1.],
            None => [0., 1., 0.],
        };
        let n = unit(sub(base, scale(line, dot(line, base)))).ok_or_else(|| {
            "曲線でトリム: 掃引方向が直線と平行です。直線を横切る向きを指定してください。"
                .to_string()
        })?;
        let plane = Plane::from_normal(v3(p0), v3(n))
            .ok_or_else(|| "曲線でトリム: 曲線の平面を作れません。".to_string())?;
        return Ok((plane, v3(hint.unwrap_or(n))));
    }
    let plane = kb::fit_plane(points, hint).map_err(|e| format!("曲線でトリム: {e}"))?;
    let n = p3(plane.normal());
    let sweep = hint.unwrap_or(n);
    if dot(sweep, n).abs() < 1e-6 {
        return Err(
            "曲線でトリム: 掃引方向が曲線の平面と平行です。平面を横切る向き（例: 平面の法線方向）にしてください。"
                .into(),
        );
    }
    Ok((plane, v3(sweep)))
}

/// Japanese advice for a trim-by-curve refusal. The kernel's own message stays appended so a
/// developer can see exactly why it stopped.
fn trim_curve_refusal(e: String) -> String {
    if e == kb::STOPPED {
        return e;
    }
    let advice = if e.contains("nothing is left on that side of the tool")
        || e.contains("no face there")
    {
        "曲線でトリム: 指定した点のある領域を残せませんでした。残したい側の内側へ点を置いてください。"
    } else if e.contains("does not cross") || e.contains("does not meet") {
        "曲線でトリム: 曲線を掃引した面が対象と交差していません。曲線の位置と掃引方向を確認してください。"
    } else if e.contains("runs along the sketch plane")
        || e.contains("projection direction")
        || e.contains("zero-length split line")
    {
        "曲線でトリム: 掃引方向が曲線の平面または曲線と平行で、切る面ができません。平面を横切る向きにしてください。"
    } else if e.contains("needs a solid body")
        || e.contains("requires a B-rep")
        || e.contains("not a B-rep")
    {
        "曲線でトリム: メッシュではなく B-rep が必要です。B-rep の面か立体を接続してください。"
    } else if e.contains("finite") {
        "曲線でトリム: 曲線または掃引方向に無効な座標があります。有限の値にしてください。"
    } else {
        "曲線でトリム: 計算できませんでした。曲線の平面・掃引方向・残す点を確認してください。"
    };
    format!("{advice}（詳細: {e}）")
}

/// Cut two one-face sheets by each other, keeping the sides that `keep_a` and `keep_b` are on.
/// A sheet that stops short of the other is extended to meet it when `extend` is set. Both
/// results are open trimmed sheets.
pub fn mutual_trim_sheets(
    a: &BrepValue,
    b: &BrepValue,
    keep_a: P3,
    keep_b: P3,
    extend: bool,
    stop: Stop,
) -> R<(BrepValue, BrepValue)> {
    for keep in [keep_a, keep_b] {
        if keep
            .iter()
            .any(|v| !v.is_finite() || v.abs() > kb::limits::MAX_COORDINATE)
        {
            return Err(
                "残す点が無効です。X・Y・Z を有限の範囲（±1000000 mm）で指定してください。".into(),
            );
        }
    }
    let (ta, tb) = kernel("相互トリム", stop, || {
        sk::mutual_trim(
            a.body(),
            b.body(),
            sk::TrimKeep::Side(v3(keep_a)),
            sk::TrimKeep::Side(v3(keep_b)),
            extend,
        )
    })
    .map_err(mutual_trim_refusal)?;
    Ok((brep(ta, stop)?, brep(tb, stop)?))
}

/// Japanese advice for a mutual-trim refusal. The kernel's own message stays appended so a
/// developer can see exactly why it stopped.
fn mutual_trim_refusal(e: String) -> String {
    if e == kb::STOPPED {
        return e;
    }
    let advice = if e.contains("is a solid") {
        "相互トリムは2つの開いた1面シートに使います。閉じた立体には「面でトリム」か「平面でトリム」を使ってください。"
    } else if e.contains("not supported yet") {
        "複数面のシートは未対応です。1面のシート同士で使ってください。"
    } else if e.contains("does not reach") || e.contains("extend it to meet") {
        "2つの面が交差していません。「足りない面を延長」を1にするか、面を近づけてください。"
    } else if e.contains("the crossing is too shallow to resolve") {
        "相互トリム: 交差が浅すぎて、どこで切るかを確定できません。面の角度や位置を変えてください。"
    } else if e.contains("the point to keep must be off the tool surface") {
        "相互トリム: 残す点が切る面の上にあります。残したい側に点をずらしてください。"
    } else if e.contains("nothing is left on that side of the tool") {
        "指定した点の側に残る面がありません。"
    } else {
        "相互トリム: 計算できませんでした。2つの面が交差しているか、残す点の側を確認してください。"
    };
    format!("{advice}（詳細: {e}）")
}

/// Japanese advice for a trim-by-face refusal. The kernel's own message stays appended so a
/// developer can see exactly why it stopped.
fn trim_face_refusal(e: String) -> String {
    if e == kb::STOPPED {
        return e;
    }
    let advice = if e.contains("nothing is left on that side of the tool") {
        "面でトリム: ツールの面で分けたときに、指定した点のある側へ残る部分がありません。残す点を反対側へ動かすか、ツールの面を変えてください。"
    } else if e.contains("does not cross") || e.contains("does not meet") {
        "面でトリム: ツールの面が対象と交差していません。ツールの位置か面番号を変えてください。"
    } else if e.contains("needs a solid body")
        || e.contains("requires a B-rep")
        || e.contains("not a B-rep")
    {
        "面でトリム: メッシュではなく B-rep が必要です。ツールには B-rep の面を使ってください。"
    } else {
        "面でトリム: 計算できませんでした。ツールの面番号と残す点を確認してください。"
    };
    format!("{advice}（詳細: {e}）")
}

/// Japanese advice for a multi-region trim-by-face refusal. The kernel's own message stays
/// appended so a developer can see exactly why it stopped.
fn trim_regions_refusal(e: String) -> String {
    if e == kb::STOPPED {
        return e;
    }
    let advice = if e.contains("nothing is left on that side of the tool")
        || e.contains("no face there")
    {
        "面でトリム（複数領域）: 指定した点のどれも残る領域に当たりませんでした。ツールで分けた各領域の内側へ、残す点を1つ以上置いてください。"
    } else if e.contains("does not cross") || e.contains("does not meet") {
        "面でトリム（複数領域）: ツールの面が対象と交差していません。ツールの位置か面番号を変えてください。"
    } else if e.contains("needs a solid body")
        || e.contains("requires a B-rep")
        || e.contains("not a B-rep")
    {
        "面でトリム（複数領域）: メッシュではなく B-rep が必要です。ツールには B-rep の面を使ってください。"
    } else {
        "面でトリム（複数領域）: 計算できませんでした。ツールの面番号と残す点を確認してください。"
    };
    format!("{advice}（詳細: {e}）")
}

/// A failed tolerance test. Keep metric maxima separate: they may occur at
/// different points on the same edge. The marker is the worst observation
/// of the lowest-order test that failed, never a comparison of unlike units.
#[derive(Clone, Copy, Debug)]
pub struct SeamFailure {
    pub edge: usize,
    pub order: u8,
    pub maxima: [f64; 3],
    pub at: P3,
    pub fraction: f64,
}

/// Require every condition from G0 up to the requested order, inclusive.
/// Negative one selects all two-sided edges. Single-edge selection avoids
/// remeasuring an entire model when tuning a local join.
pub fn seam_failures(
    b: &BrepValue,
    edge: f64,
    order: f64,
    samples: f64,
    tolerances: [f64; 3],
    stop: Stop,
) -> R<Vec<SeamFailure>> {
    stopped(stop)?;
    if !(-1.0..=100_000.).contains(&edge) || edge.fract() != 0. {
        return Err("稜線番号は -1 または 0 以上の整数を指定してください。".into());
    }
    if !(0.0..=2.).contains(&order) || order.fract() != 0. {
        return Err("連続性は 0、1、2 のいずれかを指定してください。".into());
    }
    if !(3.0..=257.).contains(&samples) || samples.fract() != 0. {
        return Err("測定点は 3〜257 の整数を指定してください。".into());
    }
    if !tolerances.iter().all(|x| (0.0..1e9).contains(x)) || tolerances[1] > 180. {
        return Err("許容値は非負の有限値、角度は 180 度以下にしてください。".into());
    }
    let selected = [edge as usize];
    let edges = if edge < 0. { &[][..] } else { &selected[..] };
    let limits = sk::ContinuityTolerances {
        gap_mm: tolerances[0],
        angle_deg: tolerances[1],
        curvature_per_mm: tolerances[2],
    };
    let reports = kernel("稜線ごとの連続性", stop, || {
        sk::adaptive_seams(b.body(), edges, samples as usize, limits, stop)
    })?;
    let mut failures = Vec::new();
    for s in reports {
        stopped(stop)?;
        let (failed, worst) = match s.verdict {
            sk::SeamVerdict::Gap => (0, s.gap_mm),
            sk::SeamVerdict::Sharp => (1, s.normal_angle_deg),
            sk::SeamVerdict::CurvatureJump => (2, s.curvature_jump_per_mm),
            sk::SeamVerdict::Smooth => continue,
        };
        if failed <= order as u8 {
            failures.push(SeamFailure {
                edge: s.edge,
                order: failed,
                maxima: [
                    s.gap_mm.value,
                    s.normal_angle_deg.value,
                    s.curvature_jump_per_mm.value,
                ],
                at: p3(worst.at),
                fraction: worst.edge_fraction,
            });
        }
    }
    Ok(failures)
}

/// Measure every two-sided seam between faces. Returns `[seams, smooth, curvature jump, sharp,
/// gap, worst gap mm, worst normal angle deg, worst curvature difference 1/mm, skipped,
/// unmeasured]`; `tolerances` is `[gap mm, angle deg, curvature 1/mm]`.
pub fn seam_report(b: &BrepValue, samples: f64, tolerances: [f64; 3], stop: Stop) -> R<Vec<f64>> {
    if !samples.is_finite() || !(3. ..=257.).contains(&samples) {
        return Err("測定点は 3〜257 にしてください。".into());
    }
    let report = kernel("連続性の解析", stop, || {
        sk::seam_diagnostics(
            b.body(),
            &[],
            samples as usize,
            sk::ContinuityTolerances {
                gap_mm: tolerances[0],
                angle_deg: tolerances[1],
                curvature_per_mm: tolerances[2],
            },
        )
    })?;
    let count = |v: sk::SeamVerdict| report.seams.iter().filter(|s| s.verdict == v).count() as f64;
    Ok(vec![
        report.seams.len() as f64,
        count(sk::SeamVerdict::Smooth),
        count(sk::SeamVerdict::CurvatureJump),
        count(sk::SeamVerdict::Sharp),
        count(sk::SeamVerdict::Gap),
        report
            .seams
            .iter()
            .map(|s| s.gap_mm.value)
            .fold(0., f64::max),
        report
            .seams
            .iter()
            .map(|s| s.normal_angle_deg.value)
            .fold(0., f64::max),
        report
            .seams
            .iter()
            .map(|s| s.curvature_jump_per_mm.value)
            .fold(0., f64::max),
        report.skipped as f64,
        report.unmeasured as f64,
    ])
}

/// Per-vertex Gaussian curvature of the display mesh (angle defect over a third of the
/// surrounding triangle area; open boundary vertices are 0).
fn gaussian_curvature(m: &crate::model::Mesh) -> Vec<f64> {
    let n = m.vertices.len();
    let mut angles = vec![0.; n];
    let mut area = vec![0.; n];
    let mut boundary = vec![false; n];
    let mut edge_use: std::collections::HashMap<(u32, u32), u32> = Default::default();
    for t in &m.triangles {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            *edge_use.entry((a.min(b), a.max(b))).or_insert(0) += 1;
        }
    }
    for (&(a, b), &c) in &edge_use {
        if c == 1 {
            for v in [a, b] {
                if let Some(f) = boundary.get_mut(v as usize) {
                    *f = true;
                }
            }
        }
    }
    let pt = |i: u32| m.vertices.get(i as usize).copied().unwrap_or([0.; 3]);
    for t in &m.triangles {
        let tri_area = 0.5 * norm(cross(sub(pt(t[1]), pt(t[0])), sub(pt(t[2]), pt(t[0]))));
        for k in 0..3 {
            let (i, j, l) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
            let (u, w) = (sub(pt(j), pt(i)), sub(pt(l), pt(i)));
            let denom = norm(u) * norm(w);
            if let (true, Some(a)) = (denom > 1e-300, angles.get_mut(i as usize)) {
                *a += (dot(u, w) / denom).clamp(-1., 1.).acos();
            }
            if let Some(a) = area.get_mut(i as usize) {
                *a += tri_area / 3.;
            }
        }
    }
    (0..n)
        .map(|i| {
            let (a, s, edge) = (
                angles.get(i).copied().unwrap_or(0.),
                area.get(i).copied().unwrap_or(0.),
                boundary.get(i).copied().unwrap_or(true),
            );
            if edge || s <= 1e-300 {
                0.
            } else {
                (2. * std::f64::consts::PI - a) / s
            }
        })
        .collect()
}

/// Bands of equal Gaussian curvature (`K · size² · gain`) over the display mesh.
pub fn curvature_map(b: &BrepValue, gain: f64, stop: Stop) -> R<crate::model::Mesh> {
    if !gain.is_finite() || gain <= 0. || gain > 1e3 {
        return Err("感度は 0 より大きく 1000 以下にしてください。".into());
    }
    let m = b.preview();
    let size = b.body().size();
    let k = gaussian_curvature(m);
    let f: Vec<f64> = k
        .iter()
        .map(|v| (v * size * size * gain).clamp(-50., 50.))
        .collect();
    bands(m, &f, stop)
}

#[cfg(test)]
mod match_endpoint_tests {
    use super::*;

    fn quadratic(knots: Vec<f64>) -> Curve {
        let n = NurbsCurve::new(
            2,
            vec![[0., 0., 0.], [1., 0., 0.], [2., 0., 0.], [3., 0., 0.]],
            vec![1.; 4],
            knots,
        )
        .unwrap();
        kb::curve_value(CurveGeometry::nurbs(n), &|| false).unwrap()
    }

    #[test]
    fn match_cannot_return_unclamped_a_as_a_successful_g0() {
        let src = quadratic(vec![-2., -1., 0., 0.5, 1., 2., 3.]);
        let target = Curve {
            points: vec![[20., 5., 0.], [30., 5., 0.]],
            closed: false,
            geometry: None,
        };
        for level in 0..=2 {
            let err = match_curve(&src, &target, level, &|| false).unwrap_err();
            assert!(err.contains("クランプ"), "{err}");
        }

        // Only the edited end needs to be clamped; the other end is retained.
        let valid = quadratic(vec![-2., -1., 0., 0.5, 1., 1., 1.]);
        let matched = match_curve(&valid, &target, 0, &|| false).unwrap();
        assert_eq!(
            geometry(&matched).unwrap().point(1.).unwrap(),
            target.points[0]
        );
        assert_eq!(
            geometry(&matched).unwrap().point(0.).unwrap(),
            geometry(&valid).unwrap().point(0.).unwrap()
        );
    }

    #[test]
    fn g0_matches_the_position_even_when_the_target_has_no_start_tangent() {
        let source = quadratic(vec![0., 0., 0., 0.5, 1., 1., 1.]);
        let p = [20., 5., 0.];
        let target = kb::curve_value(
            CurveGeometry::nurbs(NurbsCurve::bezier(vec![p, p, [22., 5., 0.]]).unwrap()),
            &|| false,
        )
        .unwrap();
        let matched = match_curve(&source, &target, 0, &|| false).unwrap();
        assert_eq!(geometry(&matched).unwrap().point(1.).unwrap(), p);
        assert!(match_curve(&source, &target, 1, &|| false).is_err());
        assert!(match_curve(&source, &target, 2, &|| false).is_err());
    }
}

#[cfg(test)]
mod trim_by_face_tests {
    use super::*;
    use solidcraft_geom::{Loop2, Region2, Vec2};

    fn sheet_xy(x0: f64, y0: f64, x1: f64, y1: f64) -> BrepValue {
        let region = Region2 {
            outer: Loop2::polygon(&[
                Vec2::new(x0, y0),
                Vec2::new(x1, y0),
                Vec2::new(x1, y1),
                Vec2::new(x0, y1),
            ]),
            holes: Vec::new(),
        };
        let body = sk::patch_region(&Plane::XY, &region).unwrap();
        kb::brep(body, &|| false).unwrap()
    }

    fn box_between(lo: Vec3, hi: Vec3) -> BrepValue {
        let body = sk::box_solid(lo, hi).unwrap();
        kb::brep(body, &|| false).unwrap()
    }

    fn face_at_x(b: &BrepValue, x: f64) -> usize {
        let faces = b.body().faces(1e-3).unwrap();
        faces
            .iter()
            .find(|f| (f.centroid.x - x).abs() < 1e-6)
            .unwrap()
            .index
    }

    fn area(b: &BrepValue) -> f64 {
        b.body().faces(1e-3).unwrap().iter().map(|f| f.area).sum()
    }

    #[test]
    fn sheet_is_cut_by_a_tool_face_keeping_the_chosen_side() {
        let sheet = sheet_xy(0., 0., 100., 100.);
        let tool = box_between(Vec3::new(-30., -30., -30.), Vec3::new(30., 30., 30.));
        let face = face_at_x(&tool, 30.);
        let out = trim_by_face(&sheet, &tool, face, [50., 50., 0.], &|| false).unwrap();
        assert!(!out.is_closed());
        assert!(!out.native_is_closed());
        assert_eq!(out.face_count(), 1);
        assert!((area(&out) - 7000.).abs() < 1e-6, "area {}", area(&out));
        assert!(out.volume().is_none());
        // The inputs are untouched by the operation.
        assert_eq!(sheet.face_count(), 1);
        assert!((area(&sheet) - 10000.).abs() < 1e-6);
        assert_eq!(tool.face_count(), 6);
    }

    #[test]
    fn solid_trimmed_by_a_vertical_face_is_an_open_sheet_with_exact_area() {
        let solid = box_between(Vec3::new(-10., -10., -10.), Vec3::new(10., 10., 10.));
        let tool = box_between(Vec3::new(0., -50., -50.), Vec3::new(50., 50., 50.));
        let face = face_at_x(&tool, 0.);
        let out = trim_by_face(&solid, &tool, face, [-5., 0., 0.], &|| false).unwrap();
        assert!(!out.is_closed());
        assert_eq!(out.face_count(), 5);
        // Half of the 20 mm cube: 20x20 end + four 10x20 sides.
        assert!((area(&out) - 1200.).abs() < 1e-6, "area {}", area(&out));
        assert!(out.volume().is_none());
    }

    #[test]
    fn trim_by_face_refuses_bad_inputs_without_changing_them() {
        let sheet = sheet_xy(0., 0., 100., 100.);
        let tool = box_between(Vec3::new(-30., -30., -30.), Vec3::new(30., 30., 30.));
        let before_area = area(&sheet);
        let before_faces = sheet.face_count();

        let err =
            trim_by_face(&sheet, &tool, tool.face_count(), [50., 50., 0.], &|| false).unwrap_err();
        assert!(err.contains("面番号"), "{err}");
        assert!(err.contains("0〜5"), "{err}");

        let err = trim_by_face(&sheet, &tool, 0, [f64::NAN, 50., 0.], &|| false).unwrap_err();
        assert!(err.contains("残す点"), "{err}");

        let err = trim_by_face(&sheet, &tool, 0, [1e7, 50., 0.], &|| false).unwrap_err();
        assert!(err.contains("残す点"), "{err}");

        assert_eq!(
            trim_by_face(&sheet, &tool, 0, [50., 50., 0.], &|| true).unwrap_err(),
            kb::STOPPED
        );
        assert_eq!(sheet.face_count(), before_faces);
        assert!((area(&sheet) - before_area).abs() < 1e-12);
    }

    #[test]
    fn trim_by_face_explains_when_the_tool_misses() {
        let sheet = sheet_xy(0., 0., 100., 100.);
        let tool = box_between(Vec3::new(140., -30., -30.), Vec3::new(200., 30., 30.));
        let face = face_at_x(&tool, 140.);
        let err = trim_by_face(&sheet, &tool, face, [50., 50., 0.], &|| false).unwrap_err();
        assert!(err.contains("交差"), "{err}");
        assert!(err.contains("詳細"), "{err}");
    }

    #[test]
    fn trim_by_face_regions_keeps_both_sides_as_two_faces() {
        let sheet = sheet_xy(0., 0., 100., 100.);
        let tool = box_between(Vec3::new(-30., -30., -30.), Vec3::new(30., 30., 30.));
        let face = face_at_x(&tool, 30.);
        let out = trim_by_face_regions(
            &sheet,
            &tool,
            face,
            &[[10., 50., 0.], [50., 50., 0.]],
            &|| false,
        )
        .unwrap();
        assert!(!out.is_closed());
        assert!(!out.native_is_closed());
        assert_eq!(out.face_count(), 2);
        assert!((area(&out) - 10000.).abs() < 1e-6, "area {}", area(&out));
        assert!(out.volume().is_none());
        // The inputs are untouched by the operation.
        assert_eq!(sheet.face_count(), 1);
        assert!((area(&sheet) - 10000.).abs() < 1e-6);
        assert_eq!(tool.face_count(), 6);
    }

    #[test]
    fn trim_by_face_regions_with_one_point_keeps_only_that_side() {
        let sheet = sheet_xy(0., 0., 100., 100.);
        let tool = box_between(Vec3::new(-30., -30., -30.), Vec3::new(30., 30., 30.));
        let face = face_at_x(&tool, 30.);
        let low = trim_by_face_regions(&sheet, &tool, face, &[[10., 50., 0.]], &|| false).unwrap();
        assert_eq!(low.face_count(), 1);
        assert!((area(&low) - 3000.).abs() < 1e-6, "area {}", area(&low));
        let high = trim_by_face_regions(&sheet, &tool, face, &[[50., 50., 0.]], &|| false).unwrap();
        assert_eq!(high.face_count(), 1);
        assert!((area(&high) - 7000.).abs() < 1e-6, "area {}", area(&high));
    }

    #[test]
    fn trim_by_face_regions_refuses_bad_inputs_without_changing_them() {
        let sheet = sheet_xy(0., 0., 100., 100.);
        let tool = box_between(Vec3::new(-30., -30., -30.), Vec3::new(30., 30., 30.));
        let before_area = area(&sheet);
        let before_faces = sheet.face_count();

        let err =
            trim_by_face_regions(&sheet, &tool, tool.face_count(), &[[50., 50., 0.]], &|| {
                false
            })
            .unwrap_err();
        assert!(err.contains("面番号"), "{err}");
        assert!(err.contains("0〜5"), "{err}");

        let err = trim_by_face_regions(&sheet, &tool, 0, &[], &|| false).unwrap_err();
        assert!(err.contains("残す点"), "{err}");

        let err =
            trim_by_face_regions(&sheet, &tool, 0, &[[f64::NAN, 50., 0.]], &|| false).unwrap_err();
        assert!(err.contains("残す点"), "{err}");

        let err = trim_by_face_regions(&sheet, &tool, 0, &[[1e7, 50., 0.]], &|| false).unwrap_err();
        assert!(err.contains("残す点"), "{err}");

        let too_many: Vec<P3> = (0..65).map(|_| [50., 50., 0.]).collect();
        let err = trim_by_face_regions(&sheet, &tool, 0, &too_many, &|| false).unwrap_err();
        assert!(err.contains("64"), "{err}");

        assert_eq!(
            trim_by_face_regions(&sheet, &tool, 0, &[[50., 50., 0.]], &|| true).unwrap_err(),
            kb::STOPPED
        );
        assert_eq!(sheet.face_count(), before_faces);
        assert!((area(&sheet) - before_area).abs() < 1e-12);
    }

    #[test]
    fn trim_by_face_regions_explains_when_the_tool_misses() {
        let sheet = sheet_xy(0., 0., 100., 100.);
        let tool = box_between(Vec3::new(140., -30., -30.), Vec3::new(200., 30., 30.));
        let face = face_at_x(&tool, 140.);
        let err =
            trim_by_face_regions(&sheet, &tool, face, &[[50., 50., 0.]], &|| false).unwrap_err();
        assert!(err.contains("交差"), "{err}");
        assert!(err.contains("詳細"), "{err}");
    }
}

#[cfg(test)]
mod mutual_trim_tests {
    use super::*;
    use solidcraft_geom::{Loop2, Plane, Region2, Seg2, Vec2, Vec3};

    fn sheet(plane: &Plane, u0: f64, v0: f64, u1: f64, v1: f64) -> BrepValue {
        let region = Region2 {
            outer: Loop2::polygon(&[
                Vec2::new(u0, v0),
                Vec2::new(u1, v0),
                Vec2::new(u1, v1),
                Vec2::new(u0, v1),
            ]),
            holes: Vec::new(),
        };
        kb::brep(sk::patch_region(plane, &region).unwrap(), &|| false).unwrap()
    }

    fn area(b: &BrepValue) -> f64 {
        b.body().faces(1e-3).unwrap().iter().map(|f| f.area).sum()
    }

    fn crossing_sheets() -> (BrepValue, BrepValue) {
        let a = sheet(&Plane::XY, -10., 0., 10., 10.);
        let yz = Plane::new(Vec3::ZERO, Vec3::Y, Vec3::Z).unwrap();
        let b = sheet(&yz, 0., -10., 10., 10.);
        (a, b)
    }

    #[test]
    fn two_crossing_sheets_are_each_cut_to_the_chosen_side() {
        let (a, b) = crossing_sheets();
        let (ta, tb) =
            mutual_trim_sheets(&a, &b, [5., 5., 0.], [0., 5., 5.], false, &|| false).unwrap();
        for trimmed in [&ta, &tb] {
            assert!(!trimmed.is_closed());
            assert!(!trimmed.native_is_closed());
            assert_eq!(trimmed.face_count(), 1);
            assert!(
                (area(trimmed) - 100.).abs() < 1e-6,
                "area {}",
                area(trimmed)
            );
            assert!(trimmed.volume().is_none());
        }
        // The inputs are untouched by the operation.
        assert_eq!(a.face_count(), 1);
        assert_eq!(b.face_count(), 1);
        assert!((area(&a) - 200.).abs() < 1e-6);
        assert!((area(&b) - 200.).abs() < 1e-6);
    }

    #[test]
    fn a_short_sheet_is_refused_until_extended_to_meet() {
        let a = sheet(&Plane::XY, -10., 0., 10., 10.);
        let yz = Plane::new(Vec3::ZERO, Vec3::Y, Vec3::Z).unwrap();
        let b = sheet(&yz, 0., 3., 10., 10.);
        let err =
            mutual_trim_sheets(&a, &b, [5., 5., 0.], [0., 5., 5.], false, &|| false).unwrap_err();
        assert!(err.contains("延長"), "{err}");
        assert!(err.contains("交差"), "{err}");
        assert!(err.contains("詳細"), "{err}");
        let (ta, tb) =
            mutual_trim_sheets(&a, &b, [5., 5., 0.], [0., 5., 5.], true, &|| false).unwrap();
        assert!((area(&ta) - 100.).abs() < 1e-6, "area {}", area(&ta));
        assert!((area(&tb) - 100.).abs() < 1e-6, "area {}", area(&tb));
    }

    #[test]
    fn mutual_trim_refuses_bad_inputs_without_changing_them() {
        let (a, b) = crossing_sheets();
        let solid = kb::brep(
            sk::box_solid(Vec3::ZERO, Vec3::new(1., 1., 1.)).unwrap(),
            &|| false,
        )
        .unwrap();
        let chain = vec![
            Seg2::Line {
                a: Vec2::new(0., 0.),
                b: Vec2::new(5., 0.),
            },
            Seg2::Line {
                a: Vec2::new(5., 0.),
                b: Vec2::new(5., 5.),
            },
        ];
        let two = kb::brep(
            sk::extrude_sheet(&Plane::XY, &[chain], 0., 5.).unwrap(),
            &|| false,
        )
        .unwrap();
        let before = (a.face_count(), area(&a), b.face_count(), area(&b));

        let err = mutual_trim_sheets(&a, &b, [f64::NAN, 5., 0.], [0., 5., 5.], false, &|| false)
            .unwrap_err();
        assert!(err.contains("残す点"), "{err}");
        let err = mutual_trim_sheets(
            &a,
            &b,
            [5., f64::INFINITY, 0.],
            [0., 5., 5.],
            false,
            &|| false,
        )
        .unwrap_err();
        assert!(err.contains("残す点"), "{err}");
        let err =
            mutual_trim_sheets(&a, &b, [5., 5., 0.], [1e7, 5., 5.], false, &|| false).unwrap_err();
        assert!(err.contains("残す点"), "{err}");

        let err = mutual_trim_sheets(&a, &solid, [5., 5., 0.], [0., 5., 5.], true, &|| false)
            .unwrap_err();
        assert!(err.contains("閉じた立体"), "{err}");
        assert!(err.contains("詳細"), "{err}");

        let err =
            mutual_trim_sheets(&a, &two, [5., 5., 0.], [0., 5., 5.], true, &|| false).unwrap_err();
        assert!(err.contains("複数面"), "{err}");
        assert!(err.contains("1面"), "{err}");

        assert_eq!(
            mutual_trim_sheets(&a, &b, [5., 5., 0.], [0., 5., 5.], false, &|| true).unwrap_err(),
            kb::STOPPED
        );
        assert_eq!(before, (a.face_count(), area(&a), b.face_count(), area(&b)));
    }
}

#[cfg(test)]
mod shell_faces_tests {
    use super::*;

    fn box_value(lo: Vec3, hi: Vec3) -> BrepValue {
        kb::brep(sk::box_solid(lo, hi).unwrap(), &|| false).unwrap()
    }

    fn cap_indices(b: &BrepValue) -> (usize, usize) {
        let faces = b.body().faces(1e-3).unwrap();
        let bottom = faces
            .iter()
            .min_by(|x, y| x.centroid.z.total_cmp(&y.centroid.z))
            .unwrap()
            .index;
        let top = faces
            .iter()
            .max_by(|x, y| x.centroid.z.total_cmp(&y.centroid.z))
            .unwrap()
            .index;
        (bottom, top)
    }

    #[test]
    fn box_with_bottom_and_top_open_is_a_closed_tube() {
        let b = box_value(Vec3::new(-10., -10., 0.), Vec3::new(10., 10., 20.));
        let (bottom, top) = cap_indices(&b);
        let out = shell_faces(&b, 2., &[bottom, top], &|| false).unwrap();
        assert!(out.is_closed());
        assert!(out.native_is_closed());
        // 20 x 20 x 20 outside minus a 16 x 16 x 20 through cavity.
        let volume = out.volume().unwrap();
        assert!((volume - 2880.).abs() < 1e-5, "volume {volume}");
        assert_eq!(b.face_count(), 6);
    }

    #[test]
    fn cylinder_with_both_caps_open_is_a_closed_tube_or_says_why_not() {
        let b = kb::brep(
            sk::cylinder(Vec3::ZERO, Vec3::Z, 20., 40.).unwrap(),
            &|| false,
        )
        .unwrap();
        let faces = b.body().faces(1e-3).unwrap();
        let caps: Vec<usize> = faces
            .iter()
            .filter(|f| f.plane_normal.is_some_and(|n| n.z.abs() > 1.0 - 1e-9))
            .map(|f| f.index)
            .collect();
        match shell_faces(&b, 2., &caps, &|| false) {
            Ok(out) => {
                assert!(out.is_closed());
                let volume = out.volume().unwrap();
                let expected = std::f64::consts::PI * (20. * 20. - 18. * 18.) * 40.;
                // The kernel measures mass from three tessellations; its documented relative
                // error is near 3e-4 of the smallest radius, and this tube shows ~1e-4.
                assert!(
                    (volume - expected).abs() <= expected * 1e-3,
                    "volume {volume}, expected {expected}"
                );
            }
            Err(err) => {
                // A refusal is acceptable only if it says why; a wrong volume is not.
                assert!(!err.trim().is_empty());
                assert!(
                    err.contains("複数面シェル") || err.contains("シェル"),
                    "{err}"
                );
            }
        }
    }

    #[test]
    fn shell_faces_refuses_bad_inputs_without_changing_them() {
        let b = box_value(Vec3::new(-10., -10., 0.), Vec3::new(10., 10., 20.));
        let (bottom, top) = cap_indices(&b);
        let before_faces = b.face_count();
        let before_volume = b.volume().unwrap();

        let err = shell_faces(&b, 2., &[], &|| false).unwrap_err();
        assert!(err.contains("1 つ以上"), "{err}");

        let err = shell_faces(&b, 2., &[bottom, bottom], &|| false).unwrap_err();
        assert!(err.contains("重複"), "{err}");

        let err = shell_faces(&b, 2., &[bottom, 99], &|| false).unwrap_err();
        assert!(err.contains("面番号 99"), "{err}");
        assert!(err.contains("0〜5"), "{err}");

        for thickness in [0., f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let err = shell_faces(&b, thickness, &[bottom, top], &|| false).unwrap_err();
            assert!(err.contains("厚み"), "{err}");
        }

        assert_eq!(
            shell_faces(&b, 2., &[bottom, top], &|| true).unwrap_err(),
            kb::STOPPED
        );
        assert_eq!(b.face_count(), before_faces);
        assert_eq!(b.volume().unwrap(), before_volume);
        let all: Vec<_> = (0..b.face_count()).collect();
        for thickness in [2., -2.] {
            let err = shell_faces(&b, thickness, &all, &|| false).unwrap_err();
            assert!(err.contains("少なくとも1面"), "{err}");
        }
    }

    #[test]
    fn signed_shell_thickness_keeps_the_selected_native_wall() {
        let b = box_value(Vec3::ZERO, Vec3::new(20., 20., 20.));
        let (_, top) = cap_indices(&b);
        let openings: Vec<_> = (0..b.face_count()).filter(|i| *i != top).collect();
        for (thickness, lo, hi) in [(2., 18., 20.), (-2., 20., 22.), (-0.05, 20., 20.05)] {
            let out = shell_faces(&b, thickness, &openings, &|| false).unwrap();
            assert!(out.native_is_closed() && out.is_closed());
            let volume = out.volume().unwrap();
            let expected = 400. * thickness.abs();
            assert!((volume - expected).abs() < 1e-5, "{volume} != {expected}");
            let faces = out.body().faces(1e-3).unwrap();
            let mut levels: Vec<_> = faces
                .iter()
                .filter(|f| f.plane_normal.is_some_and(|n| n.z.abs() > 1. - 1e-9))
                .map(|f| f.centroid.z)
                .collect();
            levels.sort_by(f64::total_cmp);
            assert_eq!(levels.len(), 2);
            assert!((levels[0] - lo).abs() < 1e-6, "{levels:?}");
            assert!((levels[1] - hi).abs() < 1e-6, "{levels:?}");
        }
        assert_eq!(b.face_count(), 6);
        assert!((b.volume().unwrap() - 8000.).abs() < 1e-6);
        assert_eq!(
            shell_faces(&b, -2., &openings, &|| true).unwrap_err(),
            kb::STOPPED
        );
    }

    #[test]
    fn single_open_shell_preserves_the_requested_cap() {
        let b = box_value(Vec3::ZERO, Vec3::new(20., 20., 20.));
        let (bottom, top) = cap_indices(&b);
        for face in [bottom, top, usize::MAX] {
            let out = kb::shell(&b, 2., Some(face), &|| false).unwrap();
            assert!(out.native_is_closed() && out.is_closed());
            assert!((out.volume().unwrap() - 3392.).abs() < 1e-5);
            // Away from the wall and the bottom/top, the cavity is empty.
            assert!(!out.body().contains(Vec3::new(10., 10., 10.)));
            let closed_cap_z = if face == bottom { 19. } else { 1. };
            let open_cap_z = if face == bottom { 1. } else { 19. };
            assert!(out.body().contains(Vec3::new(10., 10., closed_cap_z)));
            assert!(!out.body().contains(Vec3::new(10., 10., open_cap_z)));
        }
    }

    #[test]
    fn shell_curvature_collapse_is_not_a_closed_tube() {
        let b = kb::brep(
            sk::cylinder(Vec3::ZERO, Vec3::Z, 20., 40.).unwrap(),
            &|| false,
        )
        .unwrap();
        let (bottom, top) = cap_indices(&b);
        let err = shell_faces(&b, 21., &[bottom, top], &|| false).unwrap_err();
        assert!(
            err.contains("fold the face over") || err.contains("局所曲率"),
            "{err}"
        );
    }

    #[test]
    fn thicken_planar_sheet_preserves_total_thickness_and_direction() {
        use solidcraft_geom::{Loop2, Region2, Vec2};
        let region = Region2 {
            outer: Loop2::polygon(&[
                Vec2::new(0., 0.),
                Vec2::new(20., 0.),
                Vec2::new(20., 20.),
                Vec2::new(0., 20.),
            ]),
            holes: Vec::new(),
        };
        let sheet = kb::brep(sk::patch_region(&Plane::XY, &region).unwrap(), &|| false).unwrap();
        for (t, both, lo, hi) in [
            (0.05, false, 0., 0.05),
            (-2., false, -2., 0.),
            (2., true, -1., 1.),
        ] {
            let out = thicken(&sheet, t, both, &|| false).unwrap();
            assert!(out.native_is_closed() && out.is_closed());
            let faces = out.body().faces(1e-3).unwrap();
            let mut z: Vec<_> = faces
                .iter()
                .filter(|f| f.plane_normal.is_some_and(|n| n.z.abs() > 1. - 1e-9))
                .map(|f| f.centroid.z)
                .collect();
            z.sort_by(f64::total_cmp);
            assert_eq!(z.len(), 2);
            assert!(
                (z[0] - lo).abs() < 1e-6 && (z[1] - hi).abs() < 1e-6,
                "{z:?}"
            );
            assert!((out.volume().unwrap() - 400. * t.abs()).abs() < 1e-5);
        }
        assert!(!sheet.native_is_closed());
    }
}

#[cfg(test)]
mod trim_by_curve_tests {
    use super::*;
    use solidcraft_geom::{Loop2, Region2, Vec2};

    fn sheet_xy(x0: f64, y0: f64, x1: f64, y1: f64) -> BrepValue {
        let region = Region2 {
            outer: Loop2::polygon(&[
                Vec2::new(x0, y0),
                Vec2::new(x1, y0),
                Vec2::new(x1, y1),
                Vec2::new(x0, y1),
            ]),
            holes: Vec::new(),
        };
        let body = sk::patch_region(&Plane::XY, &region).unwrap();
        kb::brep(body, &|| false).unwrap()
    }

    fn line(a: P3, b: P3) -> Curve {
        Curve {
            points: vec![a, b],
            closed: false,
            geometry: None,
        }
    }

    fn chain(points: Vec<P3>, closed: bool) -> Curve {
        Curve {
            points,
            closed,
            geometry: None,
        }
    }

    fn area(b: &BrepValue) -> f64 {
        b.body().faces(1e-3).unwrap().iter().map(|f| f.area).sum()
    }

    #[test]
    fn a_straight_sketch_line_swept_along_the_normal_keeps_one_side() {
        let sheet = sheet_xy(0., 0., 100., 100.);
        let cut = line([40., -10., 0.], [40., 110., 0.]);
        let out = trim_by_curve(&sheet, &cut, [0., 0., 0.], &[[60., 50., 0.]], &|| false).unwrap();
        assert!(!out.is_closed());
        assert!(!out.native_is_closed());
        assert_eq!(out.face_count(), 1);
        assert!((area(&out) - 6000.).abs() < 1e-6, "area {}", area(&out));
        assert!(out.volume().is_none());
        // The inputs are untouched by the operation.
        assert_eq!(sheet.face_count(), 1);
        assert!((area(&sheet) - 10000.).abs() < 1e-6);

        // Two keep points pick both regions of the same cut.
        let both = trim_by_curve(
            &sheet,
            &cut,
            [0., 0., 0.],
            &[[20., 50., 0.], [80., 50., 0.]],
            &|| false,
        )
        .unwrap();
        assert_eq!(both.face_count(), 2);
        assert!((area(&both) - 10000.).abs() < 1e-6, "area {}", area(&both));
    }

    #[test]
    fn a_closed_rectangular_loop_keeps_the_inner_region() {
        let sheet = sheet_xy(0., 0., 100., 100.);
        let loop_curve = chain(
            vec![
                [30., 30., 10.],
                [70., 30., 10.],
                [70., 70., 10.],
                [30., 70., 10.],
            ],
            true,
        );
        let out = trim_by_curve(
            &sheet,
            &loop_curve,
            [0., 0., 0.],
            &[[50., 50., 0.]],
            &|| false,
        )
        .unwrap();
        assert!(!out.is_closed());
        // The split line is a curve fitted through the kernel's traced loop, so the rectangle's
        // corners are a hair rounded: 1599.25 mm² here, within 1 mm² of the ideal 1600.
        assert!(
            (area(&out) - 1600.).abs() < 1.,
            "faces {} area {}",
            out.face_count(),
            area(&out)
        );
        assert_eq!(
            out.face_count(),
            1,
            "faces {} area {}",
            out.face_count(),
            area(&out)
        );
    }

    #[test]
    fn an_aslant_sweep_moves_where_the_curve_meets_the_sheet() {
        let sheet = sheet_xy(0., 0., 20., 20.);
        let cut = line([5., -5., 10.], [5., 25., 10.]);
        let out = trim_by_curve(&sheet, &cut, [1., 0., -1.], &[[1., 5., 0.]], &|| false).unwrap();
        assert!(!out.is_closed());
        assert_eq!(out.face_count(), 1);
        assert!((area(&out) - 300.).abs() < 1e-6, "area {}", area(&out));
    }

    #[test]
    fn trim_by_curve_refuses_bad_inputs_without_changing_them() {
        let sheet = sheet_xy(0., 0., 100., 100.);
        let before = area(&sheet);
        let faces = sheet.face_count();

        let bent = chain(vec![[0., 0., 0.], [50., 0., 0.], [50., 50., 10.]], false);
        let err = trim_by_curve(&sheet, &bent, [0.; 3], &[[50., 50., 0.]], &|| false).unwrap_err();
        assert!(err.contains("平面"), "{err}");

        let arc = chain(
            vec![
                [20., 10., 0.],
                [30., 40., 0.],
                [50., 50., 0.],
                [70., 40., 0.],
            ],
            false,
        );
        let err =
            trim_by_curve(&sheet, &arc, [1., 0., 0.], &[[50., 50., 0.]], &|| false).unwrap_err();
        assert!(err.contains("平行"), "{err}");

        let straight = line([40., -10., 0.], [40., 110., 0.]);
        let err =
            trim_by_curve(&sheet, &straight, [0.; 3], &[[50., 50., 500.]], &|| false).unwrap_err();
        assert!(err.contains("残す点"), "{err}");

        let err = trim_by_curve(
            &sheet,
            &straight,
            [f64::NAN, 0., 0.],
            &[[60., 50., 0.]],
            &|| false,
        )
        .unwrap_err();
        assert!(err.contains("掃引方向"), "{err}");

        assert_eq!(
            trim_by_curve(&sheet, &straight, [0.; 3], &[[60., 50., 0.]], &|| true).unwrap_err(),
            kb::STOPPED
        );
        assert_eq!(sheet.face_count(), faces);
        assert!((area(&sheet) - before).abs() < 1e-12);
    }
}

#[cfg(test)]
mod intersection_projection_tests {
    use super::*;

    fn plane(normal: Vec3, point: Vec3) -> sk::FaceSurface {
        sk::FaceSurface::Plane {
            normal: normal.unit().unwrap(),
            point,
        }
    }

    #[test]
    fn shallow_crossings_refine_at_both_scales_and_operand_orders() {
        for translation in [0.0, 1e6] {
            let origin = Vec3::new(translation, -translation, translation);
            let a = plane(Vec3::Z, origin);
            for k in 0..128 {
                let slope = 0.001 + f64::from((k * 37) % 128) * 0.0002;
                let y = 0.025 + f64::from((k * 71) % 128) * 0.001;
                let b = plane(Vec3::new(0.0, -slope, 1.0), origin);
                let seed = origin + Vec3::new(f64::from(k) * 0.01, y, slope * y * 0.5);
                let exact = Vec3::new(seed.x, origin.y, origin.z);
                for (first, second) in [(&a, &b), (&b, &a)] {
                    let q = v3(onto_both(first, second, p3(seed)));
                    assert!(q.dist(exact) < 2e-5, "seed {seed:?}, result {q:?}");
                    assert!(intersection_residual(first, second, q).unwrap() <= 1e-7);
                }
            }
        }
    }

    #[test]
    fn tangent_and_disjoint_supports_do_not_invent_a_remote_intersection() {
        let a = plane(Vec3::Z, Vec3::new(0.0, 0.0, 1.0));
        let b = sk::FaceSurface::Sphere {
            center: Vec3::ZERO,
            radius: 1.0,
        };
        let seed = Vec3::new(0.04, 0.0, 1.0);
        let q = v3(onto_both(&a, &b, p3(seed)));
        assert!(intersection_residual(&a, &b, q).unwrap() <= 1e-7);
        assert!(q.dist(seed) <= INTERSECTION_SEED_LIMIT);

        let c = plane(Vec3::Z, Vec3::new(0.0, 0.0, 1.01));
        assert!(refine_intersection_seed(&a, &c, seed).is_none());
        assert_eq!(onto_both(&a, &c, p3(seed)), p3(seed));
        assert_eq!(onto_both(&a, &a, p3(seed)), p3(seed));
    }

    #[test]
    #[ignore = "manual release-mode timing"]
    fn benchmark_shallow_intersection_projection() {
        let a = plane(Vec3::Z, Vec3::ZERO);
        let b = plane(Vec3::new(0.0, -0.001, 1.0), Vec3::ZERO);
        let start = std::time::Instant::now();
        let mut worst = 0.0_f64;
        let mut successful = 0;
        for k in 0..10_000 {
            let p = [f64::from(k) * 0.001, 0.1, 0.00005];
            let q = v3(onto_both(&a, &b, std::hint::black_box(p)));
            let r = intersection_residual(&a, &b, q).unwrap();
            successful += usize::from(r <= INTERSECTION_PROJECTION_TOL);
            worst = worst.max(r);
        }
        eprintln!(
            "10,000 shallow seeds: {successful} successes, max residual {worst:e}, {:?}",
            start.elapsed()
        );
        assert_eq!(successful, 10_000);
    }
}

#[cfg(test)]
mod native_mass_cache_tests {
    use super::*;
    use std::sync::Arc;

    fn bits(value: MassProperties) -> [u64; 5] {
        [
            value.volume.to_bits(),
            value.area.to_bits(),
            value.centroid[0].to_bits(),
            value.centroid[1].to_bits(),
            value.centroid[2].to_bits(),
        ]
    }

    fn uncached(b: &BrepValue) -> MassProperties {
        let raw = sk::measure_mass(b.body()).unwrap();
        MassProperties {
            volume: raw.volume.abs(),
            area: raw.area,
            centroid: p3(raw.centroid),
        }
    }

    #[test]
    fn native_mass_cache_preserves_cancellation_and_transform_boundaries() {
        let go = &|| false;
        let stop = &|| true;
        let b = kb::torus(20., 3., go).unwrap();
        assert!(b.native_is_closed());
        assert!(b.body().certified_area(go).is_none());
        assert!(b.cached_native_mass().is_none());

        assert_eq!(mass_properties(&b, stop).unwrap_err(), kb::STOPPED);
        let cancelled = || sk::watch::cancellable(Arc::new(|| true), || mass_properties(&b, go));
        assert_eq!(cancelled().unwrap_err(), kb::STOPPED);
        assert!(b.cached_native_mass().is_none());
        let area = exact_area(&b, go).unwrap();
        let reference = uncached(&b);
        assert_eq!(area.to_bits(), reference.area.to_bits());
        assert_eq!(bits(b.cached_native_mass().unwrap()), bits(reference));
        assert_eq!(bits(mass_properties(&b, go).unwrap()), bits(reference));
        assert_eq!(mass_properties(&b, stop).unwrap_err(), kb::STOPPED);
        assert_eq!(cancelled().unwrap_err(), kb::STOPPED);
        assert_eq!(bits(b.cached_native_mass().unwrap()), bits(reference));

        let offset = [3., -7., 11.];
        let moved = kb::translate(&b, offset, go).unwrap();
        assert!(moved.cached_native_mass().is_none());
        let moved_reference = uncached(&moved);
        let moved_value = mass_properties(&moved, go).unwrap();
        assert_eq!(bits(moved_value), bits(moved_reference));
        assert_eq!(
            bits(moved.cached_native_mass().unwrap()),
            bits(moved_reference)
        );
        assert!(
            moved_value
                .centroid
                .iter()
                .zip(reference.centroid)
                .zip(offset)
                .all(|((&after, before), d)| (after - before - d).abs() < 0.03)
        );
        assert_eq!(bits(b.cached_native_mass().unwrap()), bits(reference));
    }

    #[test]
    fn certified_area_does_not_warm_native_mass() {
        let go = &|| false;
        let b = kb::cylinder([0.; 3], [0., 0., 1.], 3., 8., go).unwrap();
        let certified = b.body().certified_area(go).unwrap();
        assert_eq!(exact_area(&b, go).unwrap().to_bits(), certified.to_bits());
        assert!(b.cached_native_mass().is_none());
        assert_eq!(bits(mass_properties(&b, go).unwrap()), bits(uncached(&b)));
        assert!(b.cached_native_mass().is_some());
        assert_eq!(exact_area(&b, go).unwrap().to_bits(), certified.to_bits());
    }
}
