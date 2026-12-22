//! Scoped curve/surface adapters. No independent geometry kernel.
use super::*;
use crate::curve_nodes::geometry;
use crate::kernel_bridge as kb;
use solidcraft_geom::{Loop2, Region2, Seg2, Vec2};

const MAX_SECTIONS: usize = 64;
const MAX_PAIRS: usize = 2_000_000;
const PLANAR_TOL: f64 = 1e-6;

fn plane_normal(origin: P, x: P, y: P) -> R<P> {
    if ![origin, x, y].into_iter().all(finite_point) {
        return Err("平面の座標が無効です。".into());
    }
    let u = unit(sub(x, origin)).ok_or("平面の X 方向がゼロです。")?;
    let v = unit(sub(y, origin)).ok_or("平面の Y 方向がゼロです。")?;
    let normal = cross(u, v);
    if length(normal) <= 1e-10 {
        return Err("平面上の3点が一直線上にあります。".into());
    }
    unit(normal).ok_or_else(|| "平面の法線が無効です。".to_string())
}

pub(super) fn project(a: &[&Value], stop: &dyn Fn() -> bool) -> R<Vec<Value>> {
    let source = geometry(curve_at(a, 0)?)?;
    let origin = point_at_arg(a, 1)?;
    let normal = plane_normal(origin, point_at_arg(a, 2)?, point_at_arg(a, 3)?)?;
    cancelled(stop)?;
    let projected = source.affine(|p| sub(p, scale(normal, dot(sub(p, origin), normal))))?;
    projected_curve(projected, stop)
}

pub(super) fn project_along(a: &[&Value], stop: &dyn Fn() -> bool) -> R<Vec<Value>> {
    let source = geometry(curve_at(a, 0)?)?;
    let origin = point_at_arg(a, 1)?;
    let normal = plane_normal(origin, point_at_arg(a, 2)?, point_at_arg(a, 3)?)?;
    let direction = point_at_arg(a, 4)?;
    if !finite_point(direction) {
        return Err("投影方向が無効です。".into());
    }
    let d = unit(direction).ok_or("投影方向がゼロです。")?;
    let slope = dot(d, normal);
    if slope.abs() <= 1e-9 {
        return Err("投影方向が平面と平行です。平面に交わる向きを指定してください。".into());
    }
    cancelled(stop)?;
    // An affine map: moving the control points (weights unchanged) is exact.
    let projected = source.affine(|p| sub(p, scale(d, dot(sub(p, origin), normal) / slope)))?;
    projected_curve(projected, stop)
}

fn projected_curve(projected: CurveGeometry, stop: &dyn Fn() -> bool) -> R<Vec<Value>> {
    let result = geometry_curve(projected, 96, stop)?;
    if let Value::Curve(c) = &result {
        let first = c.points.first().ok_or("投影した曲線に点がありません。")?;
        if c.points.iter().all(|p| dist(*p, *first) <= EPS) {
            return Err("曲線が点に縮退しました。".into());
        }
    }
    Ok(vec![result])
}

#[derive(Clone, Copy)]
struct Span {
    t: [f64; 2],
    p: [P; 2],
}

// Preserve the actual normalized knot intervals and traversal, including rational
// degree-one spans. No preview polyline is substituted for higher-order curves.
fn linear_spans(g: &CurveGeometry, stop: &dyn Fn() -> bool) -> R<Vec<Span>> {
    if !g.as_nurbs().is_some_and(|n| n.degree() == 1) {
        return Err("現在は直線・折れ線のみ対応しています。".into());
    }
    let ts = g.breaks();
    if ts.len() < 2 || ts.len() > MAX_POINTS {
        return Err("曲線の区間数が範囲外です。".into());
    }
    let mut out = Vec::with_capacity(ts.len() - 1);
    for t in ts.windows(2) {
        cancelled(stop)?;
        let p = [g.point(t[0])?, g.point(t[1])?];
        if dist(p[0], p[1]) <= 1e-9 {
            return Err("曲線に退化した区間があります。".into());
        }
        out.push(Span { t: [t[0], t[1]], p });
    }
    Ok(out)
}

fn overlaps(a: [P; 2], b: [P; 2], tol: f64) -> bool {
    let d = sub(a[1], a[0]);
    let len = length(d);
    let axis = scale(d, 1. / len);
    let x = sub(b[0], a[0]);
    let y = sub(b[1], a[0]);
    if length(cross(x, axis)) > tol || length(cross(y, axis)) > tol {
        return false;
    }
    let lo = dot(x, axis).min(dot(y, axis));
    let hi = dot(x, axis).max(dot(y, axis));
    hi.min(len) - lo.max(0.) > tol
}

