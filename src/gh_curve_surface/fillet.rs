//! Exact circular rounding for the existing PolylineFillet node.
//! The rational quadratic construction uses the existing NURBS API.
//! The legacy half-edge setback cap is preserved; preview density is not geometry.
use super::{MAX_POINTS, P, R, add, curve_at, dist, scale, vertices};
use crate::curve_geometry::{CurveGeometry, MAX_CONTROLS, NurbsCurve};
use crate::engine::{cancelled, cross, dot, finite_point, length, num, sub};
use crate::model::{Curve, Value};
use std::{f64::consts::PI, sync::Arc};

const ANGLE_EPS: f64 = 1e-6;

#[derive(Clone, Copy)]
struct Span {
    start: P,
    middle: P,
    end: P,
    weight: f64,
    samples: usize,
}

struct Corner {
    entry: P,
    exit: P,
    arc: Option<Span>,
}

impl Corner {
    fn plain(p: P) -> Self {
        Self {
            entry: p,
            exit: p,
            arc: None,
        }
    }
}

// Absolute coordinate resolution, not a scale-dependent angular test.
// Refuse a construction whose contacts cannot be distinguished in binary64.
fn tolerance(points: &[P]) -> f64 {
    let magnitude = points.iter().flatten().map(|v| v.abs()).fold(0., f64::max);
    1e-12_f64.max(8. * f64::EPSILON * magnitude)
}

fn midpoint(a: P, b: P) -> P {
    scale(add(a, b), 0.5)
}

fn checked_vertices(c: &Curve, stop: &dyn Fn() -> bool) -> R<Vec<P>> {
    let mut v = if let Some(g) = &c.geometry {
        if !g.as_nurbs().is_some_and(|n| n.degree() == 1) {
            return Err("折れ線フィレットは次数1の曲線専用です。".into());
        }
        if g.closed()? != c.closed {
            return Err("曲線の閉状態が精密形状と一致しません。".into());
        }
        // Actual active knot boundaries, not display-only vertices.
        let mut p = g
            .breaks()
            .into_iter()
            .map(|t| {
                cancelled(stop)?;
                g.point(t)
            })
            .collect::<R<Vec<_>>>()?;
        if c.closed {
            let first = *p.first().ok_or("曲線の点がありません。")?;
            let last = *p.last().ok_or("曲線の点がありません。")?;
            if dist(first, last) > tolerance(&[first, last]) {
                return Err("閉じた曲線の継ぎ目が一致しません。".into());
            }
            p.pop();
        }
        p
    } else {
        vertices(c)?
    };
    if v.len() > MAX_POINTS * 2
        || v.len() < if c.closed { 3 } else { 2 }
        || v.iter().any(|p| !finite_point(*p))
    {
        return Err("フィレットの頂点数または座標が無効です。".into());
    }
    // Include the closing edge in exactly the same validation as open edges.
    if c.closed {
        v.push(v[0]);
    }
    for pair in v.windows(2) {
        cancelled(stop)?;
        if dist(pair[0], pair[1]) <= tolerance(pair) {
            return Err("フィレットに長さ0または精度以下の辺があります。".into());
        }
    }
    if c.closed {
        v.pop();
    }
    Ok(v)
}

fn rounded(a: P, b: P, c: P, radius: f64, steps: usize) -> R<Corner> {
    let (u, v) = (sub(a, b), sub(c, b));
    let (lu, lv) = (length(u), length(v));
    let (u, v) = (scale(u, 1. / lu), scale(v, 1. / lv));
    // atan2 retains the angular information near parallel and antiparallel
    // directions that an acos(dot) calculation loses.
    let theta = length(cross(u, v)).atan2(dot(u, v).clamp(-1., 1.));
    if PI - theta <= ANGLE_EPS {
        return Ok(Corner::plain(b));
    }
    if theta <= ANGLE_EPS {
        return Err("折り返し角では接円弧を定義できません。".into());
    }

    let half = theta * 0.5;
    let setback = (radius / half.tan()).min(0.5 * lu.min(lv));
    // When both corners use half of their shared edge, use the identical
    // midpoint on both sides so no artificial zero-length segment appears.
    let entry = if setback == 0.5 * lu {
        midpoint(a, b)
    } else {
        add(b, scale(u, setback))
    };
    let exit = if setback == 0.5 * lv {
        midpoint(b, c)
    } else {
        add(b, scale(v, setback))
    };
    let tol = tolerance(&[a, b, c]);
    if !setback.is_finite()
        || setback <= tol
        || !finite_point(entry)
        || !finite_point(exit)
        || dist(entry, exit) <= tol
        || (dist(entry, b) - setback).abs() > tol
        || (dist(exit, b) - setback).abs() > tol
    {
        return Err("指定された半径では精度内に接点を作れません。".into());
    }

    // The tangent lines intersect at b. A rational quadratic with this
    // control point and weight cos(sweep/2) = sin(theta/2) is the circle
    // of radius setback*tan(theta/2); unlike a sampled polyline it is G1
    // at both contacts. No remote circle centre or slerp division needed.
    Ok(Corner {
        entry,
        exit,
        arc: Some(Span {
            start: entry,
            middle: b,
            end: exit,
            weight: half.sin(),
            samples: steps,
        }),
    })
}

