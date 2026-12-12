//! Independent, bounded vector-field samples and a deterministic plant grammar.
//! Vectors use the existing Point representation; these nodes do not expose a Field type.

use crate::engine::{cancelled, cross, dot, finite_point, length, map_shape, num, shape, sub};
use crate::model::{Curve, DataType, NodeKind, NodeSpec, Value, g, i, n};
use std::sync::Arc;

static POINT_CHARGE: NodeSpec = NodeSpec {
    label: "点電荷場の評価",
    category: "生成デザイン",
    description: "評価点でソフト化逆二乗場を計算します。正の強度は外向き、負は内向き。出力はベクトルを表す点型。",
    keywords: "point charge field sample force 点電荷 場 ベクトル",
    inputs: &[
        g("point", "評価点", DataType::Point),
        g("center", "電荷の中心", DataType::Point),
        n("strength", "強度", 10., -10000., 10000., 0.1),
        n("softening", "ソフト化距離", 1., 0.001, 10000., 0.1),
    ],
    output: DataType::Point,
};

static LINE_CHARGE: NodeSpec = NodeSpec {
    label: "線電荷場の評価",
    category: "生成デザイン",
    description: "有限線分上の最近点を中心とするソフト化逆二乗場。線電荷の独立近似で、厳密な電場積分ではありません。",
    keywords: "line charge field sample force 線電荷 場 ベクトル",
    inputs: &[
        g("point", "評価点", DataType::Point),
        g("start", "線分の始点", DataType::Point),
        g("end", "線分の終点", DataType::Point),
        n("strength", "強度", 10., -10000., 10000., 0.1),
        n("softening", "ソフト化距離", 1., 0.001, 10000., 0.1),
    ],
    output: DataType::Point,
};

static SPIN: NodeSpec = NodeSpec {
    label: "回転場の評価",
    category: "生成デザイン",
    description: "中心と軸ベクトルを指定し、半径に応じて減衰する回転場を評価します。",
    keywords: "spin force vortex field sample 渦 回転 場",
    inputs: &[
        g("point", "評価点", DataType::Point),
        g("center", "回転中心", DataType::Point),
        g("axis", "軸ベクトル", DataType::Point),
        n("strength", "強度", 1., -10000., 10000., 0.1),
        n("radius", "減衰半径", 10., 0.001, 10000., 0.1),
    ],
    output: DataType::Point,
};

static GRADIENT: NodeSpec = NodeSpec {
    label: "ノイズ勾配場",
    category: "生成デザイン",
    description: "シード付き3Dノイズの勾配を中心差分で評価します。座標をスケールで正規化した空間での勾配。",
    keywords: "gradient field noise scalar 勾配 ノイズ 場",
    inputs: &[
        g("point", "評価点", DataType::Point),
        n("scale", "模様の大きさ", 20., 0.1, 10000., 0.1),
        n("amplitude", "強度", 1., -1000., 1000., 0.1),
        i("seed", "シード", 1., 0., 1000000.),
    ],
    output: DataType::Point,
};

static CURL_2D: NodeSpec = NodeSpec {
    label: "カールノイズ 2D",
    category: "生成デザイン",
    description: "XY平面でスカラーノイズの勾配を90度回転し、近似的に発散のないベクトル場を評価します。",
    keywords: "curl noise 2d field divergence flow カールノイズ 流れ",
    inputs: &[
        g("point", "評価点", DataType::Point),
        n("scale", "模様の大きさ", 20., 0.1, 10000., 0.1),
        n("amplitude", "強度", 1., -1000., 1000., 0.1),
        i("seed", "シード", 1., 0., 1000000.),
    ],
    output: DataType::Point,
};

static CURL_3D: NodeSpec = NodeSpec {
    label: "カールノイズ 3D",
    category: "生成デザイン",
    description: "3個のシード付きノイズから構成するベクトルポテンシャルの回転を中心差分で評価します。",
    keywords: "curl noise 3d field divergence flow カールノイズ 流れ",
    inputs: &[
        g("point", "評価点", DataType::Point),
        n("scale", "模様の大きさ", 20., 0.1, 10000., 0.1),
        n("amplitude", "強度", 1., -1000., 1000., 0.1),
        i("seed", "シード", 1., 0., 1000000.),
    ],
    output: DataType::Point,
};