pub(super) fn split(a: &[&Value], stop: &dyn Fn() -> bool) -> R<Vec<Value>> {
    let g = geometry(curve_at(a, 0)?)?;
    let cutter = geometry(curve_at(a, 1)?)?;
    let tol = num(a, 2)?;
    if !tol.is_finite() || !(1e-9..=1.).contains(&tol) {
        return Err("許容差が範囲外です。".into());
    }
    let linear = |g: &CurveGeometry| g.as_nurbs().is_some_and(|n| n.degree() == 1);
    // Open lines and polylines keep the near-miss tolerance; everything else
    // is cut at true intersections of the exact curves.
    if g.closed()? || !linear(&g) || !linear(&cutter) {
        return super::split::by_curve(a[0], a[1], stop);
    }
    let aa = linear_spans(&g, stop)?;
    let bb = linear_spans(&cutter, stop)?;
    if aa.len().saturating_mul(bb.len()) > MAX_PAIRS {
        return Err("交差候補が多すぎます。".into());
    }
    let mut cuts = vec![0., 1.];
    for sa in aa {
        cancelled(stop)?;
        let local = g.subcurve(sa.t[0], sa.t[1])?;
        for (index, sb) in bb.iter().enumerate() {
            if index % 256 == 0 {
                cancelled(stop)?;
            }
            if overlaps(sa.p, sb.p, tol) {
                return Err("曲線の重複区間は分割位置が一意ではありません。".into());
            }
            let (p, q) = closest_segments(sa.p[0], sa.p[1], sb.p[0], sb.p[1]);
            if dist(p, q) > tol {
                continue;
            }
            let u = local.closest_parameter(p, stop)?;
            let t = sa.t[0] + (sa.t[1] - sa.t[0]) * u;
            if dist(g.point(t)?, p) > tol {
                return Err("交点のパラメータを精度内で復元できません。".into());
            }
            // Deduplicate before counting pieces. A repeated visit of the
            // cutter to the same parameter must not exhaust the output budget.
            // The original endpoints remain exact and are never overwritten.
            let index = cuts.partition_point(|v| *v < t);
            let near = |v: &f64| (*v - t).abs() <= 1e-12;
            if cuts.get(index).is_some_and(near)
                || index
                    .checked_sub(1)
                    .and_then(|i| cuts.get(i))
                    .is_some_and(near)
            {
                continue;
            }
            if cuts.len() > MAX_PIECES {
                return Err("分割位置が多すぎます。".into());
            }
            cuts.insert(index, t);
        }
    }
    if cuts.len() == 2 {
        return Ok(vec![(*a[0]).clone()]);
    }
    cuts.windows(2)
        .map(|w| {
            cancelled(stop)?;
            geometry_curve(g.subcurve(w[0], w[1])?, 32, stop)
        })
        .collect()
}

// Non-uniform Catmull-Rom family: shared derivatives at each key, measured
// against the caller's clock. One-sided secants at the end keys. The existing
// two-curve adapter is used verbatim rather than changing its persisted contract.
fn slope(p: &[Vec<P>], keys: &[f64], i: usize, j: usize) -> P {
    let a = i.saturating_sub(1);
    let b = (i + 1).min(keys.len() - 1);
    scale(sub(p[b][j], p[a][j]), 1. / (keys[b] - keys[a]))
}

