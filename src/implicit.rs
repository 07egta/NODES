//! Independent, bounded implicit geometry. Scalar fields use negative-inside
//! semantics; the basic primitive functions are exact signed distances for valid dimensions.
//! TPMS, smooth blends, metaballs and noise are level-set approximations.
use crate::engine::{as_mesh, num};
use crate::model::{DataType, InputSpec, Mesh, NodeKind as K, NodeSpec, Value, i, n};
use crate::nodes_shape::{EMPTY_SCALAR_BOUNDARY, mesh_scalar_field};
use std::f64::consts::TAU;

pub mod shrink_wrap;

pub const DEFAULT_FORMULA: &str = "sqrt(x*x+y*y+z*z)-w";
const EXTENT: InputSpec = n("extent", "立方体の半幅 (mm)", 32., 0.1, 1000., 1.);
const RES: InputSpec = i("resolution", "分解能", 24., 8., 64.);
const CELL: InputSpec = n("cell", "周期 (mm)", 24., 0.1, 1000., 0.5);
const BAND: InputSpec = n("band", "等値面の帯幅（無次元）", 0.35, 0.01, 2., 0.05);
const RADIUS: InputSpec = n("radius", "半径 (mm)", 14., 0.01, 1000., 0.5);
const SEP: InputSpec = n("separation", "中心間距離 (mm)", 18., 0., 1000., 0.5);
const SEED: InputSpec = i("seed", "乱数シード", 1., 0., 65535.);
const XYZ: [InputSpec; 3] = [
    n("x", "X (mm)", 0., -1e6, 1e6, 1.),
    n("y", "Y (mm)", 0., -1e6, 1e6, 1.),
    n("z", "Z (mm)", 0., -1e6, 1e6, 1.),
];

macro_rules! mesh_spec {
    ($name:ident, $label:literal, $desc:literal, $keywords:literal, $inputs:expr) => {
        static $name: NodeSpec = NodeSpec {
            label: $label,
            category: "立体",
            description: $desc,
            keywords: $keywords,
            inputs: $inputs,
            output: DataType::Mesh,
        };
    };
}

