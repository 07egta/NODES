//! Standard Grasshopper-style components that were still missing: roots and powers,
//! more logic gates, polar points, polyline area and explode, and two transforms.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//! Every node works on one item at a time and uses only the existing value types.
use crate::engine::{as_curve, cancelled, cross, dot, map_affine_shape, num, shape, sub};
use crate::model::{Curve, DataType, NodeKind, NodeSpec, Value, g, i, n};
use std::sync::Arc;

const BIG: f64 = 1e12;
const EPS: f64 = 1e-12;

pub fn is_kind(kind: NodeKind) -> bool {
    use NodeKind::*;
    matches!(
        kind,
        MathSquareRoot
            | MathSquare
            | MathCube
            | MathCubeRoot
            | MathLn
            | MathLog10
            | GateNand
            | GateNor
            | GateXnor
            | DomainIncludes
            | PointPolar
            | PointCylindrical
            | CurveArea
            | CurveAreaCentroid
            | CurveExplode
            | OrientThreePoints
            | ApplyAffineMatrix
            | RotateDirection
            | ProjectToZ
            | OrientFrames
            | OrientDirectionAtPoints
            | ProjectPlane
            | ProjectAlongPlane
            | BoxMapAxisAligned
    ) || crate::gh_affine::is_kind(kind)
}

macro_rules! node_spec {
    ($label:literal, $category:literal, $description:literal, $keywords:literal, $out:expr, [$($input:expr),* $(,)?]) => {{
        static SPEC: NodeSpec = NodeSpec {
            label: $label,
            category: $category,
            description: $description,
            keywords: $keywords,
            inputs: &[$($input),*],
            output: $out,
        };
        Some(&SPEC)
    }};
}

