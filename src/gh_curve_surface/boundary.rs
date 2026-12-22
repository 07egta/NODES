//! Surfaces from boundary curves (#692). Coplanar loops become trimmed planar
//! faces; other loops become a bilinearly blended Coons patch whose control net
//! reproduces the input curves exactly (degree elevation, common knots).
use super::*;
use crate::curve_nodes::geometry;
use crate::kernel_bridge as kb;
use solidcraft_geom::{Loop2, Plane, Vec2};

type H = [f64; 4];
const MAX_CURVES: usize = 64;
const MAX_SPANS: usize = 64;
const MAX_DEGREE: usize = 7;

/// An oriented parameter range of an input curve (`from > to` runs backwards).
#[derive(Clone, Copy)]
struct Range {
    curve: usize,
    from: f64,
    to: f64,
}

/// A piecewise rational Bézier curve on [0, 1].
struct Side {
    breaks: Vec<f64>,
    spans: Vec<Vec<H>>,
}

fn mix(a: H, b: H, t: f64) -> H {
    std::array::from_fn(|k| a[k] * (1. - t) + b[k] * t)
}

fn scaled(a: H, f: f64) -> H {
    a.map(|x| x * f)
}

fn cart(h: H) -> P {
    [h[0] / h[3], h[1] / h[3], h[2] / h[3]]
}

fn split_bezier(c: &[H], t: f64) -> (Vec<H>, Vec<H>) {
    let mut work = c.to_vec();
    let (mut left, mut right) = (Vec::new(), Vec::new());
    while let (Some(&a), Some(&b)) = (work.first(), work.last()) {
        left.push(a);
        right.push(b);
        work = work.windows(2).map(|w| mix(w[0], w[1], t)).collect();
    }
    right.reverse();
    (left, right)
}

fn elevate(mut c: Vec<H>, degree: usize) -> Vec<H> {
    while c.len() <= degree {
        let n = c.len();
        c = (0..=n)
            .map(|i| {
                let a = i as f64 / n as f64;
                let prev = c[i.saturating_sub(1)];
                let next = c[i.min(n - 1)];
                mix(next, prev, a)
            })
            .collect();
    }
    c
}

impl Side {
    fn degree(&self) -> usize {
        self.spans.iter().map(|s| s.len() - 1).max().unwrap_or(1)
    }
    fn first(&self) -> H {
        self.spans[0][0]
    }
    fn last(&self) -> H {
        let s = &self.spans[self.spans.len() - 1];
        s[s.len() - 1]
    }
    fn scale(&mut self, f: f64) {
        for h in self.spans.iter_mut().flatten() {
            *h = scaled(*h, f);
        }
    }
    fn reversed(mut self) -> Self {
        self.spans.reverse();
        for s in &mut self.spans {
            s.reverse();
        }
        self.breaks = self.breaks.iter().rev().map(|b| 1. - b).collect();
        self
    }
    /// Multiply the homogeneous curve by the linear factor `a..b`: the same
    /// points at the same parameters, with other end weights, one degree up.
    fn reweight(&mut self, a: f64, b: f64) {
        for (i, span) in self.spans.iter_mut().enumerate() {
            let lo = a + (b - a) * self.breaks[i];
            let hi = a + (b - a) * self.breaks[i + 1];
            let n = span.len();
            *span = (0..=n)
                .map(|k| {
                    let t = k as f64 / n as f64;
                    let prev = scaled(span[k.saturating_sub(1)], hi);
                    let next = scaled(span[k.min(n - 1)], lo);
                    mix(next, prev, t)
                })
                .collect();
        }
    }
    fn split_at(&mut self, t: f64) {
        if self.breaks.iter().any(|b| (b - t).abs() <= 1e-12) {
            return;
        }
        let i = self.breaks.partition_point(|b| *b < t) - 1;
        let local = (t - self.breaks[i]) / (self.breaks[i + 1] - self.breaks[i]);
        let (l, r) = split_bezier(&self.spans[i], local);
        self.spans[i] = l;
        self.spans.insert(i + 1, r);
        self.breaks.insert(i + 1, t);
    }
    /// Control points at a common degree, joints shared.
    fn controls(&self, degree: usize) -> Vec<H> {
        let mut out: Vec<H> = Vec::new();
        for span in &self.spans {
            let c = elevate(span.clone(), degree);
            let skip = usize::from(!out.is_empty());
            out.extend(c.into_iter().skip(skip));
        }
        out
    }
    fn knots(&self, degree: usize) -> Vec<f64> {
        let mut k = vec![0.; degree + 1];
        for &b in &self.breaks[1..self.breaks.len() - 1] {
            k.extend(std::iter::repeat_n(b, degree));
        }
        k.extend(std::iter::repeat_n(1., degree + 1));
        k
    }
    /// Values of the control points of the identity function (Greville points).
    fn greville(&self, degree: usize) -> Vec<f64> {
        let mut out = vec![0.];
        for w in self.breaks.windows(2) {
            out.extend((1..=degree).map(|i| w[0] + (w[1] - w[0]) * i as f64 / degree as f64));
        }
        out
    }
}