static TRAJECTORY: NodeSpec = NodeSpec {
    label: "カールノイズ流線",
    category: "生成デザイン",
    description: "3Dカールノイズ場を固定刻み4次Runge-Kutta法で積分し、始点から流線の折れ線を生成します。負の刻みで逆方向。",
    keywords: "field trajectory field line streamline rk4 curl noise 流線 軌跡",
    inputs: &[
        g("point", "始点", DataType::Point),
        n("scale", "模様の大きさ", 20., 0.1, 10000., 0.1),
        n("amplitude", "強度", 1., -1000., 1000., 0.1),
        i("seed", "シード", 1., 0., 1000000.),
        n("step", "時間刻み", 0.5, -10., 10., 0.1),
        i("steps", "最大ステップ数", 100., 1., 1024.),
    ],
    output: DataType::Curve,
};

static ARROW: NodeSpec = NodeSpec {
    label: "場の方向線",
    category: "生成デザイン",
    description: "評価点から入力ベクトルに従った線分を描きます。ゼロベクトルは空の結果になります。",
    keywords: "field vector display arrow direction glyph 場 方向 表示",
    inputs: &[
        g("point", "評価点", DataType::Point),
        g("vector", "ベクトル", DataType::Point),
        n("scale", "表示倍率", 1., 0., 10000., 0.1),
    ],
    output: DataType::Curve,
};

static DEFORM: NodeSpec = NodeSpec {
    label: "カールノイズ変形",
    category: "変形",
    description: "点・折れ線・メッシュを3Dカールノイズのベクトル分だけ移動。曲線は折れ線近似となり、精密曲面には対応しません。",
    keywords: "deform field curl noise vector displacement 変形 場",
    inputs: &[
        g("geometry", "形状", DataType::Geometry),
        n("scale", "模様の大きさ", 20., 0.1, 10000., 0.1),
        n("amplitude", "変形量", 1., -1000., 1000., 0.1),
        i("seed", "シード", 1., 0., 1000000.),
    ],
    output: DataType::Geometry,
};

static L_SYSTEM: NodeSpec = NodeSpec {
    label: "L-system 植物分岐",
    category: "生成デザイン",
    description: "F → F[+F]F[-F]F の固定規則を平面タートルで描画します。各Fは線分。文法は固定、反復数・角度・長さを編集できます。",
    keywords: "l-system lsystem turtle plant branching fractal 生物 分岐 植物",
    inputs: &[
        i("iterations", "反復数", 3., 0., 5.),
        n("length", "線分長", 2., 0.001, 1000., 0.1),
        n("angle", "分岐角度 (度)", 25., 0., 180., 1.),
    ],
    output: DataType::Curve,
};

pub(crate) fn is_kind(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::FieldPointChargeSample
            | NodeKind::FieldLineChargeSample
            | NodeKind::FieldSpinSample
            | NodeKind::FieldNoiseGradient
            | NodeKind::FieldCurlNoise2d
            | NodeKind::FieldCurlNoise3d
            | NodeKind::FieldCurlTrajectory
            | NodeKind::FieldVectorArrow
            | NodeKind::FieldCurlDeform
            | NodeKind::BioLSystemPlant
    )
}

pub(crate) fn spec(kind: NodeKind) -> &'static NodeSpec {
    use NodeKind::*;
    match kind {
        FieldPointChargeSample => &POINT_CHARGE,
        FieldLineChargeSample => &LINE_CHARGE,
        FieldSpinSample => &SPIN,
        FieldNoiseGradient => &GRADIENT,
        FieldCurlNoise2d => &CURL_2D,
        FieldCurlNoise3d => &CURL_3D,
        FieldCurlTrajectory => &TRAJECTORY,
        FieldVectorArrow => &ARROW,
        FieldCurlDeform => &DEFORM,
        BioLSystemPlant => &L_SYSTEM,
        _ => unreachable!("not a field extension"),
    }
}

fn validate(kind: NodeKind, args: &[&Value]) -> Result<(), String> {
    let inputs = spec(kind).inputs;
    if args.len() != inputs.len() {
        return Err("入力数が正しくありません。".into());
    }
    for (index, input) in inputs.iter().enumerate() {
        if input.kind == DataType::Number {
            let value = num(args, index)?;
            if !(input.min..=input.max).contains(&value) || (input.integer && value.fract() != 0.) {
                return Err(format!("{} が範囲外です。", input.label));
            }
        }
    }
    Ok(())
}