mesh_spec!(
    FORMULA,
    "陰関数メッシュ",
    "数式 f(x,y,z,w) の負領域を立方体で切り出す近似メッシュ。w は数値入力。",
    "implicit equation formula sdf isosurface 陰関数 数式 等値面",
    &[EXTENT, n("w", "式の w", 20., -1e6, 1e6, 0.5), RES]
);
mesh_spec!(
    SCHWARZ_P,
    "Schwarz P 曲面",
    "cos(x)+cos(y)+cos(z) の周期的な帯を立方体で切り出します。帯幅は物理厚さではありません。",
    "schwarz p tpms porous minimal surface 多孔質 極小曲面",
    &[EXTENT, CELL, BAND, RES]
);
mesh_spec!(
    SCHWARZ_D,
    "Schwarz D 曲面",
    "Diamond型TPMSの三角関数近似。帯幅は物理厚さではありません。",
    "schwarz d diamond tpms porous lattice ダイヤモンド 多孔質",
    &[EXTENT, CELL, BAND, RES]
);
const BLEND_INPUTS: &[InputSpec] = &[
    EXTENT,
    n("radius_a", "球 A 半径", 14., 0.01, 1000., 0.5),
    n("radius_b", "球 B 半径", 14., 0.01, 1000., 0.5),
    SEP,
    n("smoothness", "丸み (mm、0 は通常演算)", 4., 0., 1000., 0.5),
    RES,
];
mesh_spec!(
    UNION,
    "SDF 球の滑らかな和",
    "2球の陰関数を滑らかに結合。一般メッシュBooleanではありません。",
    "sdf smooth union blend 球 和集合",
    BLEND_INPUTS
);
mesh_spec!(
    DIFFERENCE,
    "SDF 球の滑らかな差",
    "球 A から球 B を滑らかに除去。一般メッシュBooleanではありません。",
    "sdf smooth difference subtraction 球 差集合",
    BLEND_INPUTS
);
mesh_spec!(
    INTERSECTION,
    "SDF 球の滑らかな積",
    "2球の重なる領域を滑らかに生成。一般メッシュBooleanではありません。",
    "sdf smooth intersection 球 積集合",
    BLEND_INPUTS
);
mesh_spec!(
    LATTICE,
    "SDF 直交格子",
    "3方向に繰り返す円柱状格子を立方体で切り出します。",
    "implicit periodic strut lattice 格子 多孔質",
    &[
        EXTENT,
        CELL,
        n("strut_radius", "格子棒半径 (mm)", 3., 0.01, 500., 0.1),
        RES,
    ]
);
mesh_spec!(
    METABALLS,
    "メタボール",
    "2つの滑らかな密度場を加算して等値面化。半径は密度の尺度です。",
    "metaball implicit blobby field メタボール",
    &[
        EXTENT,
        RADIUS,
        SEP,
        n("threshold", "密度しきい値", 0.7, 0.05, 1.9, 0.05),
        RES,
    ]
);
mesh_spec!(
    PERLIN,
    "ノイズ変形球",
    "決定的な3次元格子勾配ノイズの3オクターブで球の陰関数を変形。",
    "perlin gradient noise fbm implicit fractal ノイズ フラクタル",
    &[
        EXTENT,
        RADIUS,
        CELL,
        n("amplitude", "変形幅 (mm)", 5., 0., 100., 0.5),
        SEED,
        RES,
    ]
);
mesh_spec!(
    CELLULAR,
    "細胞状陰関数",
    "各格子セルの疑似乱数サイトまでの最近距離で多孔質パターンを生成。",
    "worley cellular noise porous implicit 細胞 ボロノイ",
    &[
        EXTENT,
        CELL,
        n("threshold", "距離しきい値（周期比）", 0.6, 0.05, 1.5, 0.05),
        SEED,
        RES,
    ]
);
static SPHERE_SDF: NodeSpec = NodeSpec {
    label: "球 SDF 評価",
    category: "数値",
    description: "原点中心の球までの符号付き距離（mm）。内側が負。",
    keywords: "signed distance field sphere sdf 球 距離",
    inputs: &[XYZ[0], XYZ[1], XYZ[2], RADIUS],
    output: DataType::Number,
};
static BOX_SDF: NodeSpec = NodeSpec {
    label: "直方体 SDF 評価",
    category: "数値",
    description: "原点中心の直方体までの符号付き距離（mm）。内側が負。",
    keywords: "signed distance field box sdf 直方体 距離",
    inputs: &[
        XYZ[0],
        XYZ[1],
        XYZ[2],
        n("hx", "X 半幅 (mm)", 10., 0.01, 1000., 0.5),
        n("hy", "Y 半幅 (mm)", 10., 0.01, 1000., 0.5),
        n("hz", "Z 半幅 (mm)", 10., 0.01, 1000., 0.5),
    ],
    output: DataType::Number,
};

