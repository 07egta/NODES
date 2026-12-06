//! Local-coordinate affine geometry nodes. Point values represent vectors and
//! plane/box frames explicitly; no new shared geometry or Data Tree types.
//! SPDX-License-Identifier: MIT OR Apache-2.0

use crate::engine::{cancelled, cross, dot, finite_point, map_affine_shape, num, shape, sub};
use crate::model::{DataType, NodeKind, NodeSpec, Value, g, n};
use std::sync::Arc;

type P = [f64; 3];
const BIG: f64 = 1e9;
const EPS: f64 = 1e-12;

pub(crate) fn is_kind(kind: NodeKind) -> bool {
    use NodeKind::*;
    matches!(
        kind,
        MoveByVector
            | RotateInPlane
            | ScaleAtPoint
            | ScaleInFrame
            | MirrorInPlane
            | ShearInFrame
            | BoxMapOriented
    )
}

macro_rules! spec {
    ($label:literal, $description:literal, $keywords:literal, [$($input:expr),* $(,)?]) => {{
        static SPEC: NodeSpec = NodeSpec {
            label: $label,
            category: "変形",
            description: $description,
            keywords: $keywords,
            inputs: &[$($input),*],
            output: DataType::Geometry,
        };
        Some(&SPEC)
    }};
}

pub(crate) fn spec(kind: NodeKind) -> Option<&'static NodeSpec> {
    use NodeKind::*;
    match kind {
        MoveByVector => spec!(
            "ベクトル移動",
            "XYZ の方向ベクトルを接続して形状を平行移動します。長さも使います。",
            "move vector translate motion ベクトル 移動",
            [
                g("geometry", "形状", DataType::Geometry),
                g("motion", "移動ベクトル", DataType::Point)
            ]
        ),
        RotateInPlane => spec!(
            "平面中心回転",
            "平面の原点と法線を接続し、法線の周りに右手系で回転します。角度はラジアンです。",
            "rotate in plane radians axis 平面 回転 ラジアン",
            [
                g("geometry", "形状", DataType::Geometry),
                g("origin", "平面の原点", DataType::Point),
                g("normal", "平面の法線", DataType::Point),
                n("angle", "角度 (rad)", 0., -BIG, BIG, 0.1)
            ]
        ),
        ScaleAtPoint => spec!(
            "基準点から拡縮",
            "接続した基準点を固定して一様に拡大・縮小します。負倍率では反転します。ゼロ倍率は不可。",
            "scale center uniform pivot 拡大 縮小 基準点",
            [
                g("geometry", "形状", DataType::Geometry),
                g("center", "基準点", DataType::Point),
                n("factor", "倍率", 2., -BIG, BIG, 0.1)
            ]
        ),
        ScaleInFrame => spec!(
            "局所座標で軸別拡縮",
            "原点と X/Y 方向から作る右手直交座標系で軸別に拡縮します。ゼロ倍率は不可。",
            "scale nu nonuniform plane frame local 軸別 非一様 拡縮",
            [
                g("geometry", "形状", DataType::Geometry),
                g("origin", "原点", DataType::Point),
                g("x_axis", "X 方向", DataType::Point),
                g("y_axis", "Y 方向", DataType::Point),
                n("sx", "X 倍率", 1., -BIG, BIG, 0.1),
                n("sy", "Y 倍率", 1., -BIG, BIG, 0.1),
                n("sz", "Z 倍率", 1., -BIG, BIG, 0.1)
            ]
        ),
        MirrorInPlane => spec!(
            "任意平面ミラー",
            "原点と法線で定義した平面について反射します。メッシュの面の向きも補正します。",
            "mirror reflection arbitrary plane symmetry 任意平面 鏡 反転",
            [
                g("geometry", "形状", DataType::Geometry),
                g("origin", "平面上の点", DataType::Point),
                g("normal", "法線方向", DataType::Point)
            ]
        ),
        ShearInFrame => spec!(
            "局所座標でせん断",
            "基準座標系で Z に比例して X/Y をずらします。Z=0 の平面は固定。入力は傾き係数です。",
            "shear skew local plane frame せん断 傾斜 局所",
            [
                g("geometry", "形状", DataType::Geometry),
                g("origin", "原点", DataType::Point),
                g("x_axis", "X 方向", DataType::Point),
                g("y_axis", "Y 方向", DataType::Point),
                n("xz", "X/Z", 0.25, -BIG, BIG, 0.05),
                n("yz", "Y/Z", 0., -BIG, BIG, 0.05)
            ]
        ),
        BoxMapOriented => spec!(
            "任意向きの直交箱写像",
            "元と先の箱を角の点と長さを持つ直交する3辺で指定します。箱の外も線形に外挿します。",
            "box mapping oriented affine bounds 箱 写像 回転 拡縮",
            [
                g("geometry", "形状", DataType::Geometry),
                g("from", "元の角", DataType::Point),
                g("from_x", "元の X 辺", DataType::Point),
                g("from_y", "元の Y 辺", DataType::Point),
                g("from_z", "元の Z 辺", DataType::Point),
                g("to", "先の角", DataType::Point),
                g("to_x", "先の X 辺", DataType::Point),
                g("to_y", "先の Y 辺", DataType::Point),
                g("to_z", "先の Z 辺", DataType::Point)
            ]
        ),
        _ => None,
    }
}

