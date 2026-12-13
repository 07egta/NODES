//! Bounded independent pattern generators. Legacy Loom and fabrication nodes are untouched.
use super::{count, curve};
use crate::engine::{cancelled, finite_point, num};
use crate::model::{DataType, MAX_ITEMS, NodeKind, NodeSpec, Value, i, n};
use std::f64::consts::PI;

const SIDES: usize = 16;
const TILE_COUNTS: [usize; 7] = [10, 20, 50, 130, 340, 890, 2330];

static CRYSTAL: NodeSpec = NodeSpec {
    label: "結晶格子",
    category: "配列",
    description: "単純立方、体心立方、面心立方の格子点。境界の上端を含むか指定できます。",
    keywords: "crystal cubic sc bcc fcc lattice 結晶 単位胞 格子",
    inputs: &[
        i("kind", "格子 (0:SC 1:BCC 2:FCC)", 2., 0., 2.),
        i("nx", "X 胞数", 2., 1., 64.),
        i("ny", "Y 胞数", 2., 1., 64.),
        i("nz", "Z 胞数", 2., 1., 64.),
        n("cell", "単位胞辺長 (mm)", 10., 0.1, 1000., 0.1),
        i("closed", "上端を含む (0/1)", 0., 0., 1.),
    ],
    output: DataType::Point,
};

static PENROSE: NodeSpec = NodeSpec {
    label: "ペンローズ三角形",
    category: "曲線",
    description: "正十角形の内部をロビンソン三角形の置換で分割。シードは回転方向のみを決めます。",
    keywords: "penrose robinson triangle aperiodic quasicrystal 非周期 準結晶 タイル",
    inputs: &[
        n("radius", "外接円半径 (mm)", 30., 0.1, 1000., 0.1),
        i("depth", "置換段数", 3., 0., 6.),
        i("seed", "回転シード", 0., 0., 65535.),
        n("min_edge", "最小辺長 (mm)", 0.1, 0.001, 1000., 0.01),
    ],
    output: DataType::Curve,
};

static PLAIN: NodeSpec = NodeSpec {
    label: "平織り",
    category: "立体",
    description: "直交する糸の上下を交互に配置し、閉じたパイプに変換。糸間隔と最小断面を検査します。",
    keywords: "plain weave textile warp weft weaving 平織り 織物 経糸 緯糸",
    inputs: &[
        i("nx", "経糸本数", 4., 1., 32.),
        i("ny", "緯糸本数", 4., 1., 32.),
        n("pitch", "糸間隔 (mm)", 10., 0.1, 1000., 0.1),
        n("radius", "糸半径 (mm)", 0.5, 0.1, 100., 0.1),
        n("gap", "糸間の最低隙間 (mm)", 0.5, 0.001, 100., 0.01),
        n("min_diameter", "最低断面幅 (mm)", 0.5, 0.001, 200., 0.01),
    ],
    output: DataType::Mesh,
};

pub(super) fn is_kind(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::CrystalGrid | NodeKind::PenroseTriangles | NodeKind::TextilePlainWeave
    )
}

pub(super) fn spec(kind: NodeKind) -> &'static NodeSpec {
    match kind {
        NodeKind::CrystalGrid => &CRYSTAL,
        NodeKind::PenroseTriangles => &PENROSE,
        _ => &PLAIN,
    }
}

fn integer(a: &[&Value], k: usize, max: usize) -> Result<usize, String> {
    let value = num(a, k)?;
    if value < 0. || value > max as f64 || value.fract() != 0. {
        return Err("整数の設定値が範囲外です。".into());
    }
    Ok(value as usize)
}

fn bounded(a: &[&Value], k: usize, lo: f64, hi: f64) -> Result<f64, String> {
    let value = num(a, k)?;
    if !(lo..=hi).contains(&value) {
        return Err("寸法が範囲外です。".into());
    }
    Ok(value)
}

struct Crystal {
    kind: usize,
    cells: [usize; 3],
    side: f64,
    closed: bool,
}

impl Crystal {
    fn parse(a: &[&Value]) -> Result<Self, String> {
        let grid = Self {
            kind: integer(a, 0, 2)?,
            cells: [count(a, 1, 64)?, count(a, 2, 64)?, count(a, 3, 64)?],
            side: bounded(a, 4, 0.1, 1000.)?,
            closed: integer(a, 5, 1)? == 1,
        };
        if grid.size() > MAX_ITEMS {
            return Err("結晶の格子点が多すぎます。".into());
        }
        Ok(grid)
    }