pub fn spec(kind: NodeKind) -> Option<&'static NodeSpec> {
    use NodeKind::*;
    match kind {
        MathSquareRoot => node_spec!(
            "平方根",
            "数値",
            "値の平方根。負の数は実数にならないのでエラーにします。",
            "square root sqrt 平方根 ルート",
            DataType::Number,
            [n("x", "値", 4., 0., BIG, 0.01)]
        ),
        MathSquare => node_spec!(
            "二乗",
            "数値",
            "値を 2 回かけます。",
            "square power 二乗 平方",
            DataType::Number,
            [n("x", "値", 2., -BIG, BIG, 0.01)]
        ),
        MathCube => node_spec!(
            "三乗",
            "数値",
            "値を 3 回かけます。",
            "cube power 三乗 立方",
            DataType::Number,
            [n("x", "値", 2., -BIG, BIG, 0.01)]
        ),
        MathCubeRoot => node_spec!(
            "立方根",
            "数値",
            "値の立方根。負の数も扱えます。",
            "cube root cbrt 立方根",
            DataType::Number,
            [n("x", "値", 8., -BIG, BIG, 0.01)]
        ),
        MathLn => node_spec!(
            "自然対数",
            "数値",
            "底が e の対数。値は 0 より大きい数にします。",
            "ln natural log 自然対数",
            DataType::Number,
            [n("x", "値", 1., 0., BIG, 0.01)]
        ),
        MathLog10 => node_spec!(
            "常用対数",
            "数値",
            "底が 10 の対数。値は 0 より大きい数にします。",
            "log10 common log 常用対数",
            DataType::Number,
            [n("x", "値", 10., 0., BIG, 0.01)]
        ),
        GateNand => node_spec!(
            "論理 NAND",
            "数値",
            "A と B がどちらも 1 のときだけ 0、それ以外は 1。",
            "nand gate logic 論理 否定論理積",
            DataType::Number,
            [i("a", "A (0/1)", 1., 0., 1.), i("b", "B (0/1)", 1., 0., 1.)]
        ),
        GateNor => node_spec!(
            "論理 NOR",
            "数値",
            "A と B がどちらも 0 のときだけ 1、それ以外は 0。",
            "nor gate logic 論理 否定論理和",
            DataType::Number,
            [i("a", "A (0/1)", 0., 0., 1.), i("b", "B (0/1)", 0., 0., 1.)]
        ),
        GateXnor => node_spec!(
            "論理 XNOR",
            "数値",
            "A と B が同じなら 1、違えば 0。",
            "xnor gate logic equal 論理 一致",
            DataType::Number,
            [i("a", "A (0/1)", 1., 0., 1.), i("b", "B (0/1)", 1., 0., 1.)]
        ),
        DomainIncludes => node_spec!(
            "範囲に含まれるか",
            "数値",
            "値が最小と最大の間（両端を含む）なら 1、外なら 0。最小と最大が逆でも使えます。",
            "includes domain inside range 範囲 含む 内側",
            DataType::Number,
            [
                n("x", "値", 0.5, -BIG, BIG, 0.01),
                n("min", "最小", 0., -BIG, BIG, 0.01),
                n("max", "最大", 1., -BIG, BIG, 0.01)
            ]
        ),
        PointPolar => node_spec!(
            "極座標の点",
            "数値",
            "世界座標の原点を中心に、水平角（X 軸から反時計回り）・仰角・半径から点を作ります。ラジアン設定を 1 にすると Grasshopper と同じ角度単位を使えます。0 は従来の度です。任意平面の座標へは別途変換してください。",
            "point polar spherical azimuth elevation 極座標 球座標 角度",
            DataType::Point,
            [
                n("angle", "水平角 (度 / rad)", 0., -3600., 3600., 1.),
                n("elevation", "仰角 (度 / rad)", 0., -90., 90., 1.),
                n("radius", "半径", 10., 0., BIG, 0.1),
                i("radians", "ラジアン (0/1)", 0., 0., 1.)
            ]
        ),
        PointCylindrical => node_spec!(
            "円柱座標の点",
            "数値",
            "世界座標の原点を中心に、水平角・半径・高さ Z から点を作ります。ラジアン設定を 1 にすると Grasshopper と同じ角度単位を使えます。0 は従来の度です。任意平面の座標へは別途変換してください。",
            "point cylindrical polar angle radius height 円柱座標 角度",
            DataType::Point,
            [
                n("angle", "水平角 (度 / rad)", 0., -3600., 3600., 1.),
                n("radius", "半径", 10., 0., BIG, 0.1),
                n("height", "高さ Z", 0., -BIG, BIG, 0.1),
                i("radians", "ラジアン (0/1)", 0., 0., 1.)
            ]
        ),
        CurveArea => node_spec!(
            "曲線の面積",
            "曲線",
            "閉じた平面の曲線で囲まれた面積。曲線の表示用の点列（折れ線）から求めるので、なめらかな曲線では近似です。",
            "curve area polygon area 面積 閉曲線",
            DataType::Number,
            [g("curve", "曲線", DataType::Curve)]
        ),
        CurveAreaCentroid => node_spec!(
            "曲線の面積重心",
            "曲線",
            "閉じた平面の曲線で囲まれた面の重心。折れ線として計算します。",
            "area centroid center of mass 重心 面積重心 閉曲線",
            DataType::Point,
            [g("curve", "曲線", DataType::Curve)]
        ),
        CurveExplode => node_spec!(
            "曲線を分解",
            "曲線",
            "折れ線を実際の線分ごとに分けます。閉じた折れ線は最後の辺も出します。単一の滑らかな精密曲線は表示点で分割せず、そのまま返します。",
            "explode segments polyline break 分解 線分 折れ線",
            DataType::Curve,
            [g("curve", "曲線", DataType::Curve)]
        ),
        OrientThreePoints => node_spec!(
            "3点で座標系を合わせる",
            "変形",
            "元と先の3点を基準に形状を配置。0は剛体、1は3点すべてを一致させる三角形写像（法線方向の距離は維持）。",
            "orient 3pt three points triangle mapping trimap 座標系 三点",
            DataType::Geometry,
            [
                g("geometry", "形状", DataType::Geometry),
                g("a0", "元の原点", DataType::Point),
                g("a1", "元のX軸上の点", DataType::Point),
                g("a2", "元の平面上の点", DataType::Point),
                g("b0", "先の原点", DataType::Point),
                g("b1", "先のX軸上の点", DataType::Point),
                g("b2", "先の平面上の点", DataType::Point),
                i("fit", "三角形写像 (0/1)", 0., 0., 1.)
            ]
        ),
        ApplyAffineMatrix => node_spec!(
            "アフィン変換行列",
            "変形",
            "3行と平行移動で指定した4×4アフィン行列を適用。逆変換も可能。最終行は (0,0,0,1)。",
            "transform matrix affine inverse transformation 行列 逆変換",
            DataType::Geometry,
            [
                g("geometry", "形状", DataType::Geometry),
                g("row_x", "第1行 XYZ", DataType::Point),
                g("row_y", "第2行 XYZ", DataType::Point),
                g("row_z", "第3行 XYZ", DataType::Point),
                g("translation", "平行移動 XYZ", DataType::Point),
                i("inverse", "逆変換 (0/1)", 0., 0., 1.)
            ]
        ),
        RotateDirection => node_spec!(
            "向きを合わせて回転",
            "変形",
            "原点を中心に、元の向きが先の向きに重なるように回転します。向きは XYZ の成分で指定し、長さは使いません。",
            "rotate direction align vector orient 向き 回転 合わせる",
            DataType::Geometry,
            [
                g("geometry", "形状", DataType::Geometry),
                n("fx", "元の向き X", 0., -BIG, BIG, 0.1),
                n("fy", "元の向き Y", 0., -BIG, BIG, 0.1),
                n("fz", "元の向き Z", 1., -BIG, BIG, 0.1),
                n("tx", "先の向き X", 1., -BIG, BIG, 0.1),
                n("ty", "先の向き Y", 0., -BIG, BIG, 0.1),
                n("tz", "先の向き Z", 0., -BIG, BIG, 0.1)
            ]
        ),
        ProjectToZ => node_spec!(
            "水平面へ投影",
            "変形",
            "すべての点を、指定した高さ Z の水平面へ真上・真下から押しつぶします。",
            "project plane flatten xy z 投影 平面 平らにする",
            DataType::Geometry,
            [
                g("geometry", "形状", DataType::Geometry),
                n("z", "高さ Z", 0., -BIG, BIG, 0.1)
            ]
        ),
        OrientFrames => node_spec!(
            "座標系に合わせる",
            "変形",
            "元と先の原点・X方向・Y方向から右手座標系を作り、形状を剛体変換します。方向は XYZ の点として指定します。",
            "orient plane frame coordinate basis 座標系 配置 向き",
            DataType::Geometry,
            [
                g("geometry", "形状", DataType::Geometry),
                g("from", "元の原点", DataType::Point),
                g("from_x", "元の X 方向", DataType::Point),
                g("from_y", "元の Y 方向", DataType::Point),
                g("to", "先の原点", DataType::Point),
                g("to_x", "先の X 方向", DataType::Point),
                g("to_y", "先の Y 方向", DataType::Point)
            ]
        ),
        OrientDirectionAtPoints => node_spec!(
            "点と向きに合わせる",
            "変形",
            "元の点を先の点へ移動し、元の方向を先の方向に合わせて回転します。方向の長さは無視します。",
            "orient direction point vector rotate translate 点 方向 配置 回転",
            DataType::Geometry,
            [
                g("geometry", "形状", DataType::Geometry),
                g("from", "元の点", DataType::Point),
                g("from_direction", "元の方向", DataType::Point),
                g("to", "先の点", DataType::Point),
                g("to_direction", "先の方向", DataType::Point)
            ]
        ),
        ProjectPlane => node_spec!(
            "任意平面へ投影",
            "変形",
            "原点と法線で指定した平面に垂直投影します。面積がゼロになるメッシュはエラーです。",
            "project plane orthogonal perpendicular 平面 垂直 投影",
            DataType::Geometry,
            [
                g("geometry", "形状", DataType::Geometry),
                g("origin", "平面上の点", DataType::Point),
                g("normal", "法線方向", DataType::Point)
            ]
        ),
        ProjectAlongPlane => node_spec!(
            "方向を指定して平面へ投影",
            "変形",
            "指定方向の直線に沿って平面に投影します。平面に平行な方向はエラーです。",
            "project along direction oblique plane 斜め 方向 平面 投影",
            DataType::Geometry,
            [
                g("geometry", "形状", DataType::Geometry),
                g("origin", "平面上の点", DataType::Point),
                g("normal", "法線方向", DataType::Point),
                g("direction", "投影方向", DataType::Point)
            ]
        ),
        BoxMapAxisAligned => node_spec!(
            "直交箱から箱へ写す",
            "変形",
            "軸に平行な元の箱と先の箱をそれぞれ最小・最大の点で指定し、形状を軸別に拡大縮小して移動します。箱の外も線形に外挿します。",
            "box mapping axis aligned bounds scale translate 箱 写像 軸別 拡大",
            DataType::Geometry,
            [
                g("geometry", "形状", DataType::Geometry),
                g("from_min", "元の最小点", DataType::Point),
                g("from_max", "元の最大点", DataType::Point),
                g("to_min", "先の最小点", DataType::Point),
                g("to_max", "先の最大点", DataType::Point)
            ]
        ),
        _ => crate::gh_affine::spec(kind),
    }
}