mesh_spec!(
    HOLLOW_SPHERE,
    "SDF 中空球",
    "球の外形を壁厚で中空化した殻。壁厚は外形より小さくします。分解能の格子間隔より薄い壁は消えることがあります。",
    "hollow shell sphere sdf wall thickness 中空 殻 球 壁厚",
    &[
        EXTENT,
        n("radius", "外半径 (mm)", 14., 0.5, 1000., 0.5),
        n("wall", "壁厚 (mm)", 3.5, 0.05, 1000., 0.05),
        RES,
    ]
);
mesh_spec!(
    HOLLOW_BOX,
    "SDF 中空直方体",
    "直方体の外形を壁厚で中空化。角の丸み半径つき。角丸は外形の半分以下にしてください。",
    "hollow shell box sdf wall thickness rounded 中空 殻 箱 直方体 角丸 壁厚",
    &[
        EXTENT,
        n("hx", "X 半幅 (mm)", 11., 0.5, 1000., 0.5),
        n("hy", "Y 半幅 (mm)", 11., 0.5, 1000., 0.5),
        n("hz", "Z 半幅 (mm)", 11., 0.5, 1000., 0.5),
        n("round", "角の丸み (mm)", 2., 0., 1000., 0.5),
        n("wall", "壁厚 (mm)", 3.5, 0.05, 1000., 0.05),
        RES,
    ]
);
mesh_spec!(
    LATTICE_TYPE,
    "SDF 格子（種類選択）",
    "種類 0=立方（軸方向の棒）、1=体心立方（対角の棒）、2=ジャイロイド（帯幅は棒の太さ/周期）。外側は立方体で切って閉じた立体にします。ジャイロイドが見つからないときは分解能を1変えてください。",
    "lattice bcc body centered cubic gyroid cube infill 格子 体心立方 ジャイロイド 立方 軽量化",
    &[
        EXTENT,
        CELL,
        n("strut", "棒の太さ (mm)", 3., 0.01, 500., 0.1),
        i(
            "cell_type",
            "種類 (0 立方・1 体心立方・2 ジャイロイド)",
            1.,
            0.,
            2.
        ),
        RES,
    ]
);

const KINDS: &[K] = &[
    K::ImplicitFormula,
    K::ImplicitSchwarzP,
    K::ImplicitSchwarzD,
    K::ImplicitSmoothUnion,
    K::ImplicitSmoothDifference,
    K::ImplicitSmoothIntersection,
    K::ImplicitLattice,
    K::ImplicitMetaballs,
    K::ImplicitPerlinSurface,
    K::ImplicitCellularSurface,
    K::ImplicitSphereSdf,
    K::ImplicitBoxSdf,
    K::ImplicitHollowSphere,
    K::ImplicitHollowBox,
    K::ImplicitLatticeType,
];

pub fn is_kind(kind: K) -> bool {
    KINDS.contains(&kind)
}

pub fn spec(kind: K) -> &'static NodeSpec {
    match kind {
        K::ImplicitFormula => &FORMULA,
        K::ImplicitSchwarzP => &SCHWARZ_P,
        K::ImplicitSchwarzD => &SCHWARZ_D,
        K::ImplicitSmoothUnion => &UNION,
        K::ImplicitSmoothDifference => &DIFFERENCE,
        K::ImplicitSmoothIntersection => &INTERSECTION,
        K::ImplicitHollowSphere => &HOLLOW_SPHERE,
        K::ImplicitHollowBox => &HOLLOW_BOX,
        K::ImplicitLatticeType => &LATTICE_TYPE,
        K::ImplicitLattice => &LATTICE,
        K::ImplicitMetaballs => &METABALLS,
        K::ImplicitPerlinSurface => &PERLIN,
        K::ImplicitCellularSurface => &CELLULAR,
        K::ImplicitSphereSdf => &SPHERE_SDF,
        K::ImplicitBoxSdf => &BOX_SDF,
        _ => unreachable!("not an implicit node"),
    }
}

fn settings(kind: K, args: &[&Value]) -> Result<Vec<f64>, String> {
    let inputs = spec(kind).inputs;
    if args.len() != inputs.len() {
        return Err("陰関数ノードの入力数が正しくありません。".into());
    }
    inputs
        .iter()
        .enumerate()
        .map(|(index, input)| {
            let value = num(args, index)?;
            if !value.is_finite()
                || value < input.min
                || value > input.max
                || (input.integer && value.fract() != 0.)
            {
                return Err(format!("{} が入力範囲外です。", input.label));
            }
            Ok(value)
        })
        .collect()
}

pub(crate) fn estimate(kind: K, args: &[&Value]) -> Result<(usize, usize), String> {
    let values = settings(kind, args)?;
    if spec(kind).output == DataType::Number {
        return Ok((1, 1));
    }
    let r = values[values.len() - 1] as usize + 2;
    // Work-size estimate; actual mesh weights are capped during generation.
    Ok((r * r * r, 1))
}

pub fn sphere_sdf(p: [f64; 3], radius: f64) -> f64 {
    p[0].hypot(p[1]).hypot(p[2]) - radius
}