/// Make `a` and `b` share their breaks.
fn merge(a: &mut Side, b: &mut Side) -> R<()> {
    for t in b.breaks.clone() {
        a.split_at(t);
    }
    for t in a.breaks.clone() {
        b.split_at(t);
    }
    if a.spans.len() != b.spans.len() || a.spans.len() > 2 * MAX_SPANS {
        return Err("境界曲線の区間をそろえられません。曲線を単純にしてください。".into());
    }
    Ok(())
}

fn side(curves: &[CurveGeometry], ranges: &[Range], stop: &dyn Fn() -> bool) -> R<Side> {
    let mut out = Side {
        breaks: vec![0.],
        spans: Vec::new(),
    };
    let share = 1. / ranges.len() as f64;
    for (n, r) in ranges.iter().enumerate() {
        cancelled(stop)?;
        let sub = curves[r.curve].subcurve(r.from.min(r.to), r.from.max(r.to))?;
        let breaks = sub.breaks();
        let pieces = kb::exact_pieces(&sub, stop)?;
        if pieces.len() + 1 != breaks.len() || out.spans.len() + pieces.len() > MAX_SPANS {
            return Err("境界曲線の区間が多すぎるか、分解できません。".into());
        }
        let mut part = Side {
            breaks,
            spans: pieces.into_iter().map(|p| p.h).collect(),
        };
        if r.from > r.to {
            part = part.reversed();
        }
        if let (false, Some(first)) = (out.spans.is_empty(), part.spans.first()) {
            let factor = out.last()[3] / first[0][3];
            let joint = out.last();
            part.scale(factor);
            part.spans[0][0] = joint;
        }
        out.breaks
            .extend(part.breaks.iter().skip(1).map(|b| (n as f64 + b) * share));
        out.spans.append(&mut part.spans);
    }
    Ok(out)
}

/// Control row, breaks, degree, input ranges, and whether they run backwards.
type Check<'a> = (&'a [H], &'a [f64], usize, &'a [Range], bool);

/// Boundary value of a control row at `s`.
fn value(controls: &[H], breaks: &[f64], degree: usize, s: f64) -> P {
    let i = breaks
        .partition_point(|b| *b <= s)
        .saturating_sub(1)
        .min(breaks.len() - 2);
    let t = (s - breaks[i]) / (breaks[i + 1] - breaks[i]);
    let (left, _) = split_bezier(&controls[i * degree..=(i + 1) * degree], t);
    cart(left[left.len() - 1])
}