pub(crate) fn estimate(kind: NodeKind, args: &[&Value]) -> Result<(usize, usize), String> {
    validate(kind, args)?;
    Ok(match kind {
        NodeKind::FieldCurlTrajectory => (num(args, 5)? as usize + 1, 1),
        NodeKind::FieldVectorArrow => (2, 1),
        NodeKind::FieldCurlDeform => (shape(args)?.weight(), 1),
        NodeKind::BioLSystemPlant => {
            let segments = 5usize.pow(num(args, 0)? as u32);
            (2 * segments, segments)
        }
        _ => (1, 1),
    })
}

fn point(args: &[&Value], index: usize) -> Result<[f64; 3], String> {
    match args.get(index) {
        Some(Value::Point(p)) if finite_point(*p) => Ok(*p),
        _ => Err("有限な点・ベクトルを接続してください。".into()),
    }
}

fn checked(p: [f64; 3]) -> Result<[f64; 3], String> {
    if finite_point(p) {
        Ok(p)
    } else {
        Err("場の計算結果が大きすぎます。強度や刻みを小さくしてください。".into())
    }
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|axis| a[axis] + b[axis])
}

fn mul(a: [f64; 3], s: f64) -> [f64; 3] {
    a.map(|v| v * s)
}

// Smooth central force, finite at the source. At large distances it falls as 1/r^2.
fn charge(delta: [f64; 3], strength: f64, soft: f64) -> [f64; 3] {
    let d = (dot(delta, delta) + soft * soft).sqrt();
    mul(delta, strength / d.powi(3))
}

fn line_charge(p: [f64; 3], a: [f64; 3], b: [f64; 3], strength: f64, soft: f64) -> [f64; 3] {
    let ab = sub(b, a);
    let d = dot(ab, ab);
    if d == 0. {
        return charge(sub(p, a), strength, soft);
    }
    let t = (dot(sub(p, a), ab) / d).clamp(0., 1.);
    charge(sub(p, add(a, mul(ab, t))), strength, soft)
}

fn spin(
    p: [f64; 3],
    center: [f64; 3],
    axis: [f64; 3],
    strength: f64,
    radius: f64,
) -> Result<[f64; 3], String> {
    let norm = length(axis);
    if norm <= 1e-12 {
        return Err("回転軸はゼロ以外のベクトルにしてください。".into());
    }
    let unit = mul(axis, 1. / norm);
    let r = cross(unit, sub(p, center));
    let d = dot(r, r) / (radius * radius);
    checked(mul(r, strength / (1. + d)))
}

// Derivative in dimensionless noise coordinates. This uses the same sampling
// step in each axis, so the 2D/3D discrete curls are consistent.
const H: f64 = 0.001;

fn gradient(p: [f64; 3], seed: u64, planar: bool) -> Result<[f64; 3], String> {
    let mut result = [0.; 3];
    for (axis, value) in result.iter_mut().enumerate() {
        if planar && axis == 2 {
            break;
        }
        let mut a = p;
        let mut b = p;
        a[axis] += H;
        b[axis] -= H;
        *value = (crate::gh_nodes::perlin(a, seed)? - crate::gh_nodes::perlin(b, seed)?) / (2. * H);
    }
    Ok(result)
}

fn curl(
    p: [f64; 3],
    scale: f64,
    amplitude: f64,
    seed: u64,
    planar: bool,
) -> Result<[f64; 3], String> {
    let mut p = checked(p)?.map(|v| v / scale);
    if planar {
        p[2] = 0.;
        let g = gradient(p, seed, true)?;
        return checked(mul([g[1], -g[0], 0.], amplitude));
    }
    let a = gradient(p, seed, false)?;
    let b = gradient(p, seed.wrapping_add(0x9E37_79B9), false)?;
    let c = gradient(p, seed.wrapping_add(0x85EB_CA77), false)?;
    checked(mul([c[1] - b[2], a[2] - c[0], b[0] - a[1]], amplitude))
}

fn polyline(points: Vec<[f64; 3]>) -> Value {
    Value::Curve(Arc::new(Curve {
        points,
        closed: false,
        geometry: None,
    }))
}

fn rk4(
    p: [f64; 3],
    dt: f64,
    f: impl Fn([f64; 3]) -> Result<[f64; 3], String>,
) -> Result<[f64; 3], String> {
    let k1 = f(p)?;
    let k2 = f(add(p, mul(k1, dt * 0.5)))?;
    let k3 = f(add(p, mul(k2, dt * 0.5)))?;
    let k4 = f(add(p, mul(k3, dt)))?;
    checked(add(p, mul(add(add(k1, k4), mul(add(k2, k3), 2.)), dt / 6.)))
}