pub fn box_sdf(p: [f64; 3], half: [f64; 3]) -> f64 {
    let q: [f64; 3] = std::array::from_fn(|a| p[a].abs() - half[a]);
    let outside = q[0].max(0.).hypot(q[1].max(0.)).hypot(q[2].max(0.));
    outside + q[0].max(q[1]).max(q[2]).min(0.)
}

/// Exact distance to a capped cylinder centred at the origin, with axis Z.
/// `half_height` measures the distance from the centre to either planar cap.
/// Negative inside, positive outside, in the same units as the input.
/// Non-finite coordinates or non-positive/non-finite dimensions return NaN.
pub fn cylinder_sdf(p: [f64; 3], radius: f64, half_height: f64) -> f64 {
    if !p.iter().all(|v| v.is_finite())
        || !radius.is_finite()
        || radius <= 0.
        || !half_height.is_finite()
        || half_height <= 0.
    {
        return f64::NAN;
    }
    let radial = p[0].hypot(p[1]) - radius;
    let axial = p[2].abs() - half_height;
    radial.max(0.).hypot(axial.max(0.)) + radial.max(axial).min(0.)
}

/// Exact distance to a ring torus centred at the origin, with axis Z.
/// The major radius is the distance to the tube centreline in the XY plane.
/// Negative inside, positive outside, in the same units as the input.
/// Requires finite coordinates and `major_radius > minor_radius > 0`;
/// invalid input (including horn and spindle tori) returns NaN.
pub fn torus_sdf(p: [f64; 3], major_radius: f64, minor_radius: f64) -> f64 {
    if !p.iter().all(|v| v.is_finite())
        || !major_radius.is_finite()
        || !minor_radius.is_finite()
        || minor_radius <= 0.
        || major_radius <= minor_radius
    {
        return f64::NAN;
    }
    let radial = p[0].hypot(p[1]) - major_radius;
    radial.hypot(p[2]) - minor_radius
}

/// Exact distance to the capsule around the Z-axis segment
/// from `-half_segment` to `+half_segment`, with hemispherical ends.
/// A zero-length segment is a sphere. Total height is twice the sum of
/// the segment half-length and radius. Negative inside, positive outside.
/// Non-finite coordinates, non-positive/non-finite radius or negative/
/// non-finite segment half-length return NaN.
pub fn capsule_sdf(p: [f64; 3], radius: f64, half_segment: f64) -> f64 {
    if !p.iter().all(|v| v.is_finite())
        || !radius.is_finite()
        || radius <= 0.
        || !half_segment.is_finite()
        || half_segment < 0.
    {
        return f64::NAN;
    }
    let axial = (p[2].abs() - half_segment).max(0.);
    p[0].hypot(p[1]).hypot(axial) - radius
}

/// Polynomial smooth minimum; k=0 is a sharp Boolean.
pub fn smooth_min(a: f64, b: f64, k: f64) -> f64 {
    if k <= 0. {
        return a.min(b);
    }
    let h = (k - (a - b).abs()).max(0.) / k;
    a.min(b) - k * h * h * 0.25
}

pub fn smooth_max(a: f64, b: f64, k: f64) -> f64 {
    -smooth_min(-a, -b, k)
}

fn shifted(p: [f64; 3], x: f64) -> [f64; 3] {
    [p[0] - x, p[1], p[2]]
}

/// Shell of a solid with signed distance `d`: keeps the band -wall < d < 0.
fn hollow(d: f64, wall: f64) -> f64 {
    d.max(-d - wall)
}

/// Body-centred cubic struts: segments from each cell centre to its eight corners.
/// The cell is taken periodically, so every strut inside it is one of these eight.
fn bcc_struts(p: [f64; 3], cell: f64) -> f64 {
    let q = p.map(|v| (v + cell * 0.5).rem_euclid(cell) - cell * 0.5);
    let root3 = 3f64.sqrt();
    let length = cell * 0.5 * root3;
    let mut best = f64::INFINITY;
    for sx in [-1., 1.] {
        for sy in [-1., 1.] {
            for sz in [-1., 1.] {
                let u = [sx / root3, sy / root3, sz / root3];
                let t = (q[0] * u[0] + q[1] * u[1] + q[2] * u[2]).clamp(0., length);
                let d = [q[0] - t * u[0], q[1] - t * u[1], q[2] - t * u[2]];
                best = best.min(d[0].hypot(d[1]).hypot(d[2]));
            }
        }
    }
    best
}

