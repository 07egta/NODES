//! 模様の 2D 線を表す最小の型。単位はすべて mm。

pub type Pt = [f64; 2];

/// ノードグラフから取り出した 1 本の線。
#[derive(Clone, Debug, PartialEq)]
pub struct Polyline {
    pub points: Vec<Pt>,
    pub closed: bool,
}

/// `[最小, 最大]` の範囲。点が無ければ `None`。
pub fn bounds<'a>(points: impl IntoIterator<Item = &'a Pt>) -> Option<[Pt; 2]> {
    let mut points = points.into_iter();
    let first = *points.next()?;
    Some(points.fold([first, first], |[lo, hi], p| {
        [
            [lo[0].min(p[0]), lo[1].min(p[1])],
            [hi[0].max(p[0]), hi[1].max(p[1])],
        ]
    }))
}

pub fn center([lo, hi]: [Pt; 2]) -> Pt {
    [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5]
}

pub fn distance(a: Pt, b: Pt) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// 符号付き面積（反時計回りが正）。
pub fn area(points: &[Pt]) -> f64 {
    let mut sum = 0.;
    for (i, p) in points.iter().enumerate() {
        let q = points[(i + 1) % points.len()];
        sum += p[0] * q[1] - q[0] * p[1];
    }
    sum * 0.5
}

/// `from` を中心に拡大・回転し、`to` へ移す。
pub fn place(lines: &mut [Polyline], from: Pt, to: Pt, scale: f64, degrees: f64) {
    let (s, c) = degrees.to_radians().sin_cos();
    for p in lines.iter_mut().flat_map(|l| &mut l.points) {
        let (x, y) = ((p[0] - from[0]) * scale, (p[1] - from[1]) * scale);
        *p = [to[0] + x * c - y * s, to[1] + x * s + y * c];
    }
}