fn number(v: f64) -> Result<Vec<Value>, String> {
    if v.is_finite() {
        Ok(vec![Value::Number(v)])
    } else {
        Err("計算結果が大きすぎます。".into())
    }
}

fn point(p: [f64; 3]) -> Result<Vec<Value>, String> {
    if p.iter().all(|v| v.is_finite()) {
        Ok(vec![Value::Point(p)])
    } else {
        Err("計算結果が大きすぎます。".into())
    }
}

fn flag(v: bool) -> Result<Vec<Value>, String> {
    number(if v { 1. } else { 0. })
}

fn bit(v: f64) -> Result<bool, String> {
    if v == 0. {
        Ok(false)
    } else if v == 1. {
        Ok(true)
    } else {
        Err("論理値は 0 または 1 です。".into())
    }
}

fn curve_of<'a>(a: &[&'a Value]) -> Result<&'a Arc<Curve>, String> {
    match a.first().copied() {
        Some(Value::Curve(c)) => Ok(c),
        _ => Err("曲線を接続してください。".into()),
    }
}

fn closed_points(c: &Curve) -> Result<&[[f64; 3]], String> {
    if !c.closed || c.points.len() < 3 {
        return Err("閉じた曲線（3 点以上）を接続してください。".into());
    }
    Ok(&c.points)
}

/// Half the sum of cross products: the vector area of a closed polygon.
fn area_vector(points: &[[f64; 3]]) -> [f64; 3] {
    let origin = points[0];
    let mut sum = [0.; 3];
    for (index, p) in points.iter().enumerate() {
        let q = points[(index + 1) % points.len()];
        // Local coordinates avoid cancellation of large world-space products.
        let c = cross(sub(*p, origin), sub(q, origin));
        sum = [sum[0] + c[0], sum[1] + c[1], sum[2] + c[2]];
    }
    sum.map(|v| v * 0.5)
}

fn length(v: [f64; 3]) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}

