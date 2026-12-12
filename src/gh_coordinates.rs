//! Quaternion rotations and coordinate adapters for NODES.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//! Quaternion branches contain exactly four numbers, [w, x, y, z].
//! Right-handed active rotations, Hamilton product, angles in degrees.
use crate::engine::{cancelled, cross, dot, finite_point, num};
use crate::model::{DataType, NodeKind as K, NodeSpec, Value, g, i, n};

type Q = [f64; 4];
type P = [f64; 3];
const BIG: f64 = 1e12;

pub fn is_list_kind(kind: K) -> bool {
    matches!(
        kind,
        K::QuaternionCoefficients
            | K::QuaternionAxisAngle
            | K::QuaternionYawPitchRoll
            | K::QuaternionUnitize
            | K::QuaternionInverse
            | K::QuaternionMultiply
            | K::QuaternionSlerp
            | K::QuaternionDistance
            | K::QuaternionRotatePoints
            | K::QuaternionToYawPitchRoll
    )
}

pub fn is_item_kind(kind: K) -> bool {
    matches!(
        kind,
        K::PointToCylindrical | K::PointToSpherical | K::PlaneEquationAxis
    )
}

pub fn is_kind(kind: K) -> bool {
    is_list_kind(kind) || is_item_kind(kind)
}

pub fn input_is_list(kind: K, index: usize) -> bool {
    match kind {
        K::QuaternionMultiply
        | K::QuaternionSlerp
        | K::QuaternionDistance
        | K::QuaternionRotatePoints => index < 2,
        K::QuaternionUnitize | K::QuaternionInverse | K::QuaternionToYawPitchRoll => index == 0,
        _ => false,
    }
}

