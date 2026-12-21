//! Exact splitting of NURBS curves at their mutual intersections (#690).
//! Intersections come from the shared exact curve/curve solver; pieces are
//! sub-intervals of the original basis, so they are never resampled.
use super::*;
use crate::curve_nodes::geometry;
use crate::kernel_bridge as kb;

/// A curve "passes through" an intersection point within this distance. The
/// shared solver accepts a residual of ten times its absolute tolerance.
const HIT: f64 = 2e-5;
const MAX_CURVES: usize = 64;
const MAX_SPANS: usize = 1024;

fn golden(
    g: &CurveGeometry,
    p: P,
    mut lo: f64,
    mut hi: f64,
    stop: &dyn Fn() -> bool,
) -> R<(f64, f64)> {
    const RATIO: f64 = 0.618_033_988_749_894_9;
    let gap = |t: f64| -> R<f64> { Ok(dist(g.point(t)?, p)) };
    let ends = [(lo, gap(lo)?), (hi, gap(hi)?)];
    let (mut x, mut y) = (hi - (hi - lo) * RATIO, lo + (hi - lo) * RATIO);
    let (mut fx, mut fy) = (gap(x)?, gap(y)?);
    for _ in 0..80 {
        cancelled(stop)?;
        if !(lo < x && x < y && y < hi) {
            break;
        }
        if fx < fy {
            (hi, y, fy) = (y, x, fx);
            x = hi - (hi - lo) * RATIO;
            fx = gap(x)?;
        } else {
            (lo, x, fx) = (x, y, fy);
            y = lo + (hi - lo) * RATIO;
            fy = gap(y)?;
        }
    }
    let mut best = if fx < fy { (x, fx) } else { (y, fy) };
    for end in ends {
        if end.1 <= best.1 {
            best = end;
        }
    }
    Ok(best)
}

/// Every parameter at which `g` visits `p`.
fn visits(g: &CurveGeometry, p: P, stop: &dyn Fn() -> bool) -> R<Vec<(f64, f64)>> {
    let degree = g.as_nurbs().map_or(1, NurbsCurve::degree);
    let breaks = g.breaks();
    if breaks.len() > MAX_SPANS + 1 {
        return Err("曲線の区間が多すぎます。「曲線を再構築」で単純にしてください。".into());
    }
    let n = 16 * degree.max(1);
    let mut found = Vec::new();
    for w in breaks.windows(2) {
        cancelled(stop)?;
        let at = |i: usize| w[0] + (w[1] - w[0]) * (i as f64 / n as f64);
        let d = (0..=n)
            .map(|i| Ok(dist(g.point(at(i))?, p)))
            .collect::<R<Vec<f64>>>()?;
        for i in 0..=n {
            let (l, r) = (i.saturating_sub(1), (i + 1).min(n));
            if d[i] > d[l] || d[i] > d[r] {
                continue;
            }
            let (t, gap) = golden(g, p, at(l), at(r), stop)?;
            if gap <= HIT {
                found.push((t, gap));
            }
        }
    }
    Ok(found)
}

