//! Native item adapters for the simulation references. Inputs are numeric
//! parameters so the existing matching, serialization and preflight apply.
use super::{curve, point};
use crate::engine::{cancelled, num};
use crate::model::{DataType as D, NodeKind as K, NodeSpec, Value, i, n};
use crate::physics::simulation::{self as sim, Boundary, Grid, particles as p};

const SEED: crate::model::InputSpec = i("seed", "シード", 1., 0., 1_000_000.);
const BOUNDARY: crate::model::InputSpec = i("boundary", "境界 (0周期/1反射/2固定0)", 0., 0., 2.);
const SPACING: crate::model::InputSpec = n("spacing", "点間隔", 1., 0.01, 100., 0.1);
// Appended optional input: old projects without this parameter evaluate in 2D.
const DEPTH: crate::model::InputSpec = i("depth", "Z格子（1=2D）", 1., 1., 16.);

macro_rules! spec {
    ($cat:literal, $label:literal, $description:literal, $keywords:literal, $out:ident, [$($input:expr),* $(,)?]) => {{
        static SPEC: NodeSpec = NodeSpec {
            label: $label,
            category: $cat,
            description: $description,
            keywords: $keywords,
            inputs: &[$($input),*],
            output: D::$out,
        };
        &SPEC
    }};
}