macro_rules! spec {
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

pub fn spec(kind: K) -> Option<&'static NodeSpec> {
    use DataType::{Number, Point};
    match kind {
        K::QuaternionCoefficients => spec!(
            "四元数の生成",
            "数値",
            "枝ごとに [w,x,y,z] の4数値を作ります。単位化は別ノードです。",
            "quaternion from coefficients hamilton 四元数 係数",
            Number,
            [
                n("w", "W", 1., -BIG, BIG, 0.01),
                n("x", "X", 0., -BIG, BIG, 0.01),
                n("y", "Y", 0., -BIG, BIG, 0.01),
                n("z", "Z", 0., -BIG, BIG, 0.01)
            ]
        ),
        K::QuaternionAxisAngle => spec!(
            "軸と角度から四元数",
            "数値",
            "右手系の回転軸と角度（度）から単位四元数 [w,x,y,z] を作ります。",
            "quaternion from rotation axis angle 四元数 軸角",
            Number,
            [
                g("axis", "回転軸 XYZ", Point),
                n("angle", "角度 (度)", 90., -3600., 3600., 1.)
            ]
        ),
        K::QuaternionYawPitchRoll => spec!(
            "Yaw Pitch Roll から四元数",
            "数値",
            "度で指定する右手系回転。Rz(yaw) Ry(pitch) Rx(roll) の順で合成します。",
            "quaternion euler yaw pitch roll オイラー角 姿勢",
            Number,
            [
                n("yaw", "Yaw Z (度)", 0., -3600., 3600., 1.),
                n("pitch", "Pitch Y (度)", 0., -3600., 3600., 1.),
                n("roll", "Roll X (度)", 0., -3600., 3600., 1.)
            ]
        ),
        K::QuaternionUnitize => spec!(
            "四元数の単位化",
            "数値",
            "各枝の4係数のノルムを1にします。ゼロはエラーです。",
            "quaternion unitise unitize normalize 四元数 正規化",
            Number,
            [g("q", "四元数 [w,x,y,z]", Number)]
        ),
        K::QuaternionInverse => spec!(
            "四元数の逆元",
            "数値",
            "非ゼロ四元数の逆元を返します。単位四元数に限りません。",
            "quaternion inverse invert conjugate 四元数 逆元",
            Number,
            [g("q", "四元数 [w,x,y,z]", Number)]
        ),
        K::QuaternionMultiply => spec!(
            "四元数の積",
            "数値",
            "Hamilton積 A×B。単位回転では先にB、次にAを適用します。",
            "quaternion multiply hamilton product composition 四元数 積 合成",
            Number,
            [g("a", "A [w,x,y,z]", Number), g("b", "B [w,x,y,z]", Number)]
        ),
        K::QuaternionSlerp => spec!(
            "四元数 SLERP",
            "数値",
            "2姿勢を最短回転経路で球面線形補間します。tは0～1。",
            "quaternion slerp spherical interpolation 四元数 補間",
            Number,
            [
                g("a", "A [w,x,y,z]", Number),
                g("b", "B [w,x,y,z]", Number),
                n("t", "補間率", 0.5, 0., 1., 0.01)
            ]
        ),
        K::QuaternionDistance => spec!(
            "四元数の回転距離",
            "数値",
            "2姿勢の最短回転角を0～180度で返します。qと-qは同一姿勢です。",
            "quaternion angular distance rotation 四元数 距離 角度",
            Number,
            [g("a", "A [w,x,y,z]", Number), g("b", "B [w,x,y,z]", Number)]
        ),
        K::QuaternionRotatePoints => spec!(
            "四元数で点群を回転",
            "変形",
            "各枝の四元数を単位化し、世界原点を中心に同じ枝の点を右手系で回転します。",
            "rotate points quaternion rotation 四元数 回転 点群",
            Point,
            [
                g("q", "四元数 [w,x,y,z]", Number),
                g("points", "点のリスト", Point)
            ]
        ),
        K::QuaternionToYawPitchRoll => spec!(
            "四元数から Yaw Pitch Roll",
            "数値",
            "XYZにYaw/Pitch/Roll（度）を格納。ジンバルロック時はRoll=0の等価姿勢を返します。",
            "quaternion extract yaw pitch roll euler 四元数 オイラー角",
            Point,
            [g("q", "四元数 [w,x,y,z]", Number)]
        ),
        K::PointToCylindrical => spec!(
            "点から円柱座標",
            "数値",
            "XYZを (水平角[度], 半径, 高さZ) に変換します。Z軸上の水平角は0。",
            "cartesian to cylindrical coordinates inverse 円柱 座標",
            Point,
            [g("point", "点 XYZ", Point)]
        ),
        K::PointToSpherical => spec!(
            "点から球面座標",
            "数値",
            "XYZを (水平角[度], 仰角[度], 半径) に変換します。原点の角度は0。",
            "cartesian to spherical coordinates inverse polar 球面 極座標",
            Point,
            [g("point", "点 XYZ", Point)]
        ),
        K::PlaneEquationAxis => spec!(
            "平面方程式から座標軸",
            "数値",
            "ax+by+cz+d=0 の平面の原点または右手系単位軸を返します。原点は世界原点からの最近点です。",
            "plane from equation hesse normal frame 平面 方程式 座標軸",
            Point,
            [
                n("a", "A", 0., -BIG, BIG, 0.01),
                n("b", "B", 0., -BIG, BIG, 0.01),
                n("c", "C", 1., -BIG, BIG, 0.01),
                n("d", "D", 0., -BIG, BIG, 0.01),
                i("component", "0:原点 1:X 2:Y 3:Z", 0., 0., 3.)
            ]
        ),
        _ => None,
    }
}

fn unit<const N: usize>(v: [f64; N]) -> Result<[f64; N], String> {
    if !v.iter().all(|x| x.is_finite()) {
        return Err("有限の係数が必要です。".into());
    }
    let max = v.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    if max == 0. {
        return Err("ゼロの軸または四元数は単位化できません。".into());
    }
    let s = v.map(|x| x / max);
    let norm = s.iter().map(|x| x * x).sum::<f64>().sqrt();
    Ok(s.map(|x| x / norm))
}

fn qdot(a: Q, b: Q) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn mul(a: Q, b: Q) -> Q {
    let [w, x, y, z] = a;
    let [s, i, j, k] = b;
    [
        w * s - x * i - y * j - z * k,
        w * i + x * s + y * k - z * j,
        w * j - x * k + y * s + z * i,
        w * k + x * j - y * i + z * s,
    ]
}