/// Same visit: close in space at both parameters and all the way between.
fn same_visit(g: &CurveGeometry, a: f64, b: f64) -> R<bool> {
    let pa = g.point(a)?;
    for f in [0.25, 0.5, 0.75, 1.] {
        if dist(g.point(a + (b - a) * f)?, pa) > 2. * HIT {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Sorted cut parameters, merged in parameter and distance. Open curves drop
/// their ends; a closed curve keeps a cut at its seam as parameter 0.
fn cuts(g: &CurveGeometry, points: &[P], stop: &dyn Fn() -> bool) -> R<Vec<f64>> {
    let closed = g.closed()?;
    let mut all = Vec::new();
    for &p in points {
        all.extend(visits(g, p, stop)?);
    }
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for hit in all {
        cancelled(stop)?;
        if let Some(last) = merged.last_mut()
            && same_visit(g, last.0, hit.0)?
        {
            if hit.1 < last.1 {
                *last = hit;
            }
            continue;
        }
        merged.push(hit);
    }
    let mut out = Vec::with_capacity(merged.len());
    let mut seam = false;
    for (t, _) in merged {
        if same_visit(g, t, 0.)? || same_visit(g, t, 1.)? {
            seam = true;
        } else {
            out.push(t);
        }
    }
    if closed && seam {
        out.insert(0, 0.);
    }
    if out.len() > MAX_PIECES {
        return Err("分割位置が多すぎます。".into());
    }
    Ok(out)
}

/// The piece of a closed curve that runs through its seam, as one NURBS made
/// of the exact Bezier spans of both halves.
fn wrapped(g: &CurveGeometry, from: f64, to: f64, stop: &dyn Fn() -> bool) -> R<CurveGeometry> {
    let mut spans: Vec<(Vec<[f64; 4]>, f64)> = Vec::new();
    for half in [g.subcurve(from, 1.)?, g.subcurve(0., to)?] {
        let width = if spans.is_empty() { 1. - from } else { to };
        let breaks = half.breaks();
        let pieces = kb::exact_pieces(&half, stop)?;
        if pieces.len() + 1 != breaks.len() {
            return Err("閉じた曲線の継ぎ目をまたぐ断片を正確に作れません。".into());
        }
        for (piece, w) in pieces.into_iter().zip(breaks.windows(2)) {
            spans.push((piece.h, (w[1] - w[0]) * width));
        }
    }
    let total: f64 = spans.iter().map(|s| s.1).sum();
    let degree = spans.first().map_or(0, |s| s.0.len().saturating_sub(1));
    let mut h: Vec<[f64; 4]> = Vec::new();
    let mut knots = vec![0.; degree + 1];
    let mut at = 0.;
    for (i, (span, width)) in spans.iter().enumerate() {
        cancelled(stop)?;
        if span.len() != degree + 1 {
            return Err("曲線の次数がそろっていません。".into());
        }
        // Scaling all homogeneous controls of one Bezier span keeps its shape.
        let factor = match (h.last(), span.first()) {
            (Some(last), Some(first)) => last[3] / first[3],
            _ => 1.,
        };
        let skip = usize::from(i > 0);
        h.extend(span.iter().skip(skip).map(|c| c.map(|x| x * factor)));
        at += width / total;
        if i + 1 < spans.len() {
            knots.extend(std::iter::repeat_n(at, degree));
        }
    }
    knots.extend(std::iter::repeat_n(1., degree + 1));
    let points = h.iter().map(|c| [c[0] / c[3], c[1] / c[3], c[2] / c[3]]);
    let weights = h.iter().map(|c| c[3]).collect();
    Ok(CurveGeometry::nurbs(NurbsCurve::new(
        degree,
        points.collect(),
        weights,
        knots,
    )?))
}

fn pieces(
    value: &Value,
    g: &CurveGeometry,
    points: &[P],
    stop: &dyn Fn() -> bool,
) -> R<Vec<Value>> {
    let cuts = cuts(g, points, stop)?;
    let (Some(&first), Some(&last)) = (cuts.first(), cuts.last()) else {
        return Ok(vec![value.clone()]);
    };
    let closed = g.closed()?;
    let mut parts = Vec::new();
    if !closed {
        parts.push(g.subcurve(0., first)?);
    }
    for w in cuts.windows(2) {
        parts.push(g.subcurve(w[0], w[1])?);
    }
    if !closed || first == 0. {
        parts.push(g.subcurve(last, 1.)?);
    } else {
        parts.push(wrapped(g, last, first, stop)?);
    }
    parts
        .into_iter()
        .map(|part| {
            cancelled(stop)?;
            geometry_curve(part, 96, stop)
        })
        .collect()
}

fn source(value: &Value) -> R<(&Curve, CurveGeometry)> {
    let Value::Curve(c) = value else {
        return Err("曲線を接続してください。".into());
    };
    let g = geometry(c)?;
    if g.as_nurbs().is_none() {
        return Err("分割できるのは直線・円弧・NURBS 曲線です。".into());
    }
    Ok((c.as_ref(), g))
}

/// Intersection points of two curves. Tangential contacts are points like any
/// other; a shared stretch has no unique cut and is reported as an error.
fn contacts(a: &Curve, b: &Curve, stop: &dyn Fn() -> bool) -> R<Vec<P>> {
    let report = kb::curve_curve_report(a, b, stop)?;
    if let Some(o) = report.overlaps.first() {
        let show = |p: P| format!("({:.3}, {:.3}, {:.3})", p[0], p[1], p[2]);
        return Err(format!(
            "曲線が重なる区間があるため分割できません（{} 〜 {}）。",
            show(o.start),
            show(o.end)
        ));
    }
    Ok(report.points)
}

/// Split the first curve by the second.
pub(super) fn by_curve(a: &Value, b: &Value, stop: &dyn Fn() -> bool) -> R<Vec<Value>> {
    let (ca, ga) = source(a)?;
    let (cb, _) = source(b)?;
    let points = contacts(ca, cb, stop)?;
    pieces(a, &ga, &points, stop)
}

/// Split every curve of a list at its intersections with all the others.
pub(super) fn mutual(list: &[Value], stop: &dyn Fn() -> bool) -> R<Vec<Value>> {
    if !(2..=MAX_CURVES).contains(&list.len()) {
        return Err("曲線を2〜64本指定してください。".into());
    }
    let curves = list.iter().map(source).collect::<R<Vec<_>>>()?;
    let mut points: Vec<Vec<P>> = vec![Vec::new(); curves.len()];
    for i in 0..curves.len() {
        for j in i + 1..curves.len() {
            cancelled(stop)?;
            let found = contacts(curves[i].0, curves[j].0, stop)?;
            points[i].extend(&found);
            points[j].extend(&found);
            if points[i].len() > MAX_PIECES || points[j].len() > MAX_PIECES {
                return Err("分割位置が多すぎます。".into());
            }
        }
    }
    let mut out = Vec::new();
    for ((value, (_, g)), p) in list.iter().zip(&curves).zip(&points) {
        out.extend(pieces(value, g, p, stop)?);
        if out.len() > MAX_PIECES {
            return Err("断片が多すぎます。".into());
        }
    }
    Ok(out)
}