pub(super) fn spec(kind: K) -> Option<&'static NodeSpec> {
    Some(match kind {
        K::SimGrayScottField => spec!(
            "生成デザイン",
            "反応拡散の濃度場",
            "Gray-Scott のB濃度。x→y→z順の数値列。単位格子、陽解法、時間刻みと境界を指定します。旧点群ノードとは異なりクリップしません。",
            "gray scott reaction diffusion concentration field 濃度場 反応拡散",
            Number,
            [
                i("side", "XY格子", 24., 4., 32.),
                i("depth", "Z格子", 1., 1., 16.),
                i("steps", "反復", 100., 0., 500.),
                n("dt", "時間刻み", 0.1, 0.0001, 0.25, 0.01),
                n("feed", "供給F", 0.035, 0., 0.09, 0.001),
                n("kill", "除去K", 0.06, 0., 0.09, 0.001),
                BOUNDARY,
                SEED
            ]
        ),
        K::SimLife3d => spec!(
            "生成デザイン",
            "3Dセルオートマトン",
            "26近傍の同期更新。ルールは近傍数kの許可を2^kで表すビット和（例 B5=32, S4/5=48）。生存セルを点で出力。",
            "3d life cellular automaton voxel セルオートマトン 細胞",
            Point,
            [
                i("side", "一辺のセル数", 12., 3., 24.),
                SPACING,
                n("density", "初期密度", 0.15, 0., 1., 0.01),
                i("steps", "反復", 10., 0., 200.),
                i("birth", "誕生ビット和", 32., 0., 134_217_727.),
                i("survive", "生存ビット和", 48., 0., 134_217_727.),
                BOUNDARY,
                SEED
            ]
        ),
        K::SimPhysarumPoints => spec!(
            "生成デザイン",
            "Physarum 粘菌模様（近似）",
            "2D/3D方向センサー、拡散・蒸発・堆積。拡散率上限は2Dで1/4、3Dで1/6。生物学的予測ではなく、閾値以上の点を出力。",
            "physarum slime mold trail agents 粘菌 生成 生物",
            Point,
            [
                i("side", "格子の一辺", 48., 4., 128.),
                SPACING,
                i("agents", "エージェント", 300., 1., 4096.),
                i("steps", "反復", 100., 0., 1000.),
                n("diffusion", "拡散率", 0.15, 0., 0.25, 0.01),
                n("evaporation", "蒸発率", 0.05, 0., 1., 0.01),
                n("deposit", "堆積量", 1., 0., 10., 0.1),
                n("threshold", "濃度閾値", 0.2, 0., 100., 0.01),
                BOUNDARY,
                SEED,
                DEPTH
            ]
        ),
        K::SimPhysarumField => {
            static SPEC: NodeSpec = NodeSpec {
                label: "Physarum 軌跡濃度（近似）",
                category: "生成デザイン",
                description: "2D/3D粘菌風軌跡の最終濃度をx→y→z順の数値列で出力。拡散率上限は2Dで1/4、3Dで1/6。点間隔・閾値は濃度列に影響しません。",
                keywords: "physarum trail concentration 粘菌 濃度",
                inputs: &[
                    i("side", "格子の一辺", 48., 4., 128.),
                    SPACING,
                    i("agents", "エージェント", 300., 1., 4096.),
                    i("steps", "反復", 100., 0., 1000.),
                    n("diffusion", "拡散率", 0.15, 0., 0.25, 0.01),
                    n("evaporation", "蒸発率", 0.05, 0., 1., 0.01),
                    n("deposit", "堆積量", 1., 0., 10., 0.1),
                    n("threshold", "濃度閾値（未使用）", 0.2, 0., 100., 0.01),
                    BOUNDARY,
                    SEED,
                    DEPTH,
                ],
                output: D::Number,
            };
            &SPEC
        }
        K::SimMyceliumNetwork => spec!(
            "生成デザイン",
            "菌糸風分岐ネットワーク",
            "2D/3D格子成長の親子履歴を線分にします。中央1セルから成長する造形近似。菌糸の生理モデルではありません。周期境界は非対応。",
            "mycelium branching growth hyphae 菌糸 分岐 成長",
            Curve,
            [
                i("side", "格子の一辺", 48., 3., 128.),
                SPACING,
                i("steps", "反復", 80., 0., 1000.),
                n("probability", "分裂確率", 0.7, 0., 1., 0.01),
                i("population", "細胞数上限", 1000., 1., 16_384.),
                n("gradient", "栄養勾配", 0.5, 0., 1., 0.01),
                i("boundary", "境界 (1反射/2固定0)", 2., 1., 2.),
                SEED,
                DEPTH
            ]
        ),
        K::SimCellDivision => spec!(
            "生成デザイン",
            "細胞分裂・栄養勾配",
            "2D/3D中央の1セルから同期分裂し、X方向の固定栄養勾配と空きセル競合を適用。生物学的予測ではありません。",
            "cell division growth nutrient lattice 細胞分裂 栄養 成長",
            Point,
            [
                i("side", "格子の一辺", 48., 3., 128.),
                SPACING,
                i("steps", "反復", 80., 0., 1000.),
                n("probability", "分裂確率", 0.7, 0., 1., 0.01),
                i("population", "細胞数上限", 1000., 1., 16_384.),
                n("gradient", "栄養勾配", 0.5, 0., 1., 0.01),
                BOUNDARY,
                SEED,
                DEPTH
            ]
        ),
        K::SimBallistic => spec!(
            "物理",
            "粒子軌跡（一定加速度）",
            "原点から一定初速度・一定Z加速度の解析軌跡。t=0を含む点列。衝突なし。単位を統一してください。",
            "particle ballistic gravity free fall 粒子 自由落下 軌跡",
            Point,
            [
                n("vx", "初速X", 1., -1000., 1000., 0.1),
                n("vz", "初速Z", 5., -1000., 1000., 0.1),
                n("az", "加速度Z", -9.81, -1000., 1000., 0.01),
                n("dt", "時間刻み", 0.02, 0.0001, 1., 0.01),
                i("steps", "反復", 100., 0., 4000.)
            ]
        ),
        K::SimMagneticTrajectory => spec!(
            "物理",
            "一様磁場の荷電粒子",
            "一定Z磁場、電場なしの解析軌跡。q/mの符号を反転すると回転方向が反転。相対論効果・境界なし。",
            "magnetic field lorentz charged particle 磁場 ローレンツ 荷電粒子",
            Point,
            [
                n("vx", "初速X", 1., -1000., 1000., 0.1),
                n("vz", "初速Z", 0.2, -1000., 1000., 0.1),
                n("bz", "磁場Z", 1., -1000., 1000., 0.1),
                n("qm", "電荷/質量", 1., -1000., 1000., 0.1),
                n("dt", "時間刻み", 0.05, 0.0001, 1., 0.01),
                i("steps", "反復", 200., 0., 4000.)
            ]
        ),
        K::SimFlock => spec!(
            "物理",
            "群体 Boids（周期箱）",
            "決定的3D群体。近傍の整列・凝集・分離、周期境界、速度上限を適用。動物行動の物理的予測ではありません。",
            "boids flock spatial hash particle 群体 群れ 粒子",
            Point,
            [
                i("count", "粒子数", 256., 1., 4096.),
                n("side", "箱の一辺", 50., 0.1, 1000., 0.1),
                n("radius", "近傍半径", 5., 0.001, 500., 0.1),
                n("speed", "速度上限", 2., 0.001, 100., 0.1),
                n("dt", "時間刻み", 0.05, 0.001, 1., 0.01),
                i("steps", "反復", 100., 0., 1000.),
                n("alignment", "整列", 1., 0., 100., 0.1),
                n("cohesion", "凝集", 0.1, 0., 100., 0.1),
                n("separation", "分離", 2., 0., 100., 0.1),
                SEED
            ]
        ),
        K::SimSphParticles | K::SimSphDensity | K::SimSphPressure | K::SimSphVelocity => {
            const INPUTS: &[crate::model::InputSpec] = &[
                i("side_count", "初期正方格子の一辺", 8., 1., 16.),
                n("side", "箱の一辺", 20., 0.1, 1000., 0.1),
                n("h", "平滑化半径", 2., 0.001, 100., 0.1),
                n("mass", "粒子質量", 1., 0.001, 100., 0.1),
                n("rho0", "基準密度", 0.5, 0.001, 100., 0.01),
                n("sound", "人工音速", 5., 0.001, 100., 0.1),
                n("viscosity", "動粘性", 0.1, 0., 10., 0.01),
                n("gravity", "Y加速度", -1., -100., 100., 0.1),
                n("dt", "時間刻み", 0.01, 0.00001, 0.1, 0.001),
                i("steps", "反復", 50., 0., 200.),
                i("boundary", "境界 (0周期/1反射)", 1., 0., 1.),
            ];
            static POSITION: NodeSpec = NodeSpec {
                label: "2D SPH 流体粒子（近似）",
                category: "物理",
                description: "弱圧縮性等質量SPH。初期格子から反射/周期境界内を積分。CFD精度や非圧縮性は保証しません。",
                keywords: "sph fluid particles 流体 粒子 圧力",
                inputs: INPUTS,
                output: D::Point,
            };
            static DENSITY: NodeSpec = NodeSpec {
                label: "2D SPH 密度（近似）",
                category: "物理",
                description: "同じ設定のSPH粒子と対応する最終密度列。境界近傍は補正なし。",
                keywords: "sph fluid density 流体 密度",
                inputs: INPUTS,
                output: D::Number,
            };
            static PRESSURE: NodeSpec = NodeSpec {
                label: "2D SPH 圧力（近似）",
                category: "物理",
                description: "同じ設定のSPH粒子と対応する最終圧力列。人工音速の状態方程式を使用。",
                keywords: "sph fluid pressure 流体 圧力",
                inputs: INPUTS,
                output: D::Number,
            };
            static VELOCITY: NodeSpec = NodeSpec {
                label: "2D SPH 速度（近似）",
                category: "物理",
                description: "同じ設定のSPH粒子と対応する最終速度列。既存点型をベクトルとして使用。",
                keywords: "sph fluid velocity 流体 速度 ベクトル",
                inputs: INPUTS,
                output: D::Point,
            };
            match kind {
                K::SimSphVelocity => &VELOCITY,
                K::SimSphParticles => &POSITION,
                K::SimSphDensity => &DENSITY,
                _ => &PRESSURE,
            }
        }
        _ => return None,
    })
}