fn inverse(q: Q) -> Result<Q, String> {
    let max = q.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    if max == 0. || !q.iter().all(|x| x.is_finite()) {
        return Err("非ゼロの有限な四元数が必要です。".into());
    }
    let s = q.map(|x| x / max);
    let norm2 = qdot(s, s);
    Ok([s[0], -s[1], -s[2], -s[3]].map(|x| (x / norm2) / max))
}

fn axis_angle(axis: P, degrees: f64) -> Result<Q, String> {
    let [x, y, z] = unit(axis)?;
    if !degrees.is_finite() {
        return Err("有限の角度が必要です。".into());
    }
    let half = (degrees % 720.).to_radians() * 0.5;
    let (s, c) = half.sin_cos();
    unit([c, x * s, y * s, z * s])
}

fn ypr(yaw: f64, pitch: f64, roll: f64) -> Result<Q, String> {
    let qz = axis_angle([0., 0., 1.], yaw)?;
    let qy = axis_angle([0., 1., 0.], pitch)?;
    let qx = axis_angle([1., 0., 0.], roll)?;
    unit(mul(mul(qz, qy), qx))
}

fn shortest_pair(a: Q, b: Q) -> Result<(Q, Q), String> {
    let a = unit(a)?;
    let mut b = unit(b)?;
    if qdot(a, b) < 0. {
        b = b.map(|x| -x);
    }
    Ok((a, b))
}

fn slerp(a: Q, b: Q, t: f64) -> Result<Q, String> {
    if !(0. ..=1.).contains(&t) {
        return Err("補間率は0～1です。".into());
    }
    let (a, b) = shortest_pair(a, b)?;
    let d = qdot(a, b).clamp(0., 1.);
    let (wa, wb) = if d > 0.999_999_5 {
        (1. - t, t)
    } else {
        let theta = d.acos();
        (
            ((1. - t) * theta).sin() / theta.sin(),
            (t * theta).sin() / theta.sin(),
        )
    };
    unit(std::array::from_fn(|j| wa * a[j] + wb * b[j]))
}

fn distance(a: Q, b: Q) -> Result<f64, String> {
    let (a, b) = shortest_pair(a, b)?;
    let diff = a.iter().zip(b).map(|(x, y)| x - y).fold(0., f64::hypot);
    let sum = a.iter().zip(b).map(|(x, y)| x + y).fold(0., f64::hypot);
    Ok((4. * diff.atan2(sum)).to_degrees().clamp(0., 180.))
}

fn rotate(q: Q, p: P) -> P {
    let [w, x, y, z] = q;
    let v = [x, y, z];
    let t = cross(v, p).map(|x| 2. * x);
    let u = cross(v, t);
    std::array::from_fn(|j| p[j] + w * t[j] + u[j])
}

fn to_ypr(q: Q) -> Result<P, String> {
    let [w, x, y, z] = unit(q)?;
    let r00 = 1. - 2. * (y * y + z * z);
    let r10 = 2. * (x * y + w * z);
    let r20 = 2. * (x * z - w * y);
    let cp = r00.hypot(r10);
    let pitch = (-r20).atan2(cp);
    let (yaw, roll) = if cp > 1e-12 {
        (
            r10.atan2(r00),
            (2. * (y * z + w * x)).atan2(1. - 2. * (x * x + y * y)),
        )
    } else {
        let r01 = 2. * (x * y - w * z);
        let r11 = 1. - 2. * (x * x + z * z);
        ((-r01).atan2(r11), 0.)
    };
    Ok([yaw.to_degrees(), pitch.to_degrees(), roll.to_degrees()])
}

fn coordinates(p: P, spherical: bool) -> P {
    let [x, y, z] = p;
    let rho = x.hypot(y);
    let az = if rho == 0. {
        0.
    } else {
        y.atan2(x).to_degrees()
    };
    if spherical {
        let r = rho.hypot(z);
        let el = if r == 0. {
            0.
        } else {
            z.atan2(rho).to_degrees()
        };
        [az, el, r]
    } else {
        [az, rho, z]
    }
}