/// The Coons patch of one loop of ranges, and its largest boundary error.
fn coons(
    curves: &[CurveGeometry],
    mut ranges: Vec<Range>,
    gap: f64,
    stop: &dyn Fn() -> bool,
) -> R<(Value, f64)> {
    if ranges.len() == 1 {
        let r = ranges[0];
        let g = &curves[r.curve];
        let breaks = g.breaks();
        let at = |i: usize, n: usize| r.from + (r.to - r.from) * i as f64 / n as f64;
        ranges = if g.as_nurbs().is_some_and(|n| n.degree() == 1) && breaks.len() > 3 {
            let mut spans: Vec<Range> = breaks
                .windows(2)
                .map(|w| Range {
                    from: w[0],
                    to: w[1],
                    ..r
                })
                .collect();
            if r.from > r.to {
                spans.reverse();
                for s in &mut spans {
                    std::mem::swap(&mut s.from, &mut s.to);
                }
            }
            spans
        } else {
            (0..4)
                .map(|i| Range {
                    from: at(i, 4),
                    to: at(i + 1, 4),
                    ..r
                })
                .collect()
        };
    }
    if ranges.len() == 2 {
        ranges = ranges
            .iter()
            .flat_map(|r| {
                let mid = (r.from + r.to) * 0.5;
                [Range { to: mid, ..*r }, Range { from: mid, ..*r }]
            })
            .collect();
    }
    let n = ranges.len();
    let count = n.min(4);
    let groups: Vec<Vec<Range>> = (0..count)
        .map(|k| ranges[k * n / count..(k + 1) * n / count].to_vec())
        .collect();
    let mut s = groups
        .iter()
        .map(|g| side(curves, g, stop))
        .collect::<R<Vec<_>>>()?;
    // Sides in surface orientation: c0, c1 run along u and d0, d1 along v.
    let left = if count == 4 { s.pop() } else { None };
    let (Some(top), Some(mut d1), Some(mut c0)) = (s.pop(), s.pop(), s.pop()) else {
        return Err("境界の辺が足りません。".into());
    };
    let (mut c1, left) = (top.reversed(), left.map(Side::reversed));
    c0.scale(1. / c0.first()[3]);
    d1.scale(c0.last()[3] / d1.first()[3]);
    c1.scale(d1.last()[3] / c1.last()[3]);
    let mut d0 = match left {
        Some(mut d0) => {
            d0.scale(c0.first()[3] / d0.first()[3]);
            let ratio = d0.last()[3] / c1.first()[3];
            if (ratio - 1.).abs() > 1e-12 {
                c1.reweight(ratio, 1.);
            }
            d0
        }
        None => Side {
            breaks: vec![0., 1.],
            spans: vec![vec![c0.first(), c1.first()]],
        },
    };
    merge(&mut c0, &mut c1)?;
    merge(&mut d0, &mut d1)?;
    let pu = c0.degree().max(c1.degree());
    let pv = d0.degree().max(d1.degree());
    if pu > MAX_DEGREE || pv > MAX_DEGREE {
        return Err("境界曲線の次数が高すぎます（曲面は7次まで）。".into());
    }
    let (b, t) = (c0.controls(pu), c1.controls(pu));
    let (l, r) = (d0.controls(pv), d1.controls(pv));
    let (gu, gv) = (c0.greville(pu), d0.greville(pv));
    let (p00, p10) = (b[0], b[b.len() - 1]);
    let (p01, p11) = (t[0], t[t.len() - 1]);
    let mut net = Vec::with_capacity(gu.len());
    for (i, &u) in gu.iter().enumerate() {
        cancelled(stop)?;
        let row: Vec<H> = gv
            .iter()
            .enumerate()
            .map(|(j, &v)| {
                // Boundary rows are copied so that they stay exact.
                if j == 0 {
                    b[i]
                } else if j + 1 == gv.len() {
                    t[i]
                } else if i == 0 {
                    l[j]
                } else if i + 1 == gu.len() {
                    r[j]
                } else {
                    let ruled_v = mix(b[i], t[i], v);
                    let ruled_u = mix(l[j], r[j], u);
                    let corners = mix(mix(p00, p10, u), mix(p01, p11, u), v);
                    std::array::from_fn(|k| ruled_v[k] + ruled_u[k] - corners[k])
                }
            })
            .collect();
        if row.iter().any(|h| h[3] <= 1e-9) {
            return Err("この境界の重みの組み合わせでは曲面を作れません。".into());
        }
        net.push(row);
    }
    // Measure the surface's four sides against the input curves.
    let bottom: Vec<H> = net.iter().map(|row| row[0]).collect();
    let top: Vec<H> = net.iter().map(|row| row[row.len() - 1]).collect();
    let right = net[net.len() - 1].clone();
    let mut checks: Vec<Check> = vec![
        (&bottom, &c0.breaks, pu, &groups[0], false),
        (&right, &d1.breaks, pv, &groups[1], false),
        (&top, &c1.breaks, pu, &groups[2], true),
    ];
    if count == 4 {
        checks.push((&net[0], &d0.breaks, pv, &groups[3], true));
    }
    let mut error: f64 = 0.;
    for (controls, breaks, degree, group, backwards) in checks {
        for (k, range) in group.iter().enumerate() {
            cancelled(stop)?;
            for i in 0..=32 {
                let x = f64::from(i) / 32.;
                let at = (k as f64 + x) / group.len() as f64;
                let at = if backwards { 1. - at } else { at };
                let want = curves[range.curve].point(range.from + (range.to - range.from) * x)?;
                error = error.max(dist(value(controls, breaks, degree, at), want));
            }
        }
    }
    if !error.is_finite() || error > gap + 1e-8 {
        return Err(format!("境界との誤差 {error:e} mm が大きすぎます。"));
    }
    let (ku, kv) = (c0.knots(pu), d0.knots(pv));
    let body = kb::kernel("境界曲面", stop, || {
        solidcraft_kernel::sheet_from_net(ku, kv, net)
    })?;
    Ok((Value::Brep(Arc::new(kb::brep(body, stop)?)), error))
}

