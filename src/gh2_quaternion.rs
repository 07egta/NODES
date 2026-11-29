//! Quaternion mathematics and branch-local coefficient adapters.
//! A graph quaternion is temporarily four Numbers in one branch (w, x, y, z).
//! This is not a native GH2 Quaternion port or an interoperability claim.
//! SPDX-License-Identifier: MIT OR Apache-2.0

use crate::engine::cancelled;
use crate::model::{DataType, NodeKind as K, NodeSpec, Value, g, n};
use crate::node_access::InputAccess;

const LIMIT: f64 = 1.0e12;

pub fn is_kind(kind: K) -> bool {
    matches!(
        kind,
        K::Gh2QuaternionCoefficients
            | K::Gh2QuaternionAxisAngle
            | K::Gh2QuaternionUnitise
            | K::Gh2QuaternionInverse
            | K::Gh2QuaternionNlerp
            | K::Gh2QuaternionSlerp
            | K::Gh2QuaternionDistance
            | K::Gh2QuaternionRotatePoints
    )
}

pub fn input_access(kind: K, index: usize) -> InputAccess {
    match kind {
        K::Gh2QuaternionCoefficients | K::Gh2QuaternionAxisAngle => InputAccess::SingleItem,
        K::Gh2QuaternionNlerp | K::Gh2QuaternionSlerp if index == 2 => InputAccess::SingleItem,
        _ => InputAccess::List,
    }
}

macro_rules! spec {
    ($label:literal, $desc:literal, $keywords:literal, $out:expr, [$($input:expr),* $(,)?]) => {{
        static SPEC: NodeSpec = NodeSpec {
            label: $label,
            category: "変形",
            description: $desc,
            keywords: $keywords,
            inputs: &[$($input),*],
            output: $out,
        };
        Some(&SPEC)
    }};
}

pub fn spec(kind: K) -> Option<&'static NodeSpec> {
    match kind {
        K::Gh2QuaternionCoefficients => spec!(
            "四元数を作成",
            "枝ごとに4成分 [w,x,y,z] を作ります。Construct a quaternion from four coefficients.",
            "quaternion coefficients ijk 四元数 作成",
            DataType::Number,
            [
                n("w", "実部 w", 1., -LIMIT, LIMIT, 0.01),
                n("x", "虚部 x", 0., -LIMIT, LIMIT, 0.01),
                n("y", "虚部 y", 0., -LIMIT, LIMIT, 0.01),
                n("z", "虚部 z", 0., -LIMIT, LIMIT, 0.01)
            ]
        ),
        K::Gh2QuaternionAxisAngle => spec!(
            "軸角から四元数",
            "原点を通る軸とラジアン角から単位四元数を作ります。Axis-angle rotation in radians.",
            "quaternion axis angle rotation rad 四元数 回転 軸",
            DataType::Number,
            [
                g("axis", "回転軸ベクトル", DataType::Point),
                n("angle", "角度 (rad)", 0., -LIMIT, LIMIT, 0.01)
            ]
        ),
        K::Gh2QuaternionUnitise => spec!(
            "四元数の正規化",
            "4成分の大きさを1にします。Normalise a nonzero quaternion.",
            "unitise normalize quaternion 四元数 正規化",
            DataType::Number,
            [g("q", "四元数 [w,x,y,z]", DataType::Number)]
        ),
        K::Gh2QuaternionInverse => spec!(
            "四元数の逆元",
            "非ゼロ四元数の逆元を計算します。Compute the algebraic inverse.",
            "inverse invert quaternion 四元数 逆元",
            DataType::Number,
            [g("q", "四元数 [w,x,y,z]", DataType::Number)]
        ),
        K::Gh2QuaternionNlerp => spec!(
            "四元数の正規化線形補間",
            "単位化して短い向きを選び線形補間し再正規化します。Shortest-path normalised linear interpolation.",
            "quaternion nlerp lerp interpolation 四元数 線形補間",
            DataType::Number,
            [
                g("a", "四元数 A", DataType::Number),
                g("b", "四元数 B", DataType::Number),
                n("t", "割合", 0.5, 0., 1., 0.01)
            ]
        ),
        K::Gh2QuaternionSlerp => spec!(
            "四元数の球面線形補間",
            "単位四元数の短い回転経路を補間します。Shortest-path spherical interpolation.",
            "quaternion slerp interpolation 四元数 球面補間",
            DataType::Number,
            [
                g("a", "四元数 A", DataType::Number),
                g("b", "四元数 B", DataType::Number),
                n("t", "割合", 0.5, 0., 1., 0.01)
            ]
        ),
        K::Gh2QuaternionDistance => spec!(
            "四元数の回転角距離",
            "2つの姿勢の最短回転角をradで返します。Shortest rotation angle in radians.",
            "quaternion angular distance orientation 四元数 距離",
            DataType::Number,
            [
                g("a", "四元数 A", DataType::Number),
                g("b", "四元数 B", DataType::Number)
            ]
        ),
        K::Gh2QuaternionRotatePoints => spec!(
            "四元数で点を回転",
            "枝の点群を原点中心に回転します。Rotate points around the origin.",
            "quaternion rotate point vector 四元数 点 回転",
            DataType::Point,
            [
                g("q", "四元数 [w,x,y,z]", DataType::Number),
                g("points", "点群", DataType::Point)
            ]
        ),
        _ => None,
    }
}