fn equation_axis(normal: P, d: f64, component: f64) -> Result<P, String> {
    let z = unit(normal)?;
    if component == 3. {
        return Ok(z);
    }
    if component == 0. {
        let max = normal.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
        let s = normal.map(|v| v / max);
        let norm = dot(s, s).sqrt();
        let scaled_d = (d / norm) / max;
        return Ok(z.map(|v| -scaled_d * v));
    }
    // Select the least-aligned world axis, with deterministic ties.
    let mut index = 0;
    for j in 1..3 {
        if z[j].abs() < z[index].abs() {
            index = j;
        }
    }
    let mut guide = [0.; 3];
    guide[index] = 1.;
    let x = unit(std::array::from_fn(|j| guide[j] - z[j] * z[index]))?;
    match component {
        1. => Ok(x),
        2. => Ok(cross(z, x)),
        _ => Err("座標軸の番号が無効です。".into()),
    }
}

fn one(list: &[Value]) -> Result<&Value, String> {
    match list {
        [value] => Ok(value),
        _ => Err("枝ごとに設定値を1つ接続してください。".into()),
    }
}

fn pt(value: &Value) -> Result<P, String> {
    match value {
        Value::Point(p) if finite_point(*p) => Ok(*p),
        _ => Err("有効な点またはベクトルを接続してください。".into()),
    }
}

fn read_q(list: &[Value]) -> Result<Q, String> {
    match list {
        [w, x, y, z] => Ok([w.number()?, x.number()?, y.number()?, z.number()?]),
        _ => Err("四元数は枝ごとに4数値 [w,x,y,z] が必要です。".into()),
    }
}

fn q_output(q: Q) -> Result<Vec<Value>, String> {
    if q.iter().all(|x| x.is_finite()) {
        Ok(q.into_iter().map(Value::Number).collect())
    } else {
        Err("四元数の計算結果が有限範囲を超えました。".into())
    }
}

fn point_output(p: P) -> Result<Value, String> {
    if finite_point(p) {
        Ok(Value::Point(p))
    } else {
        Err("座標の計算結果が有効範囲を超えました。".into())
    }
}

pub fn run_list(
    kind: K,
    lists: &[&[Value]],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(cancel)?;
    let list = |index: usize| {
        lists
            .get(index)
            .copied()
            .ok_or_else(|| "入力がありません。".to_string())
    };
    let scalar = |index| one(list(index)?)?.number();
    let q = |index| read_q(list(index)?);
    match kind {
        K::QuaternionCoefficients => q_output([scalar(0)?, scalar(1)?, scalar(2)?, scalar(3)?]),
        K::QuaternionAxisAngle => q_output(axis_angle(pt(one(list(0)?)?)?, scalar(1)?)?),
        K::QuaternionYawPitchRoll => q_output(ypr(scalar(0)?, scalar(1)?, scalar(2)?)?),
        K::QuaternionUnitize => q_output(unit(q(0)?)?),
        K::QuaternionInverse => q_output(inverse(q(0)?)?),
        K::QuaternionMultiply => q_output(mul(q(0)?, q(1)?)),
        K::QuaternionSlerp => q_output(slerp(q(0)?, q(1)?, scalar(2)?)?),
        K::QuaternionDistance => Ok(vec![Value::Number(distance(q(0)?, q(1)?)?)]),
        K::QuaternionToYawPitchRoll => Ok(vec![point_output(to_ypr(q(0)?)?)?]),
        K::QuaternionRotatePoints => {
            let q = unit(q(0)?)?;
            let points = list(1)?;
            let mut output = Vec::with_capacity(points.len());
            for p in points {
                cancelled(cancel)?;
                output.push(point_output(rotate(q, pt(p)?))?);
            }
            Ok(output)
        }
        _ => Err("未知の四元数ノードです。".into()),
    }
}