    fn size(&self) -> usize {
        let [x, y, z] = self.cells;
        let [a, b, c] = self.cells.map(|k| k + usize::from(self.closed));
        match self.kind {
            0 => a * b * c,
            1 => a * b * c + x * y * z,
            _ => a * b * c + a * y * z + x * b * z + x * y * c,
        }
    }

    fn generate(&self, stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
        let end = self.cells.map(|k| 2 * k + usize::from(self.closed));
        let mut out = Vec::with_capacity(self.size());
        for z in 0..end[2] {
            for y in 0..end[1] {
                cancelled(stop)?;
                for x in 0..end[0] {
                    let parity = [x % 2, y % 2, z % 2];
                    let include = match self.kind {
                        0 => parity == [0; 3],
                        1 => parity[0] == parity[1] && parity[1] == parity[2],
                        _ => (parity[0] + parity[1] + parity[2]).is_multiple_of(2),
                    };
                    if include {
                        let p = [x, y, z].map(|k| k as f64 * self.side * 0.5);
                        if !finite_point(p) {
                            return Err("結晶の座標が大きすぎます。".into());
                        }
                        out.push(Value::Point(p));
                    }
                }
            }
        }
        Ok(out)
    }
}

type Point = [f64; 3];

#[derive(Clone, Copy)]
struct Tile {
    obtuse: bool,
    p: [Point; 3],
}

struct Penrose {
    radius: f64,
    depth: usize,
    seed: usize,
    min_edge: f64,
}

impl Penrose {
    fn parse(a: &[&Value]) -> Result<Self, String> {
        Ok(Self {
            radius: bounded(a, 0, 0.1, 1000.)?,
            depth: integer(a, 1, 6)?,
            seed: integer(a, 2, 65535)?,
            min_edge: bounded(a, 3, 0.001, 1000.)?,
        })
    }

    fn tiles(&self, stop: &dyn Fn() -> bool) -> Result<Vec<Tile>, String> {
        cancelled(stop)?;
        let phi = (1. + 5_f64.sqrt()) * 0.5;
        let mix = |a: Point, b: Point| std::array::from_fn(|i| a[i] + (b[i] - a[i]) / phi);
        let rotation = (self.seed % 360) as f64 * PI / 180.;
        let outer = |k: i32| {
            let angle = rotation + f64::from(k) * PI / 10.;
            [self.radius * angle.cos(), self.radius * angle.sin(), 0.]
        };
        let mut tiles = Vec::with_capacity(10);
        for j in 0..10 {
            let mut b = outer((2 * j + 19) % 20);
            let mut c = outer(2 * j + 1);
            if j % 2 == 0 {
                std::mem::swap(&mut b, &mut c);
            }
            tiles.push(Tile {
                obtuse: false,
                p: [[0.; 3], b, c],
            });
        }
        for &capacity in TILE_COUNTS.iter().take(self.depth + 1).skip(1) {
            let mut next = Vec::with_capacity(capacity);
            for tile in tiles {
                cancelled(stop)?;
                let [a, b, c] = tile.p;
                if tile.obtuse {
                    let q = mix(b, a);
                    let r = mix(b, c);
                    next.extend([
                        Tile {
                            obtuse: true,
                            p: [r, c, a],
                        },
                        Tile {
                            obtuse: true,
                            p: [q, r, b],
                        },
                        Tile {
                            obtuse: false,
                            p: [r, q, a],
                        },
                    ]);
                } else {
                    let p = mix(a, b);
                    next.extend([
                        Tile {
                            obtuse: false,
                            p: [c, p, b],
                        },
                        Tile {
                            obtuse: true,
                            p: [p, c, a],
                        },
                    ]);
                }
            }
            tiles = next;
        }
        // Explicitly check the generated edge lengths instead of relying on a
        // rounded analytic scale. No partial output when the limit is violated.
        for tile in &tiles {
            cancelled(stop)?;
            for k in 0..3 {
                let [a, b] = [tile.p[k], tile.p[(k + 1) % 3]];
                let distance = (a[0] - b[0]).hypot(a[1] - b[1]);
                if distance < self.min_edge {
                    return Err("タイルの辺が最小寸法より短くなりました。".into());
                }
            }
        }
        Ok(tiles)
    }
}