pub(super) fn tween(lists: &[&[Value]], stop: &dyn Fn() -> bool) -> R<Vec<Value>> {
    let curves = lists.first().copied().unwrap_or(&[]);
    let positions = lists.get(1).copied().unwrap_or(&[]);
    if !(2..=MAX_SECTIONS).contains(&curves.len()) || curves.len() != positions.len() {
        return Err("曲線と通過位置を同じ数だけ (2〜64) 指定してください。".into());
    }
    let keys = positions.iter().map(Value::number).collect::<R<Vec<_>>>()?;
    if keys.first() != Some(&0.)
        || keys.last() != Some(&1.)
        || keys.windows(2).any(|w| w[1] - w[0] < 1e-9)
    {
        return Err("通過位置は0から1まで、十分な間隔で昇順に指定してください。".into());
    }
    let factor = setting(lists, 2)?;
    let samples = setting(lists, 3)?;
    if !(0. ..=1.).contains(&factor) || !(4. ..=512.).contains(&samples) || samples.fract() != 0. {
        return Err("割合または分割数が範囲外です。".into());
    }
    let mut refs = Vec::with_capacity(curves.len());
    for v in curves {
        cancelled(stop)?;
        let Value::Curve(c) = v else {
            return Err("曲線のリストを接続してください。".into());
        };
        refs.push(c.as_ref());
    }
    let closed = refs[0].closed;
    if refs.iter().any(|c| c.closed != closed) {
        return Err("開いた曲線と閉じた曲線を混ぜられません。".into());
    }
    // Validate all input paths, even when evaluating exactly at a key.
    let mut p = Vec::with_capacity(curves.len());
    for c in refs {
        cancelled(stop)?;
        let path = dense_path(c, stop)?;
        p.push(sample_even(&path, samples as usize + 1));
    }
    if curves.len() == 2 {
        return run_item(
            K::CurveTween,
            &[
                &curves[0],
                &curves[1],
                &Value::Number(factor),
                &Value::Number(samples),
            ],
            stop,
        );
    }
    if let Some(index) = keys.iter().position(|k| *k == factor) {
        return Ok(vec![curves[index].clone()]);
    }
    let i = keys.partition_point(|k| *k < factor) - 1;
    let h = keys[i + 1] - keys[i];
    let t = (factor - keys[i]) / h;
    let t2 = t * t;
    let t3 = t2 * t;
    let count = samples as usize + usize::from(!closed);
    let mut out = Vec::with_capacity(count);
    for j in 0..count {
        cancelled(stop)?;
        // Relative form avoids cancellation from a large common translation.
        let base = p[i][j];
        let delta = sub(p[i + 1][j], base);
        let a = scale(slope(&p, &keys, i, j), h * (t3 - 2. * t2 + t));
        let b = scale(slope(&p, &keys, i + 1, j), h * (t3 - t2));
        out.push(add(base, add(scale(delta, 3. * t2 - 2. * t3), add(a, b))));
    }
    Ok(vec![poly_value(out, closed)?])
}

fn inside(p: Vec2, ring: &[Vec2]) -> bool {
    let mut inside = false;
    for (a, b) in ring
        .iter()
        .zip(ring.iter().cycle().skip(1))
        .take(ring.len())
    {
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (b.x - a.x) * (p.y - a.y) / (b.y - a.y) {
            inside = !inside;
        }
    }
    inside
}

/// Coplanar closed polygons: outer loops, holes and islands.
pub(super) fn polygons(list: &[Value], stop: &dyn Fn() -> bool) -> R<Vec<Value>> {
    if !(1..=MAX_SECTIONS).contains(&list.len()) {
        return Err("閉じた境界を1〜64本指定してください。".into());
    }
    let mut rings: Vec<Vec<P>> = Vec::with_capacity(list.len());
    let mut total = 0usize;
    for value in list {
        cancelled(stop)?;
        let Value::Curve(c) = value else {
            return Err("境界曲線のリストを接続してください。".into());
        };
        let g = geometry(c)?;
        if !g.closed()? {
            return Err("境界が閉じていません。".into());
        }
        let spans = linear_spans(&g, stop)?;
        if spans.len() < 3 || dist(spans[0].p[0], spans[spans.len() - 1].p[1]) > PLANAR_TOL {
            return Err("境界を閉じた多角形として扱えません。".into());
        }
        total += spans.len();
        if total.saturating_mul(total) > MAX_PAIRS * 2 {
            return Err("境界の交差候補が多すぎます。".into());
        }
        rings.push(spans.into_iter().map(|s| s.p[0]).collect());
    }
    let plane = kb::fit_plane(&rings[0], None)?;
    // Choose the same normal for either winding and any input loop order.
    // Prefer +Z, then +Y, then +X for nearly vertical planes.
    let n = plane.normal();
    let sign = if n.z.abs() > 1e-9 {
        n.z
    } else if n.y.abs() > 1e-9 {
        n.y
    } else {
        n.x
    };
    let plane = if sign < 0. {
        plane.flipped(false)
    } else {
        plane
    };
    for p in rings.iter().flatten() {
        if plane.height(kb::v3(*p)).abs() > PLANAR_TOL {
            return Err("境界が同一平面上にありません。非平面境界は未対応です。".into());
        }
    }
    check_rings(&rings, stop)?;
    let local: Vec<Vec<Vec2>> = rings
        .iter()
        .map(|ring| ring.iter().map(|p| plane.to_local(kb::v3(*p))).collect())
        .collect();
    let loops: Vec<Loop2> = local
        .iter()
        .map(|ring| Loop2 {
            segs: (0..ring.len())
                .map(|i| Seg2::Line {
                    a: ring[i],
                    b: ring[(i + 1) % ring.len()],
                })
                .collect(),
        })
        .collect();
    nest(&plane, &local, &loops, stop)
}