fn pt(a: &[&Value], index: usize) -> Result<P, String> {
    match a.get(index).copied() {
        Some(Value::Point(p)) if finite_point(*p) => Ok(*p),
        _ => Err("有限な XYZ の点または方向を接続してください。".into()),
    }
}

fn add(a: P, b: P) -> P {
    std::array::from_fn(|i| a[i] + b[i])
}

fn mul(p: P, f: f64) -> P {
    p.map(|v| v * f)
}

fn norm(p: P) -> f64 {
    p[0].hypot(p[1]).hypot(p[2])
}

fn unit(p: P) -> Result<P, String> {
    let l = norm(p);
    if !l.is_finite() || l < EPS {
        return Err("方向または辺の長さが小さすぎます。".into());
    }
    Ok(p.map(|x| x / l))
}

fn frame(x: P, y: P) -> Result<[P; 3], String> {
    let x = unit(x)?;
    let z = unit(cross(x, unit(y)?))?;
    Ok([x, cross(z, x), z])
}

fn coordinates(p: P, axes: [P; 3]) -> P {
    axes.map(|axis| dot(p, axis))
}

fn combine(axes: [P; 3], c: P) -> P {
    add(
        add(mul(axes[0], c[0]), mul(axes[1], c[1])),
        mul(axes[2], c[2]),
    )
}

/// Test sign parity rather than multiplying scales: multiplication can underflow
/// or overflow even when each scale is representable. A singular map has no sign.
pub(crate) fn reverses(f: P) -> bool {
    !f.contains(&0.) && ((f[0] < 0.) ^ (f[1] < 0.) ^ (f[2] < 0.))
}

/// Keep the historical minimum magnitude for old Scale nodes, but permit
/// its negative counterpart. The slider range alone cannot express a gap.
pub(crate) fn validate_legacy_scale(f: P) -> Result<(), String> {
    if f.iter().any(|x| x.abs() < 0.01) {
        Err("倍率の絶対値は 0.01 以上にしてください。".into())
    } else {
        Ok(())
    }
}

pub(crate) fn map_oriented(
    value: &Value,
    f: impl Fn(P) -> P,
    reverse: bool,
    stop: &dyn Fn() -> bool,
) -> Result<Value, String> {
    cancelled(stop)?;
    let mut mapped = map_affine_shape(value, f, stop)?;
    if reverse
        && let Value::Mesh(mesh) = &mut mapped
    {
        // The affine mapper just allocated this mesh. make_mut avoids a second
        // copy when uniquely owned; cancellation never exposes partial output.
        for chunk in Arc::make_mut(mesh).triangles.chunks_mut(512) {
            cancelled(stop)?;
            for face in chunk {
                face.swap(1, 2);
            }
        }
    }
    Ok(mapped)
}

fn nonzero(f: P) -> Result<(), String> {
    if f.contains(&0.) {
        Err("倍率 0 は特異変換になるため指定できません。".into())
    } else {
        Ok(())
    }
}