/// Rotation (axis, cos, sin) that carries direction `from` onto direction `to`.
fn alignment(from: [f64; 3], to: [f64; 3]) -> Result<([f64; 3], f64, f64), String> {
    let f = unit(from)?;
    let t = unit(to)?;
    let axis = cross(f, t);
    let sin = length(axis);
    let cos = dot(f, t).clamp(-1., 1.);
    if sin > 8. * f64::EPSILON {
        return Ok((axis.map(|v| v / sin), cos, sin));
    }
    if cos > 0. {
        return Ok(([0., 0., 1.], 1., 0.));
    }
    // Opposite directions: turn half a circle about any axis perpendicular to `f`.
    let helper = if f[0].abs() < 0.9 {
        [1., 0., 0.]
    } else {
        [0., 1., 0.]
    };
    let perpendicular = cross(f, helper);
    let l = length(perpendicular);
    Ok((perpendicular.map(|v| v / l), -1., 0.))
}

fn point_arg(a: &[&Value], index: usize) -> Result<[f64; 3], String> {
    match a.get(index).copied() {
        Some(Value::Point(p)) if crate::engine::finite_point(*p) => Ok(*p),
        _ => Err("有限な XYZ の点または方向を接続してください。".into()),
    }
}

fn unit(v: [f64; 3]) -> Result<[f64; 3], String> {
    // Normalize by the largest component first, so direction magnitude
    // does not impose an arbitrary model-unit cutoff or overflow the norm.
    if v.iter().any(|x| !x.is_finite()) {
        return Err("方向が無効です。".into());
    }
    let scale = v.into_iter().map(f64::abs).fold(0., f64::max);
    if scale == 0. {
        return Err("方向の長さが 0 です。".into());
    }
    let scaled = v.map(|x| x / scale);
    let norm = length(scaled);
    Ok(scaled.map(|x| x / norm))
}

/// Orthonormal right-handed frame. The Y hint chooses the orientation about X.
fn frame(x: [f64; 3], y: [f64; 3]) -> Result<[[f64; 3]; 3], String> {
    let x = unit(x)?;
    let perpendicular = cross(x, unit(y)?);
    if length(perpendicular) <= EPS {
        return Err("座標系の2方向が平行またはほぼ平行です。".into());
    }
    let z = unit(perpendicular)?;
    Ok([x, cross(z, x), z])
}

/// A row-major linear matrix; translations are applied separately.
type Matrix3 = [[f64; 3]; 3];

/// Invert row-normalized coefficients to avoid overflow/underflow in the
/// determinant. The determinant of the normalized rows has the original sign.
fn inverse_linear(rows: Matrix3) -> Result<(Matrix3, bool), String> {
    let scales = rows.map(|row| row.into_iter().map(f64::abs).fold(0., f64::max));
    if scales.iter().any(|s| !s.is_finite() || *s == 0.) {
        return Err("変換行列の行がゼロまたは無効です。".into());
    }
    let normalized: Matrix3 = std::array::from_fn(|j| rows[j].map(|x| x / scales[j]));
    let cofactors = [
        cross(normalized[1], normalized[2]),
        cross(normalized[2], normalized[0]),
        cross(normalized[0], normalized[1]),
    ];
    let det = dot(normalized[0], cofactors[0]);
    if !det.is_finite() || det.abs() <= EPS {
        return Err("変換行列が特異またはほぼ特異です。".into());
    }
    let inverse: Matrix3 =
        std::array::from_fn(|j| std::array::from_fn(|k| (cofactors[k][j] / det) / scales[k]));
    if inverse.iter().flatten().any(|x| !x.is_finite()) {
        return Err("逆変換行列を有限値で表せません。".into());
    }
    Ok((inverse, det < 0.))
}

fn orient_point(
    p: [f64; 3],
    from: [f64; 3],
    to: [f64; 3],
    source: Matrix3,
    target: Matrix3,
    fit: Option<[[f64; 2]; 2]>,
) -> [f64; 3] {
    let mut q = source.map(|axis| dot(sub(p, from), axis));
    if let Some(m) = fit {
        q = [m[0][0] * q[0] + m[0][1] * q[1], m[1][1] * q[1], q[2]];
    }
    std::array::from_fn(|j| to[j] + q[0] * target[0][j] + q[1] * target[1][j] + q[2] * target[2][j])
}

/// Correct triangle orientation after reflection. Mesh normals are derived
/// from winding in NODES; do not introduce or approximate stored normals.
fn map_matrix_shape(
    v: &Value,
    f: impl Fn([f64; 3]) -> [f64; 3],
    reflected: bool,
    stop: &dyn Fn() -> bool,
) -> Result<Value, String> {
    let mut out = map_affine_shape(v, f, stop)?;
    if reflected && let Value::Mesh(mesh) = &mut out {
        for chunk in Arc::make_mut(mesh).triangles.chunks_mut(512) {
            cancelled(stop)?;
            for face in chunk {
                face.swap(1, 2);
            }
        }
    }
    Ok(out)
}