/// Rings may not cross or touch themselves or each other.
pub(super) fn check_rings(rings: &[Vec<P>], stop: &dyn Fn() -> bool) -> R<()> {
    let total: usize = rings.iter().map(Vec::len).sum();
    if total.saturating_mul(total) > MAX_PAIRS * 2 {
        return Err("境界の交差候補が多すぎます。".into());
    }
    // Reject touching or intersecting rings, and self-intersections before
    // creating any B-rep. Adjacent edges may meet only at their shared vertex.
    let mut edges = Vec::with_capacity(total);
    for (r, ring) in rings.iter().enumerate() {
        for i in 0..ring.len() {
            edges.push((r, i, [ring[i], ring[(i + 1) % ring.len()]]));
        }
    }
    for (i, &(ra, ia, a)) in edges.iter().enumerate() {
        cancelled(stop)?;
        for (j, &(rb, ib, b)) in edges.iter().skip(i + 1).enumerate() {
            if j % 256 == 0 {
                cancelled(stop)?;
            }
            let adjacent = ra == rb && (ib == ia + 1 || ia == 0 && ib + 1 == rings[ra].len());
            if adjacent {
                if overlaps(a, b, PLANAR_TOL) {
                    return Err("境界に重複した辺があります。".into());
                }
                continue;
            }
            let (p, q) = closest_segments(a[0], a[1], b[0], b[1]);
            if dist(p, q) <= PLANAR_TOL {
                return Err("境界が交差または接触しています。".into());
            }
        }
    }
    Ok(())
}

/// Build one trimmed planar face per outer loop, by containment parity.
pub(super) fn nest(
    plane: &solidcraft_geom::Plane,
    local: &[Vec<Vec2>],
    loops: &[Loop2],
    stop: &dyn Fn() -> bool,
) -> R<Vec<Value>> {
    let area: Vec<f64> = loops.iter().map(|lp| lp.signed_area().abs()).collect();
    if area
        .iter()
        .any(|a| !a.is_finite() || *a <= PLANAR_TOL * PLANAR_TOL)
    {
        return Err("境界の面積がゼロまたは無効です。".into());
    }
    let mut parent = vec![None; local.len()];
    let mut depth = vec![0usize; local.len()];
    for (i, ring) in local.iter().enumerate() {
        cancelled(stop)?;
        for (j, other) in local.iter().enumerate() {
            if i != j && inside(ring[0], other) {
                if area[j] <= area[i] {
                    return Err("境界の包含関係を確認できません。".into());
                }
                depth[i] += 1;
                if parent[i].is_none_or(|p: usize| area[j] < area[p]) {
                    parent[i] = Some(j);
                }
            }
        }
    }
    let mut result = Vec::new();
    for (i, outer) in loops.iter().enumerate() {
        if !depth[i].is_multiple_of(2) {
            continue;
        }
        cancelled(stop)?;
        let region = Region2 {
            outer: outer.ccw(),
            holes: loops
                .iter()
                .enumerate()
                .filter(|(j, _)| parent[*j] == Some(i))
                .map(|(_, lp)| lp.ccw().reversed())
                .collect(),
        };
        let body = kb::kernel("境界曲面", stop, || {
            solidcraft_kernel::patch_region(plane, &region)
        })?;
        result.push(Value::Brep(Arc::new(kb::brep(body, stop)?)));
    }
    Ok(result)
}

