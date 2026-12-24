//! 同梱の模様。どれも NODES3D で開ける `.morph` で、寸法に合わせて数値だけを差し替える。

use crate::{
    graph::{self, Drawing},
    shape::{Polyline, Pt},
};
use nodes::model::NodeKind;
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern {
    Hexagon,
    Triangle,
    Voronoi,
    Penrose,
    Asanoha,
    Shippo,
    Truchet,
    Sunflower,
    Radial,
    Gradient,
}

/// 線の扱い。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// 線を太らせて残し、囲まれたますを模様にする。
    Lines,
    /// 閉じた線の内側をそのまま模様にする。
    Shapes,
}

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub pattern: Pattern,
    /// ますの大きさ・間隔。
    pub size: f64,
    /// 丸の直径（大きさが変わる模様では一番大きい丸）。
    pub dot: f64,
    /// 「大小の丸」の一番小さい丸の直径。
    pub dot_min: f64,
    pub seed: u32,
}

/// 隣り合う丸の間に残す最小の幅 (mm)。
pub const DOT_GAP: f64 = 0.4;
/// 「円」ノードで作れるいちばん小さい直径 (mm)。
const SMALLEST: f64 = 0.2;

/// ノードの数値の差し替え: ノード番号・項目名・値。
type Change = (u64, &'static str, f64);

impl Pattern {
    pub const ALL: [(&'static str, Self); 10] = [
        ("hexagon", Self::Hexagon),
        ("triangle", Self::Triangle),
        ("voronoi", Self::Voronoi),
        ("penrose", Self::Penrose),
        ("asanoha", Self::Asanoha),
        ("shippo", Self::Shippo),
        ("truchet", Self::Truchet),
        ("sunflower", Self::Sunflower),
        ("radial", Self::Radial),
        ("gradient", Self::Gradient),
    ];

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.iter().find(|(name, _)| *name == id).map(|p| p.1)
    }

    pub fn role(self) -> Role {
        match self {
            Self::Sunflower | Self::Radial | Self::Gradient => Role::Shapes,
            _ => Role::Lines,
        }
    }

    pub fn source(self) -> &'static str {
        match self {
            Self::Hexagon => include_str!("../presets/hexagon.morph"),
            Self::Triangle => include_str!("../presets/triangle.morph"),
            Self::Voronoi => include_str!("../presets/voronoi.morph"),
            Self::Penrose => include_str!("../presets/penrose.morph"),
            Self::Asanoha => include_str!("../presets/asanoha.morph"),
            Self::Shippo => include_str!("../presets/shippo.morph"),
            Self::Truchet => include_str!("../presets/truchet.morph"),
            Self::Sunflower => include_str!("../presets/sunflower.morph"),
            Self::Radial => include_str!("../presets/radial.morph"),
            Self::Gradient => include_str!("../presets/gradient.morph"),
        }
    }
}

/// 中心の両側に必要な数。1 つ余分に取り、端まで必ず覆う。
fn half(length: f64, step: f64) -> f64 {
    (length * 0.5 / step).ceil() + 1.
}