struct Plain {
    nx: usize,
    ny: usize,
    pitch: f64,
    radius: f64,
    gap: f64,
}

impl Plain {
    fn parse(a: &[&Value]) -> Result<Self, String> {
        let weave = Self {
            nx: count(a, 0, 32)?,
            ny: count(a, 1, 32)?,
            pitch: bounded(a, 2, 0.1, 1000.)?,
            radius: bounded(a, 3, 0.1, 100.)?,
            gap: bounded(a, 4, 0.001, 100.)?,
        };
        let minimum = bounded(a, 5, 0.001, 200.)?;
        // Pipe uses an inscribed regular polygon; use its across-flats width.
        if 2. * weave.radius * (PI / SIDES as f64).cos() < minimum {
            return Err("糸の断面幅が最小寸法を下回ります。".into());
        }
        if weave.clearance_distance() > weave.pitch * 0.25 {
            return Err("糸の間隔が不足しています。半径または隙間を小さくしてください。".into());
        }
        Ok(weave)
    }

    fn clearance_distance(&self) -> f64 {
        2. * self.radius + self.gap
    }

    fn weight(&self) -> usize {
        // Existing open capped Pipe: rows * SIDES + 2 vertices,
        // 2 * rows * SIDES triangles, each worth 3.
        let weight = |crosses| 7 * SIDES * (4 * crosses + 1) + 2;
        self.nx * weight(self.ny) + self.ny * weight(self.nx)
    }

    fn path(
        &self,
        index: usize,
        warp: bool,
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<Point>, String> {
        let crosses = if warp { self.ny } else { self.nx };
        let lift = self.clearance_distance();
        let mut points = Vec::with_capacity(4 * crosses + 1);
        for k in 0..=4 * crosses {
            cancelled(stop)?;
            let s = k as f64 * 0.25 - 0.5;
            let j = s.round().clamp(0., (crosses - 1) as f64) as usize;
            let sign = if (index + j).is_multiple_of(2) == warp {
                1.
            } else {
                -1.
            };
            // A flat plateau extends a quarter pitch on either side of each
            // crossing. At intermediate midpoints the height is zero.
            let z = if s < 0. || s > (crosses - 1) as f64 || (s - j as f64).abs() <= 0.25 {
                sign * lift
            } else {
                0.
            };
            let fixed = index as f64 * self.pitch;
            let along = s * self.pitch;
            points.push(if warp {
                [fixed, along, z]
            } else {
                [along, fixed, z]
            });
        }
        Ok(points)
    }

    fn generate(&self, stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
        let mut out = Vec::with_capacity(self.nx + self.ny);
        for warp in [true, false] {
            let threads = if warp { self.nx } else { self.ny };
            for index in 0..threads {
                cancelled(stop)?;
                let path = curve(self.path(index, warp, stop)?, false)?;
                let args = [
                    &path,
                    &Value::Number(self.radius),
                    &Value::Number(SIDES as f64),
                    &Value::Number(1.),
                ];
                out.extend(crate::nodes_shape::run_item(NodeKind::Pipe, &args, stop)?);
            }
        }
        Ok(out)
    }
}

pub(super) fn estimate(kind: NodeKind, a: &[&Value]) -> Result<(usize, usize), String> {
    match kind {
        NodeKind::CrystalGrid => {
            let count = Crystal::parse(a)?.size();
            Ok((count, count))
        }
        NodeKind::PenroseTriangles => {
            let count = TILE_COUNTS[Penrose::parse(a)?.depth];
            Ok((3 * count, count))
        }
        NodeKind::TextilePlainWeave => {
            let p = Plain::parse(a)?;
            Ok((p.weight(), p.nx + p.ny))
        }
        _ => Err("未対応の生成ノードです。".into()),
    }
}

pub(super) fn run_item(
    kind: NodeKind,
    a: &[&Value],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    match kind {
        NodeKind::CrystalGrid => Crystal::parse(a)?.generate(stop),
        NodeKind::PenroseTriangles => Penrose::parse(a)?
            .tiles(stop)?
            .into_iter()
            .map(|tile| {
                cancelled(stop)?;
                curve(tile.p.to_vec(), true)
            })
            .collect(),
        NodeKind::TextilePlainWeave => Plain::parse(a)?.generate(stop),
        _ => Err("未対応の生成ノードです。".into()),
    }
}