pub(super) fn side(a: &[&Value], stop: &dyn Fn() -> bool) -> R<Vec<Value>> {
    let g = geometry(curve_at(a, 0)?)?;
    let p = point_at_arg(a, 1)?;
    let origin = point_at_arg(a, 2)?;
    let normal = plane_normal(origin, point_at_arg(a, 3)?, point_at_arg(a, 4)?)?;
    let height = |q: P| dot(sub(q, origin), normal).abs();
    if !finite_point(p) || height(p) > PLANAR_TOL {
        return Err("測る点が指定平面上にありません。".into());
    }
    let spans = linear_spans(&g, stop)?;
    let mut candidates = Vec::with_capacity(spans.len());
    let mut best = f64::INFINITY;
    for span in spans {
        cancelled(stop)?;
        let [start, end] = span.p;
        if height(start) > PLANAR_TOL || height(end) > PLANAR_TOL {
            return Err("曲線が指定平面上にありません。".into());
        }
        let d = sub(end, start);
        let axis = unit(d).ok_or("退化した曲線区間です。")?;
        let q = add(
            start,
            scale(axis, dot(sub(p, start), axis).clamp(0., length(d))),
        );
        let offset = sub(p, q);
        let distance = length(offset);
        let signed = dot(cross(axis, offset), normal);
        best = best.min(distance);
        candidates.push((distance, signed));
    }
    if best <= PLANAR_TOL {
        return number(0.);
    }
    let mut result = None;
    for (distance, signed) in candidates {
        if distance > best + PLANAR_TOL {
            continue;
        }
        if signed.abs() <= PLANAR_TOL {
            return Err("点が区間の延長方向にあり、左右を決められません。".into());
        }
        let s = -signed.signum();
        if result.is_some_and(|old| old != s) {
            return Err("複数の最近区間が異なる左右を示しています。".into());
        }
        result = Some(s);
    }
    number(result.ok_or("曲線の左右を決められません。")?)
}

// Roots of the derivative numerator of a rational quadratic directional
// coordinate. N and W are the power-basis coefficients of its homogeneous
// numerator and positive denominator: (N'W - NW') is only quadratic.
fn quadratic_roots(n: [f64; 3], w: [f64; 3]) -> Vec<f64> {
    let c = n[1] * w[0] - n[0] * w[1];
    let b = 2. * (n[2] * w[0] - n[0] * w[2]);
    let a = n[2] * w[1] - n[1] * w[2];
    let m = a.abs().max(b.abs()).max(c.abs());
    if m == 0. || !m.is_finite() {
        return Vec::new();
    }
    let (a, b, c) = (a / m, b / m, c / m);
    if a == 0. {
        return if b == 0. { Vec::new() } else { vec![-c / b] };
    }
    let d = b.mul_add(b, -4. * a * c);
    if d < 0. {
        return Vec::new();
    }
    let q = -0.5 * (b + d.sqrt().copysign(b));
    if q == 0. {
        vec![-b / (2. * a)]
    } else {
        vec![q / a, c / q]
    }
}

pub(super) fn extreme(a: &[&Value], stop: &dyn Fn() -> bool) -> R<Vec<Value>> {
    let c = curve_at(a, 0)?;
    let g = geometry(c)?;
    let direction = point_at_arg(a, 1)?;
    if !finite_point(direction) {
        return Err("極値方向が無効です。".into());
    }
    let d = unit(direction).ok_or("極値方向がゼロです。")?;
    let mode = num(a, 2)?;
    if mode != 0. && mode != 1. {
        return Err("最高点または最低点を選んでください。".into());
    }
    let d = if mode == 0. { d } else { scale(d, -1.) };
    let origin = g.point(0.)?;
    let mut best = (origin, 0.);
    let mut consider = |p: P| -> R<()> {
        if !finite_point(p) {
            return Err("曲線の極値が無効です。".into());
        }
        let score = dot(sub(p, origin), d);
        if score > best.1 {
            best = (p, score);
        }
        Ok(())
    };
    let degree = g
        .as_nurbs()
        .map(NurbsCurve::degree)
        .ok_or("現在は一次・二次NURBSのみ対応しています。")?;
    if degree == 1 {
        for span in linear_spans(&g, stop)? {
            consider(span.p[0])?;
            consider(span.p[1])?;
        }
    } else if degree == 2 {
        let (pieces, _) = kb::curve_pieces(c, stop)?;
        for piece in pieces {
            cancelled(stop)?;
            let [h0, h1, h2] = piece.h.as_slice() else {
                return Err("二次曲線を精密に分解できません。".into());
            };
            let scalar = |h: &[f64; 4]| dot(sub([h[0], h[1], h[2]], scale(origin, h[3])), d);
            let power = |a: f64, b: f64, c: f64| [a, 2. * (b - a), (c - b) - (b - a)];
            let n = power(scalar(h0), scalar(h1), scalar(h2));
            let w = power(h0[3], h1[3], h2[3]);
            consider(piece.point_at(0.))?;
            for t in quadratic_roots(n, w) {
                if t.is_finite() && t > 0. && t < 1. {
                    consider(piece.point_at(t))?;
                }
            }
            consider(piece.point_at(1.))?;
        }
    } else {
        return Err("現在は一次・二次NURBSのみ対応しています。".into());
    }
    Ok(vec![point_value(best.0)?])
}