pub fn run_item(kind: K, a: &[&Value], cancel: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    cancelled(cancel)?;
    let p = match kind {
        K::PointToCylindrical | K::PointToSpherical => {
            let value = a.first().copied().ok_or("点がありません。")?;
            coordinates(pt(value)?, kind == K::PointToSpherical)
        }
        K::PlaneEquationAxis => {
            equation_axis([num(a, 0)?, num(a, 1)?, num(a, 2)?], num(a, 3)?, num(a, 4)?)?
        }
        _ => return Err("未知の座標ノードです。".into()),
    };
    Ok(vec![point_output(p)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near<const N: usize>(a: [f64; N], b: [f64; N]) {
        for j in 0..N {
            assert!((a[j] - b[j]).abs() < 1e-10, "{a:?} != {b:?}");
        }
    }

    #[test]
    fn right_handed_rotation_and_product_order() {
        let a = axis_angle([0., 0., 1.], 90.).unwrap();
        let b = axis_angle([1., 0., 0.], 90.).unwrap();
        near(rotate(a, [1., 0., 0.]), [0., 1., 0.]);
        near(rotate(mul(a, b), [0., 1., 0.]), [0., 0., 1.]);
        near(rotate(mul(b, a), [0., 1., 0.]), [-1., 0., 0.]);
    }

    #[test]
    fn scaled_inverse_and_zero_rejection() {
        let q = [2., 3., -4., 5.];
        near(mul(q, inverse(q).unwrap()), [1., 0., 0., 0.]);
        near(
            unit([1e300, 1e300, 0., 0.]).unwrap(),
            [0.5_f64.sqrt(), 0.5_f64.sqrt(), 0., 0.],
        );
        assert!(unit([0.; 4]).is_err());
        assert!(inverse([0.; 4]).is_err());
        assert!(axis_angle([0.; 3], 90.).is_err());
    }

    #[test]
    fn shortest_arc_and_antipodes() {
        let a = [1., 0., 0., 0.];
        let b = axis_angle([0., 0., 1.], 180.).unwrap();
        let half = slerp(a, b, 0.5).unwrap();
        near(rotate(half, [1., 0., 0.]), [0., 1., 0.]);
        near(slerp(a, a.map(|v| -v), 0.5).unwrap(), a);
        assert!(distance(a, a.map(|v| -v)).unwrap() < 1e-10);
        assert!((distance(a, b).unwrap() - 180.).abs() < 1e-10);
        assert!(slerp(a, b, 1.1).is_err());
        assert!(slerp(a, b, f64::NAN).is_err());
    }

    #[test]
    fn tiny_signed_rotation_retains_its_direction_and_distance() {
        let angle = 1e-250;
        let axis = [0., 0., 1.];
        let q = axis_angle(axis, -angle).unwrap();
        assert!(q[3] < 0.);
        let measured = distance([1., 0., 0., 0.], q).unwrap();
        assert!((measured / angle - 1.).abs() < 1e-12);
    }

    #[test]
    fn euler_roundtrip_including_gimbal_lock() {
        for pitch in [-90., -45., 0., 45., 90.] {
            let a = ypr(32., pitch, -17.).unwrap();
            let [yaw, pitch, roll] = to_ypr(a).unwrap();
            let b = ypr(yaw, pitch, roll).unwrap();
            assert!(distance(a, b).unwrap() < 1e-9);
        }
    }

    #[test]
    fn coordinate_conventions_and_degeneracy() {
        near(coordinates([0., 3., 4.], false), [90., 3., 4.]);
        near(coordinates([0., 0., -4.], true), [0., -90., 4.]);
        near(coordinates([0.; 3], true), [0.; 3]);
        near(equation_axis([0., 0., 2.], -6., 0.).unwrap(), [0., 0., 3.]);
        let x = equation_axis([1., 2., 3.], 0., 1.).unwrap();
        let y = equation_axis([1., 2., 3.], 0., 2.).unwrap();
        let z = equation_axis([1., 2., 3.], 0., 3.).unwrap();
        near(cross(x, y), z);
        assert!(equation_axis([0.; 3], 1., 0.).is_err());
    }

    #[test]
    fn branch_adapter_rejects_malformed_and_preserves_point_order() {
        let identity = q_output([1., 0., 0., 0.]).unwrap();
        let points = [Value::Point([1., 2., 3.]), Value::Point([-2., 0., 5.])];
        assert_eq!(
            run_list(K::QuaternionRotatePoints, &[&identity, &points], &|| false).unwrap(),
            points.to_vec()
        );
        assert!(run_list(K::QuaternionUnitize, &[&identity[..3]], &|| false).is_err());
        assert!(run_list(K::QuaternionUnitize, &[&identity], &|| true).is_err());
        assert!(
            run_list(K::QuaternionRotatePoints, &[&identity, &[]], &|| false)
                .unwrap()
                .is_empty()
        );
        for &kind in K::all() {
            assert_eq!(is_kind(kind), spec(kind).is_some());
        }
    }
}
