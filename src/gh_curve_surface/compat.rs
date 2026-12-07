//! Scoped curve/surface adapters. No independent geometry kernel.
use super::*;
use crate::curve_nodes::geometry;
use crate::kernel_bridge as kb;
use solidcraft_geom::{Loop2, Region2, Seg2, Vec2};

const MAX_SECTIONS: usize = 64;
const MAX_PAIRS: usize = 2_000_000;
const PLANAR_TOL: f64 = 1e-6;

pub(super) fn project(a: &[&Value], stop: &dyn Fn() -> bool) -> R<Vec<Value>> {
    let source = geometry(curve_at(a, 0)?)?;
    let origin = point_at_arg(a, 1)?;
    let x = point_at_arg(a, 2)?;
    let y = point_at_arg(a, 3)?;
    if ![origin, x, y].into_iter().all(finite_point) {
        return Err("平面の座標が無効です。".into());
    }
    let u = unit(sub(x, origin)).ok_or("平面の X 方向がゼロです。")?;
    let v = unit(sub(y, origin)).ok_or("平面の Y 方向がゼロです。")?;
    let normal = cross(u, v);
    if length(normal) <= 1e-10 {
        return Err("平面上の3点が一直線上にあります。".into());
    }
    let normal = unit(normal).ok_or("平面の法線が無効です。")?;
    cancelled(stop)?;
    let projected = source.affine(|p| sub(p, scale(normal, dot(sub(p, origin), normal))))?;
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
    if g.closed()? {
        return Err("閉じた対象曲線の分割は未対応です。".into());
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
            let t = lerp([sa.t[0], 0., 0.], [sa.t[1], 0., 0.], u)[0];
            if dist(g.point(t)?, p) > tol {
                return Err("交点のパラメータを精度内で復元できません。".into());
            }
            if cuts.len() >= MAX_PIECES {
                return Err("分割位置が多すぎます。".into());
            }
            cuts.push(t);
        }
    }
    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|a, b| (*a - *b).abs() <= 1e-12);
    // Ensure the terminal parameter is retained even when an interior contact
    // rounds to within the duplicate threshold of the end.
    if let Some(last) = cuts.last_mut() {
        *last = 1.;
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
    if keys.first() != Some(&0.) || keys.last() != Some(&1.)
        || keys.windows(2).any(|w| w[1] - w[0] < 1e-9)
    {
        return Err("通過位置は0から1まで、十分な間隔で昇順に指定してください。".into());
    }
    let factor = setting(lists, 2)?;
    let samples = setting(lists, 3)?;
    if !(0. ..=1.).contains(&factor) || !(4. ..=512.).contains(&samples)
        || samples.fract() != 0.
    {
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
            &[&curves[0], &curves[1], &Value::Number(factor), &Value::Number(samples)],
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
    for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)).take(ring.len()) {
        if (a.y > p.y) != (b.y > p.y)
            && p.x < a.x + (b.x - a.x) * (p.y - a.y) / (b.y - a.y)
        {
            inside = !inside;
        }
    }
    inside
}

pub(super) fn boundary(list: &[Value], stop: &dyn Fn() -> bool) -> R<Vec<Value>> {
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
    for p in rings.iter().flatten() {
        if plane.height(kb::v3(*p)).abs() > PLANAR_TOL {
            return Err("境界が同一平面上にありません。非平面境界は未対応です。".into());
        }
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
    let local: Vec<Vec<Vec2>> = rings.iter().map(|ring| {
        ring.iter().map(|p| plane.to_local(kb::v3(*p))).collect()
    }).collect();
    let loops: Vec<Loop2> = local.iter().map(|ring| Loop2 {
        segs: (0..ring.len()).map(|i| Seg2::Line {
            a: ring[i],
            b: ring[(i + 1) % ring.len()],
        }).collect(),
    }).collect();
    let area: Vec<f64> = loops.iter().map(|lp| lp.signed_area().abs()).collect();
    if area.iter().any(|a| !a.is_finite() || *a <= PLANAR_TOL * PLANAR_TOL) {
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
            outer: outer.clone(),
            holes: loops.iter().enumerate().filter(|(j, _)| parent[*j] == Some(i))
                .map(|(_, lp)| lp.clone()).collect(),
        };
        let body = kb::kernel("境界曲面", stop, || solidcraft_kernel::patch_region(&plane, &region))?;
        result.push(Value::Brep(Arc::new(kb::brep(body, stop)?)));
    }
    Ok(result)
}