/// Order the curves into closed loops, reversing open ones as needed.
fn loops(curves: &[CurveGeometry], gap: f64, stop: &dyn Fn() -> bool) -> R<Vec<Vec<Range>>> {
    let mut open = Vec::new();
    let mut out = Vec::new();
    for (curve, g) in curves.iter().enumerate() {
        let whole = Range {
            curve,
            from: 0.,
            to: 1.,
        };
        if g.closed()? {
            out.push(vec![whole]);
        } else {
            open.push(whole);
        }
    }
    while !open.is_empty() {
        cancelled(stop)?;
        let first = open.remove(0);
        let start = curves[first.curve].point(first.from)?;
        let mut chain = vec![first];
        let mut end = curves[first.curve].point(first.to)?;
        while dist(start, end) > gap {
            let mut next = None;
            for (i, r) in open.iter().enumerate() {
                let g = &curves[r.curve];
                if dist(g.point(0.)?, end) <= gap {
                    next = Some((i, false));
                    break;
                }
                if dist(g.point(1.)?, end) <= gap {
                    next = Some((i, true));
                    break;
                }
            }
            let Some((i, backwards)) = next else {
                return Err("境界が閉じていません。曲線の端どうしをつないでください。".into());
            };
            let mut r = open.remove(i);
            if backwards {
                std::mem::swap(&mut r.from, &mut r.to);
            }
            end = curves[r.curve].point(r.to)?;
            chain.push(r);
        }
        out.push(chain);
    }
    Ok(out)
}

struct Sampled {
    ring: Vec<P>,
    controls: Vec<P>,
    pieces: Vec<kb::Piece>,
}

fn sample(curves: &[CurveGeometry], ranges: &[Range], stop: &dyn Fn() -> bool) -> R<Sampled> {
    let mut pieces = Vec::new();
    for r in ranges {
        let mut part = side(curves, std::slice::from_ref(r), stop)?.spans;
        pieces.extend(part.drain(..).map(|h| kb::Piece { h }));
    }
    let per = (600 / pieces.len().max(1)).clamp(2, 48);
    let mut ring = Vec::new();
    let mut controls = Vec::new();
    for p in &pieces {
        cancelled(stop)?;
        let steps = if p.h.len() <= 2 { 1 } else { per };
        for i in 0..steps {
            let (left, _) = split_bezier(&p.h, i as f64 / steps as f64);
            ring.push(cart(left[left.len() - 1]));
        }
        controls.extend(p.h.iter().map(|&h| cart(h)));
    }
    Ok(Sampled {
        ring,
        controls,
        pieces,
    })
}