/// 幅 `w`・高さ `h` を覆う数値と、模様の中心。ノードの上限を超えるときは `None`。
fn plan(s: &Settings, w: f64, h: f64) -> Option<(Vec<Change>, Pt)> {
    let size = s.size;
    let seed = f64::from(s.seed);
    let radius = w.hypot(h) * 0.5;
    let row = size * 3f64.sqrt() * 0.5;
    let within = |values: &[f64], limit: f64| values.iter().all(|v| *v <= limit);
    match s.pattern {
        Pattern::Hexagon => {
            let r = size / 3f64.sqrt();
            let (m, n) = (half(w, size), half(h, 1.5 * r));
            let (nx, ny) = (2. * m + 1., 2. * n + 1.);
            let shift = if n % 2. == 0. { 0. } else { 0.5 };
            within(&[nx, ny], 64.).then(|| {
                (
                    vec![(0, "nx", nx), (0, "ny", ny), (0, "size", r)],
                    [(m + shift) * size, n * 1.5 * r],
                )
            })
        }
        Pattern::Triangle | Pattern::Asanoha => {
            // 斜めの格子なので、上の行ほど右へずれる分も数える。
            let n = half(h, row);
            let column = (0.5 * n + w * 0.5 / size).ceil() + 1.;
            let (nx, ny) = ((column + 0.5 * n + w * 0.5 / size).ceil() + 1., 2. * n);
            within(&[nx, ny], 32.).then(|| {
                (
                    vec![(0, "nx", nx), (0, "ny", ny), (0, "size", size)],
                    [(column + 0.5 * n) * size, n * row],
                )
            })
        }
        Pattern::Shippo => {
            let (m, n) = (half(w, size), half(h, size));
            let (nx, ny) = (2. * m + 1., 2. * n + 1.);
            within(&[nx, ny], 32.).then(|| {
                (
                    vec![(0, "nx", nx), (0, "ny", ny), (0, "size", size)],
                    [m * size, n * size],
                )
            })
        }
        Pattern::Truchet => {
            let (m, n) = (half(w, size), half(h, size));
            within(&[2. * m, 2. * n], 64.).then(|| {
                (
                    vec![
                        (0, "nx", 2. * m),
                        (0, "ny", 2. * n),
                        (0, "size", size),
                        (0, "seed", seed),
                    ],
                    [m * size, n * size],
                )
            })
        }
        Pattern::Voronoi => {
            // 端のますが切り口にそろわないよう、少し広い範囲で作る。
            let (w, h) = (w + size, h + size);
            let count = (w * h / (size * size)).round().max(3.);
            within(&[count], 240.).then(|| {
                (
                    vec![
                        (0, "width", w),
                        (0, "height", h),
                        (0, "distance", size * 0.8),
                        (0, "count", count),
                        (0, "seed", seed),
                        (1, "x", -w * 0.5),
                        (1, "y", -h * 0.5),
                        (2, "width", w),
                        (2, "height", h),
                    ],
                    [0., 0.],
                )
            })
        }
        Pattern::Penrose => {
            let golden = (1. + 5f64.sqrt()) * 0.5;
            // 正十角形の内接円が範囲を覆う、いちばん浅い段数。
            let need = radius / (PI / 10.).cos();
            let depth = (0..=6).find(|d| size * golden.powi(*d) >= need)?;
            let outer = size * golden.powi(depth);
            within(&[outer], 1000.).then(|| {
                (
                    vec![
                        (0, "radius", outer),
                        (0, "depth", f64::from(depth)),
                        (0, "seed", seed),
                    ],
                    [0., 0.],
                )
            })
        }
        Pattern::Sunflower => {
            // 1 点あたりの面積が size² になる係数。
            let spacing = size / PI.sqrt();
            let count = ((radius + size) / spacing).powi(2).ceil();
            within(&[count], 2000.).then(|| {
                (
                    vec![
                        (0, "count", count),
                        (0, "spacing", spacing),
                        (1, "radius", s.dot * 0.5),
                    ],
                    [0., 0.],
                )
            })
        }
        Pattern::Radial => {
            let rings = (radius / size).ceil().max(1.);
            let outer = rings * size;
            // 半径は中心からの距離に比例させる。どの輪でも隣の丸と `DOT_GAP` 以上離れる本数にする。
            let room = |k: f64| {
                TAU * k * size / (SMALLEST + (s.dot - SMALLEST) * k / rings + 2. * DOT_GAP)
            };
            let spokes = room(1.)
                .min(room(rings))
                .min(TAU * outer / size)
                .floor()
                .max(3.);
            within(&[rings * spokes], 4000.).then(|| {
                (
                    vec![
                        (0, "rings", rings),
                        (0, "spokes", spokes),
                        (0, "step", size),
                        (3, "target_min", SMALLEST * 0.5),
                        (3, "target_max", s.dot * 0.5),
                        (3, "source_max", outer),
                    ],
                    [0., 0.],
                )
            })
        }
        Pattern::Gradient => {
            let (m, n) = (half(w, size), half(h, row));
            let (nx, ny) = (2. * m + 1., 2. * n + 1.);
            let shift = if n % 2. == 0. { 0. } else { 0.5 };
            let center = [(m + shift) * size, n * row];
            within(&[nx * ny], 4000.).then(|| {
                (
                    vec![
                        (0, "nx", nx),
                        (0, "ny", ny),
                        (0, "size", size),
                        (1, "x", center[0]),
                        (1, "y", center[1]),
                        (3, "target_min", s.dot * 0.5),
                        (3, "target_max", s.dot_min * 0.5),
                        (3, "source_max", radius),
                    ],
                    center,
                )
            })
        }
    }
}

/// 模様が細かすぎて作れないとき、作れるようになる大きさ。
fn smallest_size(s: &Settings, w: f64, h: f64) -> f64 {
    let mut next = *s;
    while next.size < 1e4 {
        next.size *= 1.02;
        if plan(&next, w, h).is_some() {
            break;
        }
    }
    (next.size * 10.).ceil() / 10.
}

/// 幅 `w`・高さ `h` を覆う模様を計算する。戻り値の点は模様の中心の座標。
pub fn draw(
    s: &Settings,
    w: f64,
    h: f64,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<(Drawing, Pt), String> {
    let Some((changes, center)) = plan(s, w, h) else {
        return Err(format!(
            "模様が細かすぎます。大きさを {} mm 以上にしてください。",
            smallest_size(s, w, h)
        ));
    };
    let mut graph = graph::read(s.pattern.source().as_bytes())?;
    for (id, key, value) in changes {
        let node = graph.nodes.iter_mut().find(|n| n.id == id);
        let param = node.and_then(|n| n.params.get_mut(key));
        *param.ok_or_else(|| format!("同梱の模様に「{key}」がありません。"))? = value;
    }
    debug_assert!(graph.nodes.iter().any(|n| n.kind == NodeKind::Output));
    let mut drawing = graph::evaluate(&graph, cancel)?;
    let reach = w.hypot(h) * 0.5 + s.size;
    drawing.lines.retain(|l| near(l, center, reach));
    Ok((drawing, center))
}

/// 範囲から離れた線は後の計算に要らない。
fn near(line: &Polyline, center: Pt, reach: f64) -> bool {
    crate::shape::bounds(&line.points).is_some_and(|[lo, hi]| {
        (0..2).all(|i| hi[i] >= center[i] - reach && lo[i] <= center[i] + reach)
    })
}