/// Independent mathematical representation, not yet a graph Value variant.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Quaternion([f64; 4]);

fn norm<const N: usize>(values: [f64; N]) -> f64 {
    values.into_iter().fold(0.0_f64, f64::hypot)
}

fn finite<const N: usize>(values: [f64; N]) -> Result<[f64; N], String> {
    if values.iter().all(|v| v.is_finite()) {
        Ok(values)
    } else {
        Err("有限な四元数・座標が必要です。".into())
    }
}

fn scaled<const N: usize>(values: [f64; N]) -> Result<([f64; N], f64), String> {
    let values = finite(values)?;
    let scale = values.iter().fold(0.0_f64, |a, v| a.max(v.abs()));
    if scale == 0.0 {
        return Err("ゼロの四元数または回転軸は使えません。".into());
    }
    Ok((values.map(|v| v / scale), scale))
}

impl Quaternion {
    fn unit(self) -> Result<Self, String> {
        let (q, _) = scaled(self.0)?;
        let length = norm(q);
        Ok(Self(q.map(|v| v / length)))
    }

    fn inverse(self) -> Result<Self, String> {
        let (q, scale) = scaled(self.0)?;
        let length_squared: f64 = q.iter().map(|v| v * v).sum();
        let [w, x, y, z] = q;
        Ok(Self(finite(
            [w, -x, -y, -z].map(|v| (v / length_squared) / scale),
        )?))
    }

    fn from_axis_angle(axis: [f64; 3], angle: f64) -> Result<Self, String> {
        let (axis, _) = scaled(axis)?;
        let length = norm(axis);
        let (sin, cos) = (angle * 0.5).sin_cos();
        let [x, y, z] = axis.map(|v| (v / length) * sin);
        Self([cos, x, y, z]).unit()
    }

    fn aligned(self, other: Self) -> Result<(Self, Self, f64), String> {
        let a = self.unit()?;
        let mut b = other.unit()?;
        let mut dot: f64 = a.0.iter().zip(b.0).map(|(x, y)| x * y).sum();
        if dot < 0.0 {
            b.0 = b.0.map(|v| -v);
            dot = -dot;
        }
        Ok((a, b, dot.clamp(0.0, 1.0)))
    }

    fn interpolate(self, other: Self, t: f64, spherical: bool) -> Result<Self, String> {
        if !(0.0..=1.0).contains(&t) {
            return Err("補間割合は0〜1にしてください。".into());
        }
        let (a, b, dot) = self.aligned(other)?;
        let (left, right) = if spherical && dot < 0.9995 {
            let theta = dot.acos();
            let denominator = theta.sin();
            (
                ((1.0 - t) * theta).sin() / denominator,
                (t * theta).sin() / denominator,
            )
        } else {
            (1.0 - t, t)
        };
        Self(std::array::from_fn(|j| left * a.0[j] + right * b.0[j])).unit()
    }