fn int(a: &[&Value], k: usize) -> Result<usize, String> {
    Ok(num(a, k)? as usize)
}

fn boundary(a: &[&Value], k: usize) -> Result<Boundary, String> {
    Ok(match int(a, k)? {
        0 => Boundary::Periodic,
        1 => Boundary::Reflect,
        _ => Boundary::FixedZero,
    })
}

pub(super) fn estimate(kind: K, a: &[&Value]) -> Result<(usize, usize), String> {
    let count = match kind {
        K::SimGrayScottField => int(a, 0)?.pow(2) * int(a, 1)?,
        K::SimLife3d => int(a, 0)?.pow(3),
        K::SimPhysarumPoints | K::SimPhysarumField => int(a, 0)?.pow(2) * int(a, 10)?,
        K::SimCellDivision => int(a, 4)?.min(int(a, 0)?.pow(2) * int(a, 8)?),
        K::SimMyceliumNetwork => {
            let count = int(a, 4)?
                .min(int(a, 0)?.pow(2) * int(a, 8)?)
                .saturating_sub(1);
            return Ok((2 * count, count));
        }
        K::SimBallistic => int(a, 4)? + 1,
        K::SimMagneticTrajectory => int(a, 5)? + 1,
        K::SimFlock => int(a, 0)?,
        K::SimSphParticles | K::SimSphDensity | K::SimSphPressure | K::SimSphVelocity => {
            int(a, 0)?.pow(2)
        }
        _ => return Err("未対応のシミュレーションです。".into()),
    };
    Ok((count, count))
}