/// Gyroid level function, normalised to one period `cell` in each axis.
fn gyroid(p: [f64; 3], cell: f64) -> f64 {
    let [x, y, z] = p.map(|v| v * TAU / cell);
    x.sin() * y.cos() + y.sin() * z.cos() + z.sin() * x.cos()
}

fn schwarz(p: [f64; 3], cell: f64, diamond: bool) -> f64 {
    let [x, y, z] = p.map(|v| v * TAU / cell);
    if diamond {
        let ((sx, cx), (sy, cy), (sz, cz)) = (x.sin_cos(), y.sin_cos(), z.sin_cos());
        sx * sy * sz + sx * cy * cz + cx * sy * cz + cx * cy * sz
    } else {
        x.cos() + y.cos() + z.cos()
    }
}

// Independent integer mixer: no runtime RNG, no external code, stable across runs.
fn hash(x: i64, y: i64, z: i64, seed: u64) -> u64 {
    let mut h = seed
        ^ (x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ (y as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9)
        ^ (z as u64).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^= h >> 30;
    h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 31)
}

fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6. - 15.) + 10.)
}

fn perlin(p: [f64; 3], seed: u64) -> f64 {
    let base = p.map(|v| v.floor() as i64);
    let f: [f64; 3] = std::array::from_fn(|a| p[a] - base[a] as f64);
    let w = f.map(fade);
    let mut value = 0.;
    for z in 0..2 {
        for y in 0..2 {
            for x in 0..2 {
                let corner = [x, y, z];
                let h = hash(base[0] + x, base[1] + y, base[2] + z, seed);
                // Twelve edge-direction gradients; normalize their length.
                let skip = (h % 3) as usize;
                let mut dot = 0.;
                let mut weight = 1.;
                for a in 0..3 {
                    if a != skip {
                        let sign = if (h >> (a + 8)) & 1 == 0 { 1. } else { -1. };
                        dot += sign * (f[a] - corner[a] as f64);
                    }
                    weight *= if corner[a] == 0 { 1. - w[a] } else { w[a] };
                }
                value += dot * weight * std::f64::consts::FRAC_1_SQRT_2;
            }
        }
    }
    value
}

fn fbm(p: [f64; 3], seed: u64) -> f64 {
    let mut value = 0.;
    let mut amplitude = 1.;
    let mut frequency = 1.;
    for octave in 0..3 {
        value += amplitude * perlin(p.map(|v| v * frequency), seed + octave);
        frequency *= 2.;
        amplitude *= 0.5;
    }
    value / 1.75
}

fn unit(h: u64) -> f64 {
    ((h >> 11) as f64) / (1_u64 << 53) as f64
}

fn cellular(p: [f64; 3], seed: u64) -> f64 {
    let base = p.map(|v| v.floor() as i64);
    let mut closest = f64::INFINITY;
    // One site per unit cube; a 5^3 neighbourhood is sufficient for exact F1.
    // A site in the containing cell is within sqrt(3), while skipped cells
    // are at least 2 units away.
    for dz in -2..=2 {
        for dy in -2..=2 {
            for dx in -2..=2 {
                let [x, y, z] = [base[0] + dx, base[1] + dy, base[2] + dz];
                let sx = x as f64 + unit(hash(x, y, z, seed));
                let sy = y as f64 + unit(hash(x, y, z, seed ^ 0x517c_c1b7));
                let sz = z as f64 + unit(hash(x, y, z, seed ^ 0xa3fe_8d39));
                let distance = (sx - p[0]).powi(2) + (sy - p[1]).powi(2) + (sz - p[2]).powi(2);
                closest = closest.min(distance);
            }
        }
    }
    closest.sqrt()
}