fn trajectory(args: &[&Value], cancel: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    let mut p = point(args, 0)?;
    let (scale, amplitude, seed) = (num(args, 1)?, num(args, 2)?, num(args, 3)? as u64);
    let dt = num(args, 4)?;
    if dt == 0. {
        return Err("時間刻みはゼロ以外にしてください。".into());
    }
    let steps = num(args, 5)? as usize;
    let mut points = Vec::with_capacity(steps + 1);
    points.push(p);
    for _ in 0..steps {
        cancelled(cancel)?;
        let next = rk4(p, dt, |q| curl(q, scale, amplitude, seed, false))?;
        if next == p {
            break;
        }
        points.push(next);
        p = next;
    }
    if points.len() < 2 {
        return Ok(Vec::new());
    }
    Ok(vec![polyline(points)])
}

fn plant(
    iterations: usize,
    step: f64,
    angle: f64,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    // The public node settings admit at most five rewrites. Enforce that
    // independently before exponentiation or allocation.
    cancelled(cancel)?;
    if iterations > 5 || !(0.001..=1000.).contains(&step) || !angle.is_finite() {
        return Err("L-system の反復数・長さ・角度が範囲外です。".into());
    }
    let segment_count = 5usize.pow(iterations as u32);
    // Expand depth first, in the exact legacy token order, with at most
    // 1 + 10 * iterations pending tokens instead of a full expanded string.
    let mut pending = Vec::with_capacity(1 + 10 * iterations);
    pending.push((b'F', iterations));
    let mut out = Vec::with_capacity(segment_count);
    let mut stack = Vec::new();
    let mut p = [0., 0., 0.];
    let mut heading = std::f64::consts::FRAC_PI_2;
    while let Some((token, depth)) = pending.pop() {
        cancelled(cancel)?;
        if token == b'F' && depth > 0 {
            pending.extend(b"F[+F]F[-F]F".iter().rev().map(|&t| (t, depth - 1)));
            continue;
        }
        match token {
            b'F' => {
                let (s, c) = heading.sin_cos();
                let q = checked(add(p, [step * c, step * s, 0.]))?;
                out.push(polyline(vec![p, q]));
                p = q;
            }
            b'+' => heading += angle,
            b'-' => heading -= angle,
            b'[' => stack.push((p, heading)),
            b']' => {
                (p, heading) = stack.pop().ok_or("分岐の文法が無効です。")?;
            }
            _ => return Err("未知の文法記号です。".into()),
        }
    }
    if !stack.is_empty() || out.len() != segment_count {
        return Err("分岐の文法が無効です。".into());
    }
    Ok(out)
}