fn points(
    grid: Grid,
    selected: impl Iterator<Item = bool>,
    spacing: f64,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    for (j, alive) in selected.enumerate() {
        if j % 128 == 0 {
            cancelled(cancel)?;
        }
        if alive {
            out.push(point(grid.coordinates(j).map(|x| x as f64 * spacing))?);
        }
    }
    cancelled(cancel)?;
    Ok(out)
}

pub(super) fn run(kind: K, a: &[&Value], cancel: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    let f = |k| num(a, k);
    let u = |k| int(a, k);
    match kind {
        K::SimGrayScottField => {
            let side = u(0)?;
            let depth = u(1)?;
            let grid = Grid::new([side, side, depth])?;
            let mut rng = sim::Random(u(7)? as u64);
            let mut ia = vec![1.; grid.len()];
            let mut ib = vec![0.; grid.len()];
            for j in 0..grid.len() {
                if j % 128 == 0 {
                    cancelled(cancel)?;
                }
                let [x, y, z] = grid.coordinates(j);
                if x.abs_diff(side / 2) <= side / 8
                    && y.abs_diff(side / 2) <= side / 8
                    && z.abs_diff(depth / 2) <= depth / 8
                {
                    let b = 0.2 + 0.1 * rng.unit();
                    ia[j] = 1. - b;
                    ib[j] = b;
                }
            }
            let (_, b) = sim::gray_scott(
                grid,
                &ia,
                &ib,
                sim::GrayScott {
                    diffusion_a: 0.16,
                    diffusion_b: 0.08,
                    feed: f(4)?,
                    kill: f(5)?,
                    dt: f(3)?,
                    steps: u(2)?,
                    boundary: boundary(a, 6)?,
                },
                cancel,
            )?;
            Ok(b.into_iter().map(Value::Number).collect())
        }
        K::SimLife3d => {
            let grid = Grid::new([u(0)?; 3])?;
            let initial = sim::seeded_cells(grid, f(2)?, u(7)? as u64, cancel)?;
            let cells = sim::automaton(
                grid,
                &initial,
                u(4)? as u32,
                u(5)? as u32,
                boundary(a, 6)?,
                u(3)?,
                cancel,
            )?;
            points(grid, cells.into_iter().map(|v| v != 0), f(1)?, cancel)
        }
        K::SimPhysarumPoints | K::SimPhysarumField => {
            let grid = Grid::new([u(0)?, u(0)?, u(10)?])?;
            let trail = sim::physarum(
                grid,
                &vec![0.; grid.len()],
                sim::Physarum {
                    agents: u(2)?,
                    steps: u(3)?,
                    seed: u(9)? as u64,
                    diffusion: f(4)?,
                    evaporation: f(5)?,
                    deposit: f(6)?,
                    boundary: boundary(a, 8)?,
                },
                cancel,
            )?;
            if kind == K::SimPhysarumField {
                return Ok(trail.into_iter().map(Value::Number).collect());
            }
            let threshold = f(7)?;
            points(
                grid,
                trail.into_iter().map(|v| v >= threshold),
                f(1)?,
                cancel,
            )
        }
        K::SimCellDivision | K::SimMyceliumNetwork => {
            let side = u(0)?;
            let depth = u(8)?;
            let grid = Grid::new([side, side, depth])?;
            let mut initial = vec![0; grid.len()];
            initial[(depth / 2 * side + side / 2) * side + side / 2] = 1;
            let gradient = f(5)?;
            let mut nutrient = Vec::with_capacity(grid.len());
            for j in 0..grid.len() {
                if j % 128 == 0 {
                    cancelled(cancel)?;
                }
                nutrient.push(1. - gradient + gradient * (j % side) as f64 / (side - 1) as f64);
            }
            let growth = sim::cell_growth(
                grid,
                &initial,
                &nutrient,
                sim::Growth {
                    steps: u(2)?,
                    seed: u(7)? as u64,
                    probability: f(3)?,
                    max_population: u(4)?.min(grid.len()),
                    boundary: boundary(a, 6)?,
                },
                cancel,
            )?;
            let spacing = f(1)?;
            if kind == K::SimMyceliumNetwork {
                let mut out = Vec::with_capacity(growth.births.len());
                for birth in growth.births {
                    cancelled(cancel)?;
                    let a = grid.coordinates(birth.parent).map(|v| v as f64 * spacing);
                    let b = grid.coordinates(birth.child).map(|v| v as f64 * spacing);
                    out.push(curve(vec![a, b], false)?);
                }
                return Ok(out);
            }
            points(
                grid,
                growth.cells.into_iter().map(|v| v != 0),
                spacing,
                cancel,
            )
        }
        K::SimBallistic | K::SimMagneticTrajectory => {
            let initial = p::Particle {
                position: [0.; 3],
                velocity: [f(0)?, 0., f(1)?],
            };
            let path = if kind == K::SimBallistic {
                p::ballistic(initial, [0., 0., f(2)?], f(3)?, u(4)?, cancel)?
            } else {
                p::magnetic_trajectory(initial, [0., 0., f(2)?], f(3)?, f(4)?, u(5)?, cancel)?
            };
            path.into_iter().map(point).collect()
        }
        K::SimFlock => {
            let mut rng = sim::Random(u(9)? as u64);
            let side = f(1)?;
            let speed = f(3)?;
            let mut initial = Vec::with_capacity(u(0)?);
            for j in 0..u(0)? {
                if j % 128 == 0 {
                    cancelled(cancel)?;
                }
                initial.push(p::Particle {
                    position: std::array::from_fn(|_| rng.unit() * side),
                    velocity: std::array::from_fn(|_| (rng.unit() - 0.5) * speed),
                });
            }
            let particles = p::flock(
                &initial,
                p::Flock {
                    side,
                    radius: f(2)?,
                    max_speed: speed,
                    dt: f(4)?,
                    steps: u(5)?,
                    alignment: f(6)?,
                    cohesion: f(7)?,
                    separation: f(8)?,
                },
                cancel,
            )?;
            particles.into_iter().map(|p| point(p.position)).collect()
        }
        K::SimSphParticles | K::SimSphDensity | K::SimSphPressure | K::SimSphVelocity => {
            let count = u(0)?;
            let side = f(1)?;
            let mut initial = Vec::with_capacity(count * count);
            for y in 0..count {
                for x in 0..count {
                    initial.push(p::Particle {
                        position: [
                            side * (0.25 + 0.5 * (x as f64 + 0.5) / count as f64),
                            side * (0.25 + 0.5 * (y as f64 + 0.5) / count as f64),
                            0.,
                        ],
                        velocity: [0.; 3],
                    });
                }
            }
            let result = p::sph(
                &initial,
                p::Sph {
                    side,
                    smoothing: f(2)?,
                    particle_mass: f(3)?,
                    rest_density: f(4)?,
                    sound_speed: f(5)?,
                    viscosity: f(6)?,
                    gravity: [0., f(7)?],
                    dt: f(8)?,
                    steps: u(9)?,
                    boundary: if u(10)? == 0 {
                        p::BoxMode::Periodic
                    } else {
                        p::BoxMode::Reflect
                    },
                },
                cancel,
            )?;
            match kind {
                K::SimSphParticles => result
                    .particles
                    .into_iter()
                    .map(|p| point(p.position))
                    .collect(),
                K::SimSphVelocity => result
                    .particles
                    .into_iter()
                    .map(|p| point(p.velocity))
                    .collect(),
                K::SimSphDensity => Ok(result.density.into_iter().map(Value::Number).collect()),
                _ => Ok(result.pressure.into_iter().map(Value::Number).collect()),
            }
        }
        _ => Err("未対応のシミュレーションです。".into()),
    }
}