/// Mesh an already parsed bounded arithmetic expression. The expression is
/// parsed once per node evaluation, not at each grid sample.
pub(crate) fn run_formula(
    formula: &crate::expr::Expr,
    args: &[&Value],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    let a = settings(K::ImplicitFormula, args)?;
    as_mesh(
        mesh_scalar_field(
            a[0],
            a[2] as usize,
            |p| formula.eval([p[0], p[1], p[2], a[1]]),
            cancel,
        )?,
        cancel,
    )
}

// A half-step lattice can miss the entire narrow gyroid band when its
// grid pitch lines up with the period. Do not silently change the stored
// sampling resolution (or the resulting geometry); suggest the nearby grid.
fn lattice_meshing_error(kind: K, style: f64, resolution: u32, error: String) -> String {
    if kind != K::ImplicitLatticeType || style != 2. || error != EMPTY_SCALAR_BOUNDARY {
        return error;
    }
    let suggested = if resolution < RES.max as u32 {
        resolution + 1
    } else {
        resolution - 1
    };
    format!(
        "{error} ジャイロイドの帯を格子点で拾えない場合があります。分解能を {resolution} から {suggested} に変えるか、棒の太さを増やしてください。"
    )
}

pub(crate) fn run(
    kind: K,
    args: &[&Value],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    let a = settings(kind, args)?;
    if kind == K::ImplicitSphereSdf {
        return Ok(vec![Value::Number(sphere_sdf([a[0], a[1], a[2]], a[3]))]);
    }
    if kind == K::ImplicitBoxSdf {
        return Ok(vec![Value::Number(box_sdf(
            [a[0], a[1], a[2]],
            [a[3], a[4], a[5]],
        ))]);
    }
    if kind == K::ImplicitFormula {
        return Err("陰関数の数式がありません。".into());
    }
    if kind == K::ImplicitLattice && a[2] >= a[1] * 0.5 {
        return Err("格子棒半径を周期の半分未満にしてください。".into());
    }
    if kind == K::ImplicitHollowSphere && a[2] >= a[1] {
        return Err("壁厚は外半径より小さくしてください。".into());
    }
    if kind == K::ImplicitHollowBox {
        let half_min = a[1].min(a[2]).min(a[3]);
        if a[4] >= half_min || a[5] >= half_min {
            return Err("壁厚と角丸は最も短い半幅より小さくしてください。".into());
        }
    }
    if kind == K::ImplicitLatticeType {
        let limit = if a[3] == 2. { a[1] } else { a[1] * 0.5 };
        if a[2] >= limit {
            return Err("棒の太さが周期に対して大きすぎます。".into());
        }
    }
    let mesh = mesh_scalar_field(
        a[0],
        a[a.len() - 1] as usize,
        |p| {
            let f = match kind {
                K::ImplicitSchwarzP | K::ImplicitSchwarzD => {
                    schwarz(p, a[1], kind == K::ImplicitSchwarzD).abs() - a[2]
                }
                K::ImplicitSmoothUnion
                | K::ImplicitSmoothDifference
                | K::ImplicitSmoothIntersection => {
                    let da = sphere_sdf(shifted(p, -a[3] * 0.5), a[1]);
                    let db = sphere_sdf(shifted(p, a[3] * 0.5), a[2]);
                    match kind {
                        K::ImplicitSmoothUnion => smooth_min(da, db, a[4]),
                        K::ImplicitSmoothDifference => smooth_max(da, -db, a[4]),
                        _ => smooth_max(da, db, a[4]),
                    }
                }
                K::ImplicitLattice => {
                    let q = p.map(|v| (v + a[1] * 0.5).rem_euclid(a[1]) - a[1] * 0.5);
                    q[0].hypot(q[1]).min(q[1].hypot(q[2])).min(q[2].hypot(q[0])) - a[2]
                }
                K::ImplicitMetaballs => {
                    let density = |q: [f64; 3]| {
                        let d = q[0].hypot(q[1]).hypot(q[2]) / a[1];
                        1. / (1. + d * d)
                    };
                    a[3] - density(shifted(p, -a[2] * 0.5)) - density(shifted(p, a[2] * 0.5))
                }
                K::ImplicitPerlinSurface => {
                    sphere_sdf(p, a[1]) + a[3] * fbm(p.map(|v| v / a[2]), a[4] as u64)
                }
                K::ImplicitCellularSurface => a[2] - cellular(p.map(|v| v / a[1]), a[3] as u64),
                K::ImplicitHollowSphere => hollow(sphere_sdf(p, a[1]), a[2]),
                K::ImplicitHollowBox => {
                    let (r, half) = (a[4], [a[1], a[2], a[3]]);
                    let inner = half.map(|h| h - r);
                    hollow(box_sdf(p, inner) - r, a[5])
                }
                K::ImplicitLatticeType => match a[3] as u8 {
                    0 => {
                        let q = p.map(|v| (v + a[1] * 0.5).rem_euclid(a[1]) - a[1] * 0.5);
                        q[0].hypot(q[1]).min(q[1].hypot(q[2])).min(q[2].hypot(q[0])) - a[2]
                    }
                    1 => bcc_struts(p, a[1]) - a[2],
                    _ => gyroid(p, a[1]).abs() - a[2] / a[1],
                },
                _ => return Err("未対応の陰関数です。".into()),
            };
            Ok(f)
        },
        cancel,
    )
    .map_err(|e| {
        lattice_meshing_error(
            kind,
            a.get(3).copied().unwrap_or_default(),
            a[a.len() - 1] as u32,
            e,
        )
    })?;
    as_mesh(mesh, cancel)
}