pub fn run_item(
    kind: NodeKind,
    a: &[&Value],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    use NodeKind::*;
    cancelled(stop)?;
    let x = || num(a, 0);
    let y = || num(a, 1);
    match kind {
        MathSquareRoot => {
            let v = x()?;
            if v < 0. {
                return Err("負の数の平方根は実数ではありません。".into());
            }
            number(v.sqrt())
        }
        MathSquare => number(x()? * x()?),
        MathCube => {
            let v = x()?;
            number(v * v * v)
        }
        MathCubeRoot => number(x()?.cbrt()),
        MathLn => {
            let v = x()?;
            if v <= 0. {
                return Err("対数の値は 0 より大きい数にしてください。".into());
            }
            number(v.ln())
        }
        MathLog10 => {
            let v = x()?;
            if v <= 0. {
                return Err("対数の値は 0 より大きい数にしてください。".into());
            }
            number(v.log10())
        }
        GateNand => {
            let (a, b) = (bit(x()?)?, bit(y()?)?);
            flag(!(a && b))
        }
        GateNor => {
            let (a, b) = (bit(x()?)?, bit(y()?)?);
            flag(!(a || b))
        }
        GateXnor => flag(bit(x()?)? == bit(y()?)?),
        DomainIncludes => {
            let (v, p, q) = (x()?, y()?, num(a, 2)?);
            flag((p.min(q)..=p.max(q)).contains(&v))
        }
        PointPolar => {
            let radians = a.get(3).map_or(Ok(false), |v| bit(v.number()?))?;
            let angle = if radians { x()? } else { x()?.to_radians() };
            let elevation = if radians { y()? } else { y()?.to_radians() };
            let radius = num(a, 2)?;
            point([
                radius * elevation.cos() * angle.cos(),
                radius * elevation.cos() * angle.sin(),
                radius * elevation.sin(),
            ])
        }
        PointCylindrical => {
            let radians = a.get(3).map_or(Ok(false), |v| bit(v.number()?))?;
            let angle = if radians { x()? } else { x()?.to_radians() };
            let (radius, height) = (y()?, num(a, 2)?);
            point([radius * angle.cos(), radius * angle.sin(), height])
        }
        CurveArea => {
            let c = curve_of(a)?;
            let points = closed_points(c)?;
            number(length(area_vector(points)))
        }
        CurveAreaCentroid => {
            let c = curve_of(a)?;
            let points = closed_points(c)?;
            let normal = area_vector(points);
            let l = length(normal);
            if l < EPS {
                return Err("面積が 0 です。平面上の閉じた曲線を接続してください。".into());
            }
            let unit = normal.map(|v| v / l);
            let origin = points[0];
            let mut total = 0.;
            let mut sum = [0.; 3];
            for pair in points.windows(2) {
                cancelled(stop)?;
                let t = dot(cross(sub(pair[0], origin), sub(pair[1], origin)), unit) * 0.5;
                total += t;
                for (k, slot) in sum.iter_mut().enumerate() {
                    *slot += ((pair[0][k] - origin[k]) + (pair[1][k] - origin[k])) / 3. * t;
                }
            }
            if total.abs() < EPS {
                return Err("面積が 0 です。平面上の閉じた曲線を接続してください。".into());
            }
            point(std::array::from_fn(|k| origin[k] + sum[k] / total))
        }
        CurveExplode => {
            let c = curve_of(a)?;
            let mut out = Vec::new();
            if let Some(gm) = &c.geometry {
                if !gm.as_nurbs().is_some_and(|n| n.degree() == 1) {
                    return Ok(vec![Value::Curve(Arc::clone(c))]);
                }
                // Display samples are not topological vertices. Use the active
                // knot intervals (also correct for reversed and trimmed curves).
                let breaks = gm.breaks();
                for pair in breaks.windows(2) {
                    cancelled(stop)?;
                    let p = gm.point(pair[0])?;
                    let q = gm.point(pair[1])?;
                    if p != q {
                        out.extend(as_curve(vec![p, q], false)?);
                    }
                }
            } else {
                let points = &c.points;
                if points.iter().any(|p| !p.iter().all(|v| v.is_finite())) {
                    return Err("曲線の座標が無効です。".into());
                }
                if points.len() > crate::model::MAX_ITEMS + 1 {
                    return Err("分解する点が多すぎます。".into());
                }
                let mut push = |p: [f64; 3], q: [f64; 3]| -> Result<(), String> {
                    if p != q {
                        out.extend(as_curve(vec![p, q], false)?);
                    }
                    Ok(())
                };
                for pair in points.windows(2) {
                    cancelled(stop)?;
                    push(pair[0], pair[1])?;
                }
                if c.closed
                    && let (Some(last), Some(first)) = (points.last(), points.first())
                {
                    push(*last, *first)?;
                }
            }
            if out.is_empty() {
                return Err("分解できる長さのある辺がありません。".into());
            }
            if out.len() > crate::model::MAX_ITEMS {
                return Err("分解結果が多すぎます。".into());
            }
            Ok(out)
        }
        OrientThreePoints => {
            let from = point_arg(a, 1)?;
            let to = point_arg(a, 4)?;
            let ax = sub(point_arg(a, 2)?, from);
            let ay = sub(point_arg(a, 3)?, from);
            let bx = sub(point_arg(a, 5)?, to);
            let by = sub(point_arg(a, 6)?, to);
            let source = frame(ax, ay)?;
            let target = frame(bx, by)?;
            let fit = if bit(num(a, 7)?)? {
                let sx = length(ax);
                let sy = dot(ay, source[1]);
                let tx = length(bx);
                let ty = dot(by, target[1]);
                let xx = tx / sx;
                let xy = (dot(by, target[0]) - xx * dot(ay, source[0])) / sy;
                let yy = ty / sy;
                if !xx.is_finite() || !xy.is_finite() || !yy.is_finite() || xx <= 0. || yy <= 0. {
                    return Err("三角形写像の倍率を有限の正値で表せません。".into());
                }
                Some([[xx, xy], [0., yy]])
            } else {
                None
            };
            let transform = |p| orient_point(p, from, to, source, target, fit);
            Ok(vec![map_affine_shape(shape(a)?, transform, stop)?])
        }
        ApplyAffineMatrix => {
            let rows = [point_arg(a, 1)?, point_arg(a, 2)?, point_arg(a, 3)?];
            let translation = point_arg(a, 4)?;
            let invert = bit(num(a, 5)?)?;
            let (inverse, reflected) = inverse_linear(rows)?;
            let transform = |p| {
                if invert {
                    inverse.map(|row| dot(row, sub(p, translation)))
                } else {
                    std::array::from_fn(|j| dot(rows[j], p) + translation[j])
                }
            };
            Ok(vec![map_matrix_shape(
                shape(a)?,
                transform,
                reflected,
                stop,
            )?])
        }
        RotateDirection => {
            let from = [num(a, 1)?, num(a, 2)?, num(a, 3)?];
            let to = [num(a, 4)?, num(a, 5)?, num(a, 6)?];
            let (k, cos, sin) = alignment(from, to)?;
            let rotate = move |p: [f64; 3]| {
                let kp = cross(k, p);
                let along = dot(k, p) * (1. - cos);
                [
                    p[0] * cos + kp[0] * sin + k[0] * along,
                    p[1] * cos + kp[1] * sin + k[1] * along,
                    p[2] * cos + kp[2] * sin + k[2] * along,
                ]
            };
            Ok(vec![map_affine_shape(shape(a)?, rotate, stop)?])
        }
        ProjectToZ => {
            let z = y()?;
            Ok(vec![map_affine_shape(
                shape(a)?,
                move |p| [p[0], p[1], z],
                stop,
            )?])
        }
        OrientFrames => {
            let from = point_arg(a, 1)?;
            let source = frame(point_arg(a, 2)?, point_arg(a, 3)?)?;
            let to = point_arg(a, 4)?;
            let target = frame(point_arg(a, 5)?, point_arg(a, 6)?)?;
            let transform = |p| orient_point(p, from, to, source, target, None);
            Ok(vec![map_affine_shape(shape(a)?, transform, stop)?])
        }
        OrientDirectionAtPoints => {
            let from = point_arg(a, 1)?;
            let to = point_arg(a, 3)?;
            let (axis, cos, sin) = alignment(point_arg(a, 2)?, point_arg(a, 4)?)?;
            let transform = |p| {
                let local = sub(p, from);
                let perpendicular = cross(axis, local);
                let along = dot(axis, local) * (1. - cos);
                std::array::from_fn(|j| {
                    to[j] + local[j] * cos + perpendicular[j] * sin + axis[j] * along
                })
            };
            Ok(vec![map_affine_shape(shape(a)?, transform, stop)?])
        }
        ProjectPlane | ProjectAlongPlane => {
            let origin = point_arg(a, 1)?;
            let normal = unit(point_arg(a, 2)?)?;
            let direction = if kind == ProjectPlane {
                normal
            } else {
                unit(point_arg(a, 3)?)?
            };
            let denom = dot(normal, direction);
            if denom.abs() < EPS {
                return Err("投影方向が平面と平行です。".into());
            }
            let transform = |p| {
                let t = dot(normal, sub(origin, p)) / denom;
                std::array::from_fn(|j| p[j] + t * direction[j])
            };
            Ok(vec![map_affine_shape(shape(a)?, transform, stop)?])
        }
        BoxMapAxisAligned => {
            let from = point_arg(a, 1)?;
            let from_size = sub(point_arg(a, 2)?, from);
            let to = point_arg(a, 3)?;
            let to_size = sub(point_arg(a, 4)?, to);
            if from_size.iter().chain(to_size.iter()).any(|&v| v <= EPS) {
                return Err("箱の各軸の長さを正にしてください。".into());
            }
            let transform = |p: [f64; 3]| {
                std::array::from_fn(|j| to[j] + (p[j] - from[j]) / from_size[j] * to_size[j])
            };
            Ok(vec![map_affine_shape(shape(a)?, transform, stop)?])
        }
        _ => crate::gh_affine::run_item(kind, a, stop),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(kind: NodeKind, values: &[Value]) -> Result<Vec<Value>, String> {
        let refs: Vec<&Value> = values.iter().collect();
        run_item(kind, &refs, &|| false)
    }
    fn nums(values: &[f64]) -> Vec<Value> {
        values.iter().map(|v| Value::Number(*v)).collect()
    }
    fn one(result: Result<Vec<Value>, String>) -> f64 {
        match result.as_deref() {
            Ok([Value::Number(v)]) => *v,
            _ => f64::NAN,
        }
    }
    fn square() -> Value {
        Value::Curve(Arc::new(Curve {
            points: vec![[0., 0., 0.], [4., 0., 0.], [4., 2., 0.], [0., 2., 0.]],
            closed: true,
            geometry: None,
        }))
    }

    #[test]
    fn every_kind_has_a_spec_and_nothing_else_does() {
        for kind in NodeKind::all() {
            assert_eq!(is_kind(*kind), spec(*kind).is_some(), "{kind:?}");
        }
    }

    #[test]
    fn powers_roots_and_logs() {
        assert_eq!(one(run(NodeKind::MathSquareRoot, &nums(&[9.]))), 3.);
        assert!(run(NodeKind::MathSquareRoot, &nums(&[-1.])).is_err());
        assert_eq!(one(run(NodeKind::MathSquare, &nums(&[-3.]))), 9.);
        assert_eq!(one(run(NodeKind::MathCube, &nums(&[-2.]))), -8.);
        assert!((one(run(NodeKind::MathCubeRoot, &nums(&[-27.]))) + 3.).abs() < 1e-12);
        assert!((one(run(NodeKind::MathLn, &nums(&[std::f64::consts::E]))) - 1.).abs() < 1e-12);
        assert!((one(run(NodeKind::MathLog10, &nums(&[1000.]))) - 3.).abs() < 1e-12);
        assert!(run(NodeKind::MathLn, &nums(&[0.])).is_err());
    }

    #[test]
    fn gates_and_range_test() {
        assert_eq!(one(run(NodeKind::GateNand, &nums(&[1., 1.]))), 0.);
        assert_eq!(one(run(NodeKind::GateNand, &nums(&[1., 0.]))), 1.);
        assert_eq!(one(run(NodeKind::GateNor, &nums(&[0., 0.]))), 1.);
        assert_eq!(one(run(NodeKind::GateNor, &nums(&[0., 1.]))), 0.);
        assert_eq!(one(run(NodeKind::GateXnor, &nums(&[0., 0.]))), 1.);
        assert_eq!(one(run(NodeKind::GateXnor, &nums(&[1., 0.]))), 0.);
        assert!(run(NodeKind::GateNand, &nums(&[2., 0.])).is_err());
        assert_eq!(one(run(NodeKind::DomainIncludes, &nums(&[1., 0., 1.]))), 1.);
        assert_eq!(one(run(NodeKind::DomainIncludes, &nums(&[1., 2., 0.]))), 1.);
        assert_eq!(one(run(NodeKind::DomainIncludes, &nums(&[3., 0., 1.]))), 0.);
    }

    #[test]
    fn polar_and_cylindrical_points() {
        let near = |got: Result<Vec<Value>, String>, want: [f64; 3]| match got.as_deref() {
            Ok([Value::Point(p)]) => p.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-9),
            _ => false,
        };
        assert!(near(
            run(NodeKind::PointPolar, &nums(&[90., 0., 2.])),
            [0., 2., 0.]
        ));
        assert!(near(
            run(NodeKind::PointPolar, &nums(&[0., 90., 2.])),
            [0., 0., 2.]
        ));
        assert!(near(
            run(NodeKind::PointCylindrical, &nums(&[180., 3., 5.])),
            [-3., 0., 5.]
        ));
    }

    #[test]
    fn polar_coordinate_angle_units_preserve_legacy_inputs() {
        use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

        let near = |got: Result<Vec<Value>, String>, want: [f64; 3]| match got.as_deref() {
            Ok([Value::Point(p)]) => p.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-9),
            _ => false,
        };
        let polar = NodeKind::PointPolar;
        let cylinder = NodeKind::PointCylindrical;
        assert!(near(
            run(polar, &nums(&[FRAC_PI_2, 0., 2., 1.])),
            [0., 2., 0.]
        ));
        assert!(near(
            run(polar, &nums(&[0., FRAC_PI_4, 2., 1.])),
            [2f64.sqrt(), 0., 2f64.sqrt()]
        ));
        assert!(near(run(cylinder, &nums(&[PI, 3., 5., 1.])), [-3., 0., 5.]));
        assert!(near(
            run(cylinder, &nums(&[180., 3., 5., 0.])),
            [-3., 0., 5.]
        ));
        for kind in [polar, cylinder] {
            let spec = spec(kind).unwrap();
            assert_eq!(spec.inputs[3].key, "radians");
            assert_eq!(spec.inputs[3].default, Some(0.));
            assert!(run(kind, &nums(&[0., 1., 2., 0.5])).is_err());
            assert!(run(kind, &nums(&[0., 1., 2., 2.])).is_err());
        }
    }

    #[test]
    fn polygon_area_centroid_and_explode() {
        let c = [square()];
        assert!((one(run(NodeKind::CurveArea, &c)) - 8.).abs() < 1e-12);
        match run(NodeKind::CurveAreaCentroid, &c).as_deref() {
            Ok([Value::Point(p)]) => {
                assert!((p[0] - 2.).abs() < 1e-9 && (p[1] - 1.).abs() < 1e-9 && p[2].abs() < 1e-9);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(run(NodeKind::CurveExplode, &c).map(|v| v.len()), Ok(4));
        let open = Value::Curve(Arc::new(Curve {
            points: vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 0.]],
            closed: false,
            geometry: None,
        }));
        assert!(run(NodeKind::CurveArea, std::slice::from_ref(&open)).is_err());
        assert_eq!(
            run(NodeKind::CurveExplode, std::slice::from_ref(&open)).map(|v| v.len()),
            Ok(2)
        );
    }

    #[test]
    fn alignment_carries_one_direction_onto_the_other() {
        for (from, to) in [
            ([0., 0., 1.], [1., 0., 0.]),
            ([1., 2., 3.], [-3., 0.5, 2.]),
            ([0., 0., 1.], [0., 0., -1.]),
            ([1., 0., 0.], [5., 0., 0.]),
        ] {
            let (k, cos, sin) = alignment(from, to).unwrap_or(([0.; 3], 1., 0.));
            let kp = cross(k, from);
            let along = dot(k, from) * (1. - cos);
            let r = [
                from[0] * cos + kp[0] * sin + k[0] * along,
                from[1] * cos + kp[1] * sin + k[1] * along,
                from[2] * cos + kp[2] * sin + k[2] * along,
            ];
            let (lr, lt) = (length(r), length(to));
            let ok = (0..3).all(|j| (r[j] / lr - to[j] / lt).abs() < 1e-9);
            assert!(ok, "{from:?} -> {to:?} gave {r:?}");
        }
        assert!(alignment([0.; 3], [1., 0., 0.]).is_err());
    }

    #[test]
    fn projection_flattens_a_point_cloud_curve() {
        let lifted = Value::Curve(Arc::new(Curve {
            points: vec![[0., 0., 3.], [1., 1., 5.]],
            closed: false,
            geometry: None,
        }));
        let result = run(NodeKind::ProjectToZ, &[lifted, Value::Number(1.)]);
        match result.as_deref() {
            Ok([Value::Curve(c)]) => assert!(c.points.iter().all(|p| p[2] == 1.)),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn orient_frames_maps_source_origin_and_axes() {
        let args = [
            Value::Point([2., 2., 3.]),
            Value::Point([1., 2., 3.]),
            Value::Point([1., 0., 0.]),
            Value::Point([0., 1., 0.]),
            Value::Point([10., 20., 30.]),
            Value::Point([0., 2., 0.]),
            Value::Point([-3., 1., 0.]),
        ];
        assert_eq!(
            run(NodeKind::OrientFrames, &args),
            Ok(vec![Value::Point([10., 21., 30.])])
        );
        let mut bad = args;
        bad[6] = Value::Point([0., 1., 0.]);
        assert!(run(NodeKind::OrientFrames, &bad).is_err());
    }

    #[test]
    fn orient_direction_at_points_handles_opposite_vectors() {
        let args = [
            Value::Point([2., 0., 0.]),
            Value::Point([1., 0., 0.]),
            Value::Point([5., 0., 0.]),
            Value::Point([10., 0., 0.]),
            Value::Point([-2., 0., 0.]),
        ];
        assert_eq!(
            run(NodeKind::OrientDirectionAtPoints, &args),
            Ok(vec![Value::Point([9., 0., 0.])])
        );
        let mut bad = args;
        bad[2] = Value::Point([0.; 3]);
        assert!(run(NodeKind::OrientDirectionAtPoints, &bad).is_err());
    }

    #[test]
    fn arbitrary_plane_and_direction_projection() {
        let mut args = [
            Value::Point([5., 4., 3.]),
            Value::Point([2., 0., 0.]),
            Value::Point([2., 0., 0.]),
            Value::Point([1., 1., 0.]),
        ];
        assert_eq!(
            run(NodeKind::ProjectPlane, &args[..3]),
            Ok(vec![Value::Point([2., 4., 3.])])
        );
        match run(NodeKind::ProjectAlongPlane, &args).as_deref() {
            Ok([Value::Point(p)]) => {
                assert!(length(sub(*p, [2., 1., 3.])) < 1e-12);
            }
            other => panic!("unexpected {other:?}"),
        }
        args[3] = Value::Point([0., 1., 0.]);
        assert!(run(NodeKind::ProjectAlongPlane, &args).is_err());
    }

    #[test]
    fn box_map_scales_and_translates_without_clamping() {
        let mut args = [
            Value::Point([1., 2., 6.]),
            Value::Point([0.; 3]),
            Value::Point([2., 4., 4.]),
            Value::Point([10., 20., 30.]),
            Value::Point([14., 28., 34.]),
        ];
        assert_eq!(
            run(NodeKind::BoxMapAxisAligned, &args),
            Ok(vec![Value::Point([12., 24., 36.])])
        );
        args[2] = Value::Point([0., 4., 4.]);
        assert!(run(NodeKind::BoxMapAxisAligned, &args).is_err());
        let refs: Vec<&Value> = args.iter().collect();
        assert!(run_item(NodeKind::BoxMapAxisAligned, &refs, &|| true).is_err());
    }
}