fn append_line(spans: &mut Vec<Span>, start: P, end: P) -> R<()> {
    if start == end {
        return Ok(());
    }
    let middle = midpoint(start, end);
    if middle == start || middle == end {
        return Err("フィレット後の直線区間を精度内で表現できません。".into());
    }
    spans.push(Span {
        start,
        middle,
        end,
        weight: 1.,
        samples: 1,
    });
    Ok(())
}

pub(super) fn run(a: &[&Value], stop: &dyn Fn() -> bool) -> R<Vec<Value>> {
    let c = curve_at(a, 0)?;
    let (radius, steps) = (num(a, 1)?, num(a, 2)?);
    if radius < 0. {
        return Err("フィレット半径は0以上にしてください。".into());
    }
    if !(1. ..=64.).contains(&steps) || steps.fract() != 0. {
        return Err("円弧の分割数は1〜64の整数にしてください。".into());
    }
    if radius == 0. {
        return Ok(vec![Value::clone(a[0])]);
    }
    let steps = steps as usize;
    let v = checked_vertices(c, stop)?;
    let count = v.len();
    let mut corners = Vec::with_capacity(count);
    for (i, &p) in v.iter().enumerate() {
        cancelled(stop)?;
        let corner = if !c.closed && (i == 0 || i + 1 == count) {
            Corner::plain(p)
        } else {
            rounded(
                v[(i + count - 1) % count],
                p,
                v[(i + 1) % count],
                radius,
                steps,
            )?
        };
        corners.push(corner);
    }
    if corners.iter().all(|corner| corner.arc.is_none()) {
        return Ok(vec![Value::clone(a[0])]);
    }

    let start = corners[0].entry;
    let mut current = start;
    let mut spans = Vec::with_capacity(count * 2);
    for corner in corners {
        cancelled(stop)?;
        append_line(&mut spans, current, corner.entry)?;
        if let Some(arc) = corner.arc {
            spans.push(arc);
        }
        current = corner.exit;
    }
    if c.closed {
        append_line(&mut spans, current, start)?;
    }
    let span_count = spans.len();
    let point_count = 1 + spans.iter().map(|span| span.samples).sum::<usize>();
    if span_count > (MAX_CONTROLS - 1) / 2 || point_count - usize::from(c.closed) > MAX_POINTS * 2 {
        return Err("フィレットの制御点または表示点が多すぎます。".into());
    }

    // Concatenate exact degree-elevated lines and circular Bézier spans
    // using double interior knots and shared unit-weight endpoints.
    let mut controls = vec![start];
    let mut weights = vec![1.];
    let mut knots = vec![0.; 3];
    for (i, span) in spans.iter().enumerate() {
        cancelled(stop)?;
        controls.extend([span.middle, span.end]);
        weights.extend([span.weight, 1.]);
        if i + 1 < span_count {
            knots.extend([(i + 1) as f64 / span_count as f64; 2]);
        }
    }
    knots.extend([1.; 3]);
    let geometry = CurveGeometry::nurbs(NurbsCurve::new(2, controls, weights, knots)?);

    // Preserve the requested number of display subdivisions per corner,
    // while keeping exact geometry independent of that setting.
    let mut points = Vec::with_capacity(point_count);
    points.push(spans[0].start);
    for (i, span) in spans.iter().enumerate() {
        for j in 1..=span.samples {
            cancelled(stop)?;
            let p = if j == span.samples {
                span.end
            } else {
                geometry.point((i as f64 + j as f64 / span.samples as f64) / span_count as f64)?
            };
            if !finite_point(p) || points.last() == Some(&p) {
                return Err("フィレットの表示点を精度内で表現できません。".into());
            }
            points.push(p);
        }
    }
    if c.closed {
        points.pop();
    }
    Ok(vec![Value::Curve(Arc::new(Curve {
        points,
        closed: c.closed,
        geometry: Some(geometry),
    }))])
}