/// Public CPU meshing entry point, independent of the graph registry.
/// Bounds and resolution are in model units; output is an approximation.
pub fn mesh_field(
    extent: f64,
    resolution: usize,
    field: impl Fn([f64; 3]) -> Result<f64, String>,
    cancel: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    mesh_scalar_field(extent, resolution, field, cancel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Evaluator;
    use crate::model::Graph;
    use std::collections::BTreeMap;

    fn closed(mesh: &Mesh) {
        assert!(!mesh.triangles.is_empty());
        let mut edges = BTreeMap::<(u32, u32), (usize, i32)>::new();
        for &[a, b, c] in &mesh.triangles {
            assert!(a != b && b != c && c != a);
            for (u, v) in [(a, b), (b, c), (c, a)] {
                let entry = edges.entry((u.min(v), u.max(v))).or_default();
                entry.0 += 1;
                entry.1 += if u < v { 1 } else { -1 };
            }
        }
        assert!(
            edges
                .values()
                .all(|&(count, orientation)| count == 2 && orientation == 0)
        );
    }

    #[test]
    fn hollow_keeps_only_the_wall_band() {
        assert!(hollow(-0.1, 0.2) < 0.);
        assert!(hollow(-1.0, 0.2) > 0.);
        assert!(hollow(0.5, 0.2) > 0.);
    }

    #[test]
    fn bcc_struts_pass_through_centres_and_corners() {
        assert!(bcc_struts([0., 0., 0.], 1.).abs() < 1e-12);
        assert!(bcc_struts([0.5, 0.5, 0.5], 1.).abs() < 1e-9);
        assert!(bcc_struts([0.25, 0., 0.], 1.) > 0.);
    }

    #[test]
    fn signed_distances_and_smooth_limits() {
        assert_eq!(sphere_sdf([0.; 3], 2.), -2.);
        assert_eq!(sphere_sdf([3., 4., 0.], 2.), 3.);
        assert_eq!(box_sdf([0.; 3], [2.; 3]), -2.);
        assert_eq!(box_sdf([5., 6., 0.], [2.; 3]), 5.);
        assert_eq!(smooth_min(1., 2., 0.), 1.);
        assert_eq!(smooth_max(1., 2., 0.), 2.);
        assert_eq!(smooth_min(0., 0., 4.), -1.);
    }

    #[test]
    fn streamed_sphere_and_clipped_field_are_closed() {
        let sphere = mesh_field(3., 24, |p| Ok(sphere_sdf(p, 1.1)), &|| false).unwrap();
        closed(&sphere);
        assert!(
            sphere
                .vertices
                .iter()
                .all(|p| sphere_sdf(*p, 1.1).abs() < 0.07)
        );
        let cube = mesh_field(2., 12, |_| Ok(-1.), &|| false).unwrap();
        closed(&cube);
    }

    #[test]
    fn rejects_invalid_fields_and_cancellation() {
        assert!(mesh_field(1., 8, |_| Ok(f64::NAN), &|| false).is_err());
        assert!(mesh_field(1., 8, |_| Ok(1.), &|| false).is_err());
        assert!(mesh_field(1., 8, |_| Ok(-1.), &|| true).is_err());
        assert!(mesh_field(1., 65, |_| Ok(-1.), &|| false).is_err());
    }

    #[test]
    fn noise_is_deterministic() {
        let p = [0.31, -1.42, 0.73];
        assert_eq!(perlin(p, 5).to_bits(), perlin(p, 5).to_bits());
        assert_ne!(perlin(p, 5).to_bits(), perlin(p, 6).to_bits());
        assert!(cellular(p, 7).is_finite());
        assert_eq!(perlin([0., 0., 0.], 5), 0.);
    }

    #[test]
    fn narrow_gyroid_explains_missing_grid_samples_and_a_nearby_resolution_works() {
        let mut graph = Graph::default();
        let id = graph.add(K::ImplicitLatticeType, [0., 0.]).unwrap();
        let node = graph.node_mut(id).unwrap();
        for (key, value) in [
            ("extent", 24.),
            ("cell", 12.),
            ("strut", 2.),
            ("cell_type", 2.),
            ("resolution", 32.),
        ] {
            node.params.insert(key.into(), value);
        }
        let mut evaluator = Evaluator::default();
        let result = evaluator.evaluate(&graph, &|| false);
        let error = result.outputs[&id].as_ref().unwrap_err();
        assert!(error.contains("分解能を 32 から 33"), "{error}");

        graph
            .node_mut(id)
            .unwrap()
            .params
            .insert("resolution".into(), 33.);
        let result = evaluator.evaluate(&graph, &|| false);
        assert!(result.outputs[&id].is_ok(), "{:?}", result.outputs[&id]);
    }

    #[test]
    fn gyroid_suggestion_keeps_the_bound_and_other_errors() {
        let error = EMPTY_SCALAR_BOUNDARY.to_string();
        assert!(
            lattice_meshing_error(K::ImplicitLatticeType, 2., 64, error.clone())
                .contains("分解能を 64 から 63")
        );
        assert_eq!(
            lattice_meshing_error(K::ImplicitLatticeType, 1., 32, error.clone()),
            error
        );
        let cancelled = "計算を停止しました。".to_string();
        assert_eq!(
            lattice_meshing_error(K::ImplicitLatticeType, 2., 32, cancelled.clone()),
            cancelled
        );
    }

    #[test]
    fn graph_formula_edit_invalidates_cache_and_all_kinds_run() {
        let mut graph = Graph::default();
        let id = graph.add(K::ImplicitFormula, [0., 0.]).unwrap();
        let mut ev = Evaluator::default();
        let first = ev.evaluate(&graph, &|| false);
        assert!(first.outputs[&id].is_ok());
        graph.node_mut(id).unwrap().script = "1".into();
        assert!(ev.evaluate(&graph, &|| false).outputs[&id].is_err());
        for &kind in KINDS.iter().filter(|&&k| k != K::ImplicitFormula) {
            let mut graph = Graph::default();
            let id = graph.add(kind, [0., 0.]).unwrap();
            let result = Evaluator::default().evaluate(&graph, &|| false);
            assert!(
                result.outputs[&id].is_ok(),
                "{kind:?}: {:?}",
                result.outputs[&id]
            );
        }
    }
}