    fn distance(self, other: Self) -> Result<f64, String> {
        let (a, b, _) = self.aligned(other)?;
        let diff = norm(std::array::from_fn::<_, 4, _>(|j| a.0[j] - b.0[j]));
        let sum = norm(std::array::from_fn::<_, 4, _>(|j| a.0[j] + b.0[j]));
        Ok(4.0 * diff.atan2(sum))
    }

    fn rotate(self, point: [f64; 3]) -> Result<[f64; 3], String> {
        let [w, x, y, z] = self.0;
        let point = finite(point)?;
        let scale = point.iter().fold(0.0_f64, |a, v| a.max(v.abs()));
        if scale == 0.0 {
            return Ok(point);
        }
        let [a, b, c] = point.map(|v| v / scale);
        // Called on a unit quaternion; scale the point to avoid intermediate overflow.
        let result = [
            (1.0 - 2.0 * (y * y + z * z)) * a
                + 2.0 * (x * y - w * z) * b
                + 2.0 * (x * z + w * y) * c,
            2.0 * (x * y + w * z) * a
                + (1.0 - 2.0 * (x * x + z * z)) * b
                + 2.0 * (y * z - w * x) * c,
            2.0 * (x * z - w * y) * a
                + 2.0 * (y * z + w * x) * b
                + (1.0 - 2.0 * (x * x + y * y)) * c,
        ];
        finite(result.map(|v| v * scale))
    }

    fn values(self) -> Vec<Value> {
        self.0.into_iter().map(Value::Number).collect()
    }
}

fn list<'a>(lists: &[&'a [Value]], index: usize) -> Result<&'a [Value], String> {
    lists
        .get(index)
        .copied()
        .ok_or_else(|| "入力がありません。".into())
}

fn single<'a>(lists: &[&'a [Value]], index: usize) -> Result<&'a Value, String> {
    match list(lists, index)? {
        [value] => Ok(value),
        _ => Err("枝ごとに1つの値を接続してください。".into()),
    }
}

fn number(lists: &[&[Value]], index: usize) -> Result<f64, String> {
    single(lists, index)?.number()
}

fn point(value: &Value) -> Result<[f64; 3], String> {
    match value {
        Value::Point(p) => finite(*p),
        _ => Err("点またはベクトルを接続してください。".into()),
    }
}

fn quaternion(lists: &[&[Value]], index: usize) -> Result<Quaternion, String> {
    match list(lists, index)? {
        [w, x, y, z] => Ok(Quaternion([
            w.number()?,
            x.number()?,
            y.number()?,
            z.number()?,
        ])),
        _ => Err("四元数は枝ごとに4数値 [w,x,y,z] が必要です。".into()),
    }
}

pub fn run_list(
    kind: K,
    lists: &[&[Value]],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    let values = match kind {
        K::Gh2QuaternionCoefficients => Quaternion([
            number(lists, 0)?,
            number(lists, 1)?,
            number(lists, 2)?,
            number(lists, 3)?,
        ])
        .values(),
        K::Gh2QuaternionAxisAngle => {
            Quaternion::from_axis_angle(point(single(lists, 0)?)?, number(lists, 1)?)?.values()
        }
        K::Gh2QuaternionUnitise => quaternion(lists, 0)?.unit()?.values(),
        K::Gh2QuaternionInverse => quaternion(lists, 0)?.inverse()?.values(),
        K::Gh2QuaternionNlerp | K::Gh2QuaternionSlerp => quaternion(lists, 0)?
            .interpolate(
                quaternion(lists, 1)?,
                number(lists, 2)?,
                kind == K::Gh2QuaternionSlerp,
            )?
            .values(),
        K::Gh2QuaternionDistance => vec![Value::Number(
            quaternion(lists, 0)?.distance(quaternion(lists, 1)?)?,
        )],
        K::Gh2QuaternionRotatePoints => {
            let q = quaternion(lists, 0)?.unit()?;
            let points = list(lists, 1)?;
            let mut result = Vec::with_capacity(points.len());
            for p in points {
                cancelled(stop)?;
                result.push(Value::Point(q.rotate(point(p)?)?));
            }
            result
        }
        _ => return Err("未対応の四元数ノードです。".into()),
    };
    Ok(values)
}