pub(crate) fn run_item(
    kind: NodeKind,
    args: &[&Value],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    use NodeKind::*;
    cancelled(cancel)?;
    validate(kind, args)?;
    let vector = match kind {
        FieldPointChargeSample => charge(
            sub(point(args, 0)?, point(args, 1)?),
            num(args, 2)?,
            num(args, 3)?,
        ),
        FieldLineChargeSample => line_charge(
            point(args, 0)?,
            point(args, 1)?,
            point(args, 2)?,
            num(args, 3)?,
            num(args, 4)?,
        ),
        FieldSpinSample => spin(
            point(args, 0)?,
            point(args, 1)?,
            point(args, 2)?,
            num(args, 3)?,
            num(args, 4)?,
        )?,
        FieldNoiseGradient => {
            let scale = num(args, 1)?;
            let p = point(args, 0)?.map(|v| v / scale);
            mul(gradient(p, num(args, 3)? as u64, false)?, num(args, 2)?)
        }
        FieldCurlNoise2d | FieldCurlNoise3d => curl(
            point(args, 0)?,
            num(args, 1)?,
            num(args, 2)?,
            num(args, 3)? as u64,
            kind == FieldCurlNoise2d,
        )?,
        FieldCurlTrajectory => return trajectory(args, cancel),
        FieldVectorArrow => {
            let p = point(args, 0)?;
            let q = checked(add(p, mul(point(args, 1)?, num(args, 2)?)))?;
            return if p == q {
                Ok(Vec::new())
            } else {
                Ok(vec![polyline(vec![p, q])])
            };
        }
        FieldCurlDeform => {
            let (scale, amplitude, seed) = (num(args, 1)?, num(args, 2)?, num(args, 3)? as u64);
            // map_shape rejects non-finite positions and never retains stale exact curves.
            let mapped = map_shape(
                shape(args)?,
                |p| match curl(p, scale, amplitude, seed, false) {
                    Ok(v) => add(p, v),
                    Err(_) => [f64::NAN; 3],
                },
                cancel,
            )?;
            return Ok(vec![mapped]);
        }
        BioLSystemPlant => {
            return plant(
                num(args, 0)? as usize,
                num(args, 1)?,
                num(args, 2)?.to_radians(),
                cancel,
            );
        }
        _ => return Err("場のノードが無効です。".into()),
    };
    Ok(vec![Value::Point(checked(vector)?)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charge_is_softened_and_changes_sign() {
        assert_eq!(charge([0.; 3], 100., 1.), [0.; 3]);
        let p = charge([2., 0., 0.], 1., 1.);
        assert!(p[0] > 0.);
        assert_eq!(p, mul(charge([2., 0., 0.], -1., 1.), -1.));
        assert_eq!(p[1], 0.);
        assert!((p[0] - 2. / 5f64.powf(1.5)).abs() < 1e-14);
    }

    #[test]
    fn line_charge_projects_to_segment_and_handles_degeneracy() {
        let p = [2., 1., 0.];
        let a = [0.; 3];
        let b = [4., 0., 0.];
        assert_eq!(line_charge(p, a, b, 1., 1.), charge([0., 1., 0.], 1., 1.));
        assert_eq!(line_charge(p, a, a, 1., 1.), charge(p, 1., 1.));
        assert_eq!(
            line_charge([5., 1., 0.], a, b, 1., 1.),
            charge([1., 1., 0.], 1., 1.)
        );
    }

    #[test]
    fn spin_is_tangential_and_rejects_zero_axis() {
        let p = [2., 0., 3.];
        let axis = [0., 0., 1.];
        let v = spin(p, [0.; 3], axis, 1., 10.).unwrap();
        assert_eq!(dot(p, v), 0.);
        assert_eq!(dot(axis, v), 0.);
        assert!(v[1] > 0.);
        assert!(spin(p, [0.; 3], [0.; 3], 1., 1.).is_err());
    }

    #[test]
    fn curl_is_seeded_and_discretely_divergence_free() {
        let p = [0.37, -0.51, 0.83];
        let v = curl(p, 1., 1., 42, false).unwrap();
        assert_eq!(v, curl(p, 1., 1., 42, false).unwrap());
        assert_ne!(v, curl(p, 1., 1., 43, false).unwrap());
        for planar in [true, false] {
            let mut divergence = 0.;
            for axis in 0..if planar { 2 } else { 3 } {
                let mut a = p;
                let mut b = p;
                a[axis] += H;
                b[axis] -= H;
                divergence += (curl(a, 1., 1., 42, planar).unwrap()[axis]
                    - curl(b, 1., 1., 42, planar).unwrap()[axis])
                    / (2. * H);
            }
            assert!(divergence.abs() < 1e-8, "{divergence}");
        }
        assert_eq!(curl(p, 1., 1., 42, true).unwrap()[2], 0.);
    }

    #[test]
    fn rk4_integrates_constant_velocity() {
        let f = |_| Ok([1., 2., 3.]);
        let next = rk4([0.; 3], 0.5, f).unwrap();
        assert_eq!(next, [0.5, 1., 1.5]);
        assert_eq!(rk4(next, -0.5, f).unwrap(), [0.; 3]);
    }

    #[test]
    fn plant_is_bounded_and_cancellable() {
        let values = plant(3, 2., 0.4, &|| false).unwrap();
        assert_eq!(values.len(), 125);
        for value in values {
            let Value::Curve(c) = value else {
                panic!("expected a segment");
            };
            assert_eq!(c.points.len(), 2);
            assert!((length(sub(c.points[1], c.points[0])) - 2.).abs() < 1e-10);
        }
        assert!(plant(3, 2., 0.4, &|| true).is_err());
    }

    #[test]
    fn invalid_parameters_and_budget_fail_before_generation() {
        let args = [Value::Number(6.), Value::Number(1.), Value::Number(25.)];
        let args = args.iter().collect::<Vec<_>>();
        assert!(estimate(NodeKind::BioLSystemPlant, &args).is_err());
        assert!(run_item(NodeKind::BioLSystemPlant, &args, &|| false).is_err());
        let args = [Value::Number(5.), Value::Number(1.), Value::Number(25.)];
        let args = args.iter().collect::<Vec<_>>();
        assert_eq!(
            estimate(NodeKind::BioLSystemPlant, &args).unwrap(),
            (6250, 3125)
        );
    }
}