// This is a node operation on an existing curve, not a new geometry kernel
// or the rounded rectangle/polygon generators. The conic itself is built by
// the existing exact arc API; line spans are degree-elevated geometrically.
pub(super) fn fillet(a: &[&Value], stop: &dyn Fn() -> bool) -> R<Vec<Value>> {
    let g = geometry(curve_at(a, 0)?)?;
    let t = num(a, 1)?;
    let r = num(a, 2)?;
    if !(0. ..=1.).contains(&t) || !(1e-6..=BIG).contains(&r) {
        return Err("位置または半径が範囲外です。".into());
    }
    if g.closed()? {
        return Err("閉じた曲線の指定位置フィレットは未対応です。".into());
    }
    let spans = linear_spans(&g, stop)?;
    let mut corners = Vec::new();
    for (index, pair) in spans.windows(2).enumerate() {
        cancelled(stop)?;
        let u = unit(sub(pair[0].p[0], pair[0].p[1])).ok_or("退化した区間です。")?;
        let v = unit(sub(pair[1].p[1], pair[1].p[0])).ok_or("退化した区間です。")?;
        let theta = dot(u, v).clamp(-1., 1.).acos();
        if (1e-6..=PI - 1e-6).contains(&theta) {
            corners.push(((pair[0].t[1] - t).abs(), index, u, v, theta));
        }
    }
    corners.sort_by(|a, b| a.0.total_cmp(&b.0));
    let &(_, index, u, v, theta) = corners.first().ok_or("丸められる角がありません。")?;
    if corners
        .get(1)
        .is_some_and(|other| (other.0 - corners[0].0).abs() <= 1e-12)
    {
        return Err("同じ距離に複数の角があります。位置を指定し直してください。".into());
    }
    let vertex = spans[index].p[1];
    let half = theta * 0.5;
    let setback = r / half.tan();
    let before = dist(spans[index].p[0], vertex);
    let after = dist(spans[index + 1].p[1], vertex);
    if !setback.is_finite() || setback <= 1e-9 || setback >= before.min(after) - 1e-9 {
        return Err("指定半径では隣の区間にフィレットを収められません。".into());
    }
    let bisector = unit(add(u, v)).ok_or("角の二等分方向が無効です。")?;
    let center = add(vertex, scale(bisector, r / half.sin()));
    let start = add(vertex, scale(u, setback));
    let end = add(vertex, scale(v, setback));
    let radial = sub(start, center);
    let tangent = scale(u, -r);
    let arc = CurveGeometry::arc(center, radial, tangent, 0., PI - theta)?;
    let actual_start = arc.point(0.)?;
    let actual_end = arc.point(1.)?;
    let error = 1e-8 * r.max(1.);
    if dist(actual_start, start) > error
        || dist(actual_end, end) > error
        || (length(radial) - r).abs() > error
        || dot(radial, u).abs() > error
    {
        return Err("指定半径の接円弧を精度内で作成できません。".into());
    }
    let arc_nurbs = arc.as_nurbs().ok_or("精密な円弧を取得できません。")?;
    let arc_points = arc_nurbs.control_points();
    let arc_weights = arc_nurbs.weights();
    let mut controls = vec![spans[0].p[0]];
    let mut weights = vec![1.];
    for (i, span) in spans.iter().enumerate() {
        cancelled(stop)?;
        let target = if i == index { actual_start } else { span.p[1] };
        let last = *controls.last().ok_or("曲線の点がありません。")?;
        if dist(last, target) <= 1e-9 {
            return Err("フィレット後に退化した区間があります。".into());
        }
        controls.extend([lerp(last, target, 0.5), target]);
        weights.extend([1., 1.]);
        if i == index {
            // The arc endpoints are unit-weight and are shared with the lines.
            controls.extend(arc_points.iter().skip(1).copied());
            weights.extend(arc_weights.iter().skip(1).copied());
        }
    }
    let count = (controls.len() - 1) / 2;
    let mut knots = vec![0.; 3];
    for j in 1..count {
        knots.extend([j as f64 / count as f64; 2]);
    }
    knots.extend([1.; 3]);
    let result = CurveGeometry::nurbs(NurbsCurve::new(2, controls, weights, knots)?);
    Ok(vec![geometry_curve(result, 96, stop)?])
}
