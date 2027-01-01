//! 折れ線の輪郭を、少ない直線・円弧・円に直す。押し出したときの面の数を減らすため。

use crate::shape::{Pt, distance};

/// 輪郭の 1 区間。始点は前の区間の終点。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Piece {
    Line {
        to: Pt,
    },
    Arc {
        to: Pt,
        radius: f64,
        large: bool,
        ccw: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Loop {
    Circle { center: Pt, radius: f64 },
    Path { start: Pt, pieces: Vec<Piece> },
}

impl Loop {
    /// 押し出したときの側面の数。
    pub fn edges(&self) -> usize {
        match self {
            Self::Circle { .. } => 1,
            Self::Path { pieces, .. } => pieces.len(),
        }
    }

    /// 囲む面積 (mm²)。円弧のふくらみも数える。
    pub fn area(&self) -> f64 {
        let (start, pieces) = match self {
            Self::Circle { radius, .. } => return std::f64::consts::PI * radius * radius,
            Self::Path { start, pieces } => (*start, pieces),
        };
        let (mut from, mut twice) = (start, 0.);
        for piece in pieces {
            let to = match *piece {
                Piece::Line { to } => to,
                Piece::Arc {
                    to,
                    radius,
                    large,
                    ccw,
                } => {
                    let (_, _, sweep) = sector(from, to, radius, large, ccw);
                    twice += radius * radius * (sweep - sweep.sin());
                    to
                }
            };
            twice += (from[0] - start[0]) * (to[1] - start[1])
                - (from[1] - start[1]) * (to[0] - start[0]);
            from = to;
        }
        (twice * 0.5).abs()
    }

    /// 円弧を粗い折れ線にした輪郭（プレビュー用）。始点は繰り返さない。
    pub fn coarse(&self) -> Vec<Pt> {
        let Self::Path { start, pieces } = self else {
            return Vec::new();
        };
        let mut out = vec![*start];
        let mut from = *start;
        for piece in pieces {
            let to = match *piece {
                Piece::Line { to } => to,
                Piece::Arc {
                    to,
                    radius,
                    large,
                    ccw,
                } => {
                    let (c, a, sweep) = sector(from, to, radius, large, ccw);
                    let steps = (sweep.abs() / STEP).ceil().max(1.) as usize;
                    out.extend((1..steps).map(|k| {
                        let t = a + sweep * k as f64 / steps as f64;
                        [c[0] + radius * t.cos(), c[1] + radius * t.sin()]
                    }));
                    to
                }
            };
            out.push(to);
            from = to;
        }
        out.pop();
        out
    }
}

/// プレビューの円弧の刻み (20 度)。
const STEP: f64 = std::f64::consts::PI / 9.;

/// 円弧の中心、始まりの角度、符号付きの開き。
fn sector(a: Pt, b: Pt, r: f64, large: bool, ccw: bool) -> (Pt, f64, f64) {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let chord = dx.hypot(dy).max(1e-12);
    let rise = (r * r - chord * chord * 0.25).max(0.).sqrt();
    // 中心は、短い反時計回りの円弧なら弦の左側にある。
    let side = if large == ccw { -rise } else { rise };
    let c = [
        (a[0] + b[0]) * 0.5 - dy / chord * side,
        (a[1] + b[1]) * 0.5 + dx / chord * side,
    ];
    let angle = |p: Pt| (p[1] - c[1]).atan2(p[0] - c[0]);
    let turn = (angle(b) - angle(a)).rem_euclid(std::f64::consts::TAU);
    (
        c,
        angle(a),
        if ccw {
            turn
        } else {
            turn - std::f64::consts::TAU
        },
    )
}

/// これより大きく曲がる点は角として残す（正 24 角形より粗い折れ線は円にしない）。
const CORNER: f64 = 13.0;
/// 直線・円弧からのずれの許容 (mm)。
const LINE: f64 = 3e-4;
const ARC: f64 = 2e-3;

/// `a → b → c` の曲がり角（度、左が正）。
fn turn(a: Pt, b: Pt, c: Pt) -> f64 {
    let (u, v) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
    (u[0] * v[1] - u[1] * v[0])
        .atan2(u[0] * v[0] + u[1] * v[1])
        .to_degrees()
}

/// 3 点を通る円の中心と半径。
fn circle(a: Pt, b: Pt, c: Pt) -> Option<(Pt, f64)> {
    let (bx, by, cx, cy) = (b[0] - a[0], b[1] - a[1], c[0] - a[0], c[1] - a[1]);
    let d = 2. * (bx * cy - by * cx);
    let (b2, c2) = (bx * bx + by * by, cx * cx + cy * cy);
    if d.abs() < 1e-12 * (b2 + c2) {
        return None;
    }
    let o = [(cy * b2 - by * c2) / d, (bx * c2 - cx * b2) / d];
    let r = o[0].hypot(o[1]);
    (r.is_finite() && r < 1e5).then_some(([a[0] + o[0], a[1] + o[1]], r))
}

/// 折れ線の弦が半径 `r` の円から離れる量に、余裕を足した許容差。
/// 1 本だけ長い線は円弧の弦ではなく直線なので、2 番目に長い弦で頭打ちにする。
fn allowance(run: &[Pt], r: f64) -> f64 {
    let (mut first, mut second) = (0f64, 0f64);
    for w in run.windows(2) {
        let chord = distance(w[0], w[1]);
        if chord > first {
            (first, second) = (chord, first);
        } else {
            second = second.max(chord);
        }
    }
    let chord = first.min(1.5 * second);
    ARC + 1.3 * chord * chord / (8. * r)
}

pub fn fit(points: &[Pt]) -> Loop {
    let n = points.len();
    if let Some(circle) = whole_circle(points) {
        return circle;
    }
    // 角があれば角から始め、円弧が始点で 2 つに割れないようにする。
    let first = (0..n)
        .find(|i| turn(points[(i + n - 1) % n], points[*i], points[(i + 1) % n]).abs() > CORNER)
        .unwrap_or(0);
    let ring: Vec<Pt> = (0..=n).map(|i| points[(first + i) % n]).collect();
    let mut pieces = Vec::new();
    let mut at = 0;
    while at < n {
        let (end, piece) = longest(&ring, at);
        pieces.push(piece);
        at = end;
    }
    Loop::Path {
        start: ring[0],
        pieces,
    }
}

fn whole_circle(points: &[Pt]) -> Option<Loop> {
    let n = points.len();
    if n < 24 {
        return None;
    }
    let (c, r) = circle(points[0], points[n / 3], points[2 * n / 3])?;
    let ring: Vec<Pt> = points.iter().chain(&points[..1]).copied().collect();
    let side = turn(points[n - 1], points[0], points[1]).signum();
    let smooth = (0..n).all(|i| {
        let t = turn(points[(i + n - 1) % n], points[i], points[(i + 1) % n]) * side;
        t > 0. && t < CORNER
    });
    let close = points.iter().all(|p| (distance(*p, c) - r).abs() < ARC);
    (smooth && close && allowance(&ring, r) < 0.02 * r + ARC).then(|| {
        // 3 点より全点の平均の方が、丸めの影響を受けにくい。
        let k = n as f64;
        let center = [
            points.iter().map(|p| p[0]).sum::<f64>() / k,
            points.iter().map(|p| p[1]).sum::<f64>() / k,
        ];
        let center = if distance(center, c) < ARC { center } else { c };
        let radius = points.iter().map(|p| distance(*p, center)).sum::<f64>() / k;
        Loop::Circle { center, radius }
    })
}

/// `at` から始まる、いちばん長い直線または円弧。
fn longest(ring: &[Pt], at: usize) -> (usize, Piece) {
    let line = reach(ring, at, |run| {
        let (a, b) = (run[0], run[run.len() - 1]);
        let length = distance(a, b);
        length > 0.
            && run.iter().all(|p| {
                let cross = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
                (cross / length).abs() <= LINE
            })
    });
    let arc = reach(ring, at, |run| run.len() < 4 || arc(run).is_some());
    if arc >= at + 3
        && arc > line
        && let Some(piece) = arc_piece(&ring[at..=arc])
    {
        return (arc, piece);
    }
    (line, Piece::Line { to: ring[line] })
}

/// 角をまたがず、`good` が続く最後の点。短い所で外れてもすぐ止める。
fn reach(ring: &[Pt], at: usize, good: impl Fn(&[Pt]) -> bool) -> usize {
    let mut end = at + 1;
    while end + 1 < ring.len()
        && turn(ring[end - 1], ring[end], ring[end + 1]).abs() <= CORNER
        && good(&ring[at..=end + 1])
    {
        end += 1;
    }
    end
}

/// 点の並びに合う円弧の円。両端は必ず通る。
fn arc(run: &[Pt]) -> Option<(Pt, f64)> {
    let last = run.len() - 1;
    let (c, r) = circle(run[0], run[last / 2], run[last])?;
    let limit = allowance(run, r);
    let side = turn(run[0], run[1], run[2]).signum();
    let same = run.windows(3).all(|w| turn(w[0], w[1], w[2]) * side > 0.);
    let sweep: f64 = run
        .windows(2)
        .map(|w| 2. * (distance(w[0], w[1]) / (2. * r)).min(1.).asin())
        .sum();
    (same
        && limit < 0.02 * r + ARC
        && sweep < 1.9 * std::f64::consts::PI
        && run.iter().all(|p| (distance(*p, c) - r).abs() <= limit))
    .then_some((c, r))
}

fn arc_piece(run: &[Pt]) -> Option<Piece> {
    let (c, radius) = arc(run)?;
    let (a, m, b) = (run[0], run[(run.len() - 1) / 2], run[run.len() - 1]);
    let ccw = turn(a, m, b) > 0.;
    // 弦のどちら側に中心があるかで、半周より長いかが決まる。
    let side = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    Some(Piece::Arc {
        to: b,
        radius,
        large: (side > 0.) != ccw,
        ccw,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn round(n: usize, r: f64) -> Vec<Pt> {
        (0..n)
            .map(|k| TAU * k as f64 / n as f64)
            .map(|t| [3. + r * t.cos(), -2. + r * t.sin()])
            .collect()
    }

    #[test]
    fn a_fine_polygon_is_a_circle_and_a_hexagon_stays_a_hexagon() {
        let Loop::Circle { center, radius } = fit(&round(64, 5.)) else {
            panic!("64 角形は円になる");
        };
        assert!(distance(center, [3., -2.]) < 1e-9 && (radius - 5.).abs() < 1e-9);
        for n in [3, 6, 12, 20] {
            let Loop::Path { pieces, .. } = fit(&round(n, 5.)) else {
                panic!("{n} 角形は円にしない");
            };
            assert_eq!(pieces.len(), n);
            assert!(pieces.iter().all(|p| matches!(p, Piece::Line { .. })));
        }
    }

    #[test]
    fn a_slot_is_two_lines_and_two_arcs() {
        let mut points: Vec<Pt> = (0..=24)
            .map(|k| -TAU / 4. + TAU / 2. * k as f64 / 24.)
            .map(|t| [10. + 2. * t.cos(), 2. * t.sin()])
            .collect();
        points.extend(points.clone().iter().map(|p| [-p[0], -p[1]]));
        let slot = fit(&points);
        assert!((slot.area() - (80. + TAU * 2.)).abs() < 1e-6);
        let Loop::Path { start, pieces } = slot else {
            panic!("長穴は円ではない");
        };
        let arcs = pieces
            .iter()
            .filter(|p| matches!(p, Piece::Arc { .. }))
            .count();
        assert!(arcs >= 2 && pieces.len() <= 5, "{pieces:?}");
        for piece in &pieces {
            if let Piece::Arc { radius, ccw, .. } = piece {
                assert!((radius - 2.).abs() < 1e-6 && *ccw, "{pieces:?}");
            }
        }
        let (Piece::Line { to } | Piece::Arc { to, .. }) = pieces[pieces.len() - 1];
        assert_eq!(to, start);
    }

    #[test]
    fn a_large_arc_with_a_chord_keeps_its_long_way_round() {
        // 3/4 円と弦。
        let points: Vec<Pt> = (0..=48)
            .map(|k| TAU * 0.75 * k as f64 / 48.)
            .map(|t| [4. * t.cos(), 4. * t.sin()])
            .collect();
        let Loop::Path { pieces, .. } = fit(&points) else {
            panic!("弦があるので円ではない");
        };
        assert_eq!(pieces.len(), 2, "{pieces:?}");
        assert!(pieces.iter().any(|p| matches!(
            p,
            Piece::Arc {
                large: true,
                ccw: true,
                ..
            }
        )));
    }

    #[test]
    fn a_coarse_outline_stays_on_the_arcs() {
        let mut points: Vec<Pt> = (0..=48)
            .map(|k| TAU * 0.75 * k as f64 / 48.)
            .map(|t| [1. + 4. * t.cos(), 4. * t.sin()])
            .collect();
        for _ in 0..2 {
            let coarse = fit(&points).coarse();
            assert!((13..=16).contains(&coarse.len()), "{}", coarse.len());
            assert!(
                coarse
                    .iter()
                    .all(|p| (distance(*p, [1., 0.]) - 4.).abs() < 1e-6),
                "{coarse:?}"
            );
            points.reverse();
        }
    }
}