/// Source box edges may be slightly nonorthogonal due to floating-point input.
/// Reject skewed boxes, but solve the accepted basis with its actual reciprocal
/// basis rather than silently assuming exact orthogonality.
struct BoxFrame {
    origin: P,
    edges: [P; 3],
    reciprocal: [P; 3],
    left_handed: bool,
}

impl BoxFrame {
    fn new(origin: P, edges: [P; 3]) -> Result<Self, String> {
        let [x, y, z] = [unit(edges[0])?, unit(edges[1])?, unit(edges[2])?];
        let determinant = dot(x, cross(y, z));
        if dot(x, y).abs().max(dot(y, z).abs()).max(dot(z, x).abs()) > 1e-10
            || determinant.abs() < 0.5
        {
            return Err("箱の3辺は互いに直交する必要があります。".into());
        }
        let reciprocal = [
            mul(cross(y, z), 1. / (determinant * norm(edges[0]))),
            mul(cross(z, x), 1. / (determinant * norm(edges[1]))),
            mul(cross(x, y), 1. / (determinant * norm(edges[2]))),
        ];
        Ok(Self {
            origin,
            edges,
            reciprocal,
            left_handed: determinant < 0.,
        })
    }

    fn from_args(a: &[&Value], first: usize) -> Result<Self, String> {
        Self::new(
            pt(a, first)?,
            [pt(a, first + 1)?, pt(a, first + 2)?, pt(a, first + 3)?],
        )
    }

    fn map_to(&self, to: &Self, p: P) -> P {
        let c = coordinates(sub(p, self.origin), self.reciprocal);
        add(to.origin, combine(to.edges, c))
    }
}

pub(crate) fn run_item(
    kind: NodeKind,
    a: &[&Value],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    use NodeKind::*;
    cancelled(stop)?;
    let source = shape(a)?;
    let result = match kind {
        MoveByVector => {
            let motion = pt(a, 1)?;
            map_oriented(source, |p| add(p, motion), false, stop)?
        }
        RotateInPlane => {
            let origin = pt(a, 1)?;
            let axis = unit(pt(a, 2)?)?;
            let (sin, cos) = num(a, 3)?.sin_cos();
            map_oriented(
                source,
                |p| {
                    let d = sub(p, origin);
                    let r = add(
                        add(mul(d, cos), mul(cross(axis, d), sin)),
                        mul(axis, dot(axis, d) * (1. - cos)),
                    );
                    add(origin, r)
                },
                false,
                stop,
            )?
        }
        ScaleAtPoint => {
            let center = pt(a, 1)?;
            let f = num(a, 2)?;
            nonzero([f; 3])?;
            map_oriented(
                source,
                |p| add(center, mul(sub(p, center), f)),
                f < 0.,
                stop,
            )?
        }
        ScaleInFrame | ShearInFrame => {
            let origin = pt(a, 1)?;
            let axes = frame(pt(a, 2)?, pt(a, 3)?)?;
            let f = [
                num(a, 4)?,
                num(a, 5)?,
                if kind == ScaleInFrame { num(a, 6)? } else { 1. },
            ];
            if kind == ScaleInFrame {
                nonzero(f)?;
            }
            map_oriented(
                source,
                |p| {
                    let [x, y, z] = coordinates(sub(p, origin), axes);
                    let c = if kind == ScaleInFrame {
                        [x * f[0], y * f[1], z * f[2]]
                    } else {
                        [x + z * f[0], y + z * f[1], z]
                    };
                    add(origin, combine(axes, c))
                },
                kind == ScaleInFrame && reverses(f),
                stop,
            )?
        }
        MirrorInPlane => {
            let origin = pt(a, 1)?;
            let normal = unit(pt(a, 2)?)?;
            map_oriented(
                source,
                |p| sub(p, mul(normal, 2. * dot(sub(p, origin), normal))),
                true,
                stop,
            )?
        }
        BoxMapOriented => {
            let from = BoxFrame::from_args(a, 1)?;
            let to = BoxFrame::from_args(a, 5)?;
            map_oriented(
                source,
                |p| from.map_to(&to, p),
                from.left_handed != to.left_handed,
                stop,
            )?
        }
        _ => return Err("未対応のアフィン変換です。".into()),
    };
    Ok(vec![result])
}