/// The plane of a loop if all its control points lie on it.
fn plane_of(s: &Sampled, tolerance: f64) -> Option<Plane> {
    let plane = kb::fit_plane(&s.ring, None).ok()?;
    // The same normal for either winding: prefer +Z, then +Y, then +X.
    let n = plane.normal();
    let sign = [n.z, n.y, n.x]
        .into_iter()
        .find(|v| v.abs() > 1e-9)
        .unwrap_or(1.);
    let plane = if sign < 0. {
        plane.flipped(false)
    } else {
        plane
    };
    on_plane(&plane, s, tolerance).then_some(plane)
}

fn on_plane(plane: &Plane, s: &Sampled, tolerance: f64) -> bool {
    s.controls
        .iter()
        .all(|p| plane.height(kb::v3(*p)).abs() <= tolerance)
}

fn flat(plane: &Plane, loops: &[&Sampled], stop: &dyn Fn() -> bool) -> R<Vec<Value>> {
    let rings: Vec<Vec<P>> = loops.iter().map(|s| s.ring.clone()).collect();
    compat::check_rings(&rings, stop)?;
    let local: Vec<Vec<Vec2>> = rings
        .iter()
        .map(|r| r.iter().map(|p| plane.to_local(kb::v3(*p))).collect())
        .collect();
    let shapes = loops
        .iter()
        .map(|s| {
            let lp = Loop2 {
                segs: kb::pieces_to_segs(plane, &s.pieces, true)?,
            };
            Ok(if lp.signed_area() < 0. {
                lp.reversed()
            } else {
                lp
            })
        })
        .collect::<R<Vec<_>>>()?;
    compat::nest(plane, &local, &shapes, stop)
}

/// Faces from boundary curves, and the largest distance measured between the
/// input curves and the boundary of a non-planar patch (0 for planar faces).
pub fn surfaces(list: &[Value], stop: &dyn Fn() -> bool) -> R<(Vec<Value>, f64)> {
    if !(1..=MAX_CURVES).contains(&list.len()) {
        return Err("境界の曲線を1〜64本指定してください。".into());
    }
    let mut curves = Vec::with_capacity(list.len());
    let mut polygons = true;
    let mut size: f64 = 1.;
    for v in list {
        cancelled(stop)?;
        let Value::Curve(c) = v else {
            return Err("境界曲線のリストを接続してください。".into());
        };
        let g = geometry(c)?;
        let Some(n) = g.as_nurbs() else {
            return Err("境界にできるのは直線・円弧・NURBS 曲線です。".into());
        };
        polygons &= n.degree() == 1 && g.closed()?;
        let start = g.point(0.)?;
        for p in n.control_points() {
            size = size.max(dist(p, start));
        }
        curves.push(g);
    }
    if !size.is_finite() {
        return Err("境界の座標が無効です。".into());
    }
    let gap = 1e-6 * size.max(1.);
    let tolerance = 1e-6_f64.max(1e-9 * size);
    let found = loops(&curves, gap, stop)?;
    let sampled = found
        .iter()
        .map(|l| sample(&curves, l, stop))
        .collect::<R<Vec<_>>>()?;
    let common = sampled
        .first()
        .and_then(|s| plane_of(s, tolerance))
        .filter(|p| sampled.iter().all(|s| on_plane(p, s, tolerance)));
    if let Some(plane) = common {
        let out = if polygons {
            compat::polygons(list, stop)?
        } else {
            flat(&plane, &sampled.iter().collect::<Vec<_>>(), stop)?
        };
        return Ok((out, 0.));
    }
    let mut out = Vec::new();
    let mut error: f64 = 0.;
    for (ranges, s) in found.into_iter().zip(&sampled) {
        cancelled(stop)?;
        match plane_of(s, tolerance) {
            Some(plane) => out.extend(flat(&plane, &[s], stop)?),
            None => {
                let (face, e) = coons(&curves, ranges, gap, stop)?;
                out.push(face);
                error = error.max(e);
            }
        }
    }
    Ok((out, error))
}
