//! Vector, plane and point components that were still missing (third standard batch):
//! signed and three-point angles, reflection and projection of vectors, barycentric
//! points, projection along a direction, plane construction / flipping / offsetting /
//! deconstruction / best fit, point grouping and nearest-N queries, and number lists
//! to and from points.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//! A plane is passed as three points (origin, X direction, Y direction), exactly as the
//! existing plane nodes do. Nodes that make a plane return one part of it; the part is
//! chosen by a number input (0 origin, 1 X axis, 2 Y axis, 3 normal).
//! The behaviour is written from public descriptions of what such components do; it
//! is not checked against Grasshopper and may differ in details (sign and axis choices).
use crate::engine::{cancelled, cross, dot, finite_point, length, num, sub};
use crate::model::{DataType, MAX_ITEMS, NodeKind as K, NodeSpec, Plane, Value, g, i, n};
use std::collections::HashMap;

const BIG: f64 = 1e12;
/// Smallest vector length that still counts as a direction.
const TINY: f64 = 1e-12;
/// A fit needs a spread in two directions; below this ratio the points are a line.
const FLAT_RATIO: f64 = 1e-9;
/// Relative eigengap needed to distinguish a least-squares normal (as in point_cloud).
const NORMAL_GAP_RATIO: f64 = 1e-12;

const ITEM_KINDS: &[K] = &[
    K::VectorPlaneAngle,
    K::PointAngle3,
    K::VectorReflect,
    K::VectorPlaneProject,
    K::PointProjectAlong,
    K::PlaneFromNormal,
    K::PlaneOffsetNormal,
    K::PlaneFlip,
    K::PlaneDeconstruct,
    K::PlaneFromLinePoint,
    K::PlaneSignedDistance,
    K::PointsCollinear,
    K::ConstructPlane,
    K::DeconstructPlane,
];

const LIST_KINDS: &[K] = &[K::PlaneFit, K::PointClosestN, K::PointGroups, K::VectorSum];

/// Nodes evaluated one matched item at a time.
pub fn is_item_kind(kind: K) -> bool {
    ITEM_KINDS.contains(&kind)
}

/// Nodes that read a whole list per branch.
pub fn is_list_kind(kind: K) -> bool {
    LIST_KINDS.contains(&kind)
}

pub fn is_kind(kind: K) -> bool {
    is_item_kind(kind) || is_list_kind(kind)
}

macro_rules! node_spec {
    ($label:literal, $description:literal, $keywords:literal, $out:expr, [$($input:expr),* $(,)?]) => {{
        static SPEC: NodeSpec = NodeSpec {
            label: $label,
            category: "数値",
            description: $description,
            keywords: $keywords,
            inputs: &[$($input),*],
            output: $out,
        };
        Some(&SPEC)
    }};
}

pub fn spec(kind: K) -> Option<&'static NodeSpec> {
    match kind {
        K::VectorPlaneAngle => node_spec!(
            "平面上のベクトル角度",
            "2 つのベクトルを、法線に垂直な平面へ落としてから、A から B まで法線まわり（右ねじの向き）に測った角度。0 以上 2π 未満のラジアンで、向きの違いも区別できます。法線の初期値は Z 軸です。",
            "vector angle signed plane reflex counterclockwise angle between 角度 符号つき 向き 平面",
            DataType::Number,
            [
                g("a", "ベクトル A", DataType::Point),
                g("b", "ベクトル B", DataType::Point),
                n("nx", "法線 X", 0., -BIG, BIG, 0.1),
                n("ny", "法線 Y", 0., -BIG, BIG, 0.1),
                n("nz", "法線 Z", 1., -BIG, BIG, 0.1)
            ]
        ),
        K::PointAngle3 => node_spec!(
            "3点の角度",
            "点 A・B・C を結ぶ折れ線の、B でできる角度（ラジアン、0〜π）。B から A と C へのベクトルのあいだの角です。",
            "angle three points corner vertex 3点 角度 頂点 折れ線",
            DataType::Number,
            [
                g("a", "点 A", DataType::Point),
                g("b", "頂点 B", DataType::Point),
                g("c", "点 C", DataType::Point)
            ]
        ),
        K::VectorReflect => node_spec!(
            "ベクトルの反射",
            "ベクトルを、法線で決まる鏡の面で跳ね返した向きにします（入射 − 2×法線方向の成分）。長さは変わりません。",
            "reflect vector mirror bounce normal 反射 鏡 跳ね返し 法線",
            DataType::Point,
            [
                g("vector", "ベクトル", DataType::Point),
                g("normal", "面の法線", DataType::Point)
            ]
        ),
        K::VectorPlaneProject => node_spec!(
            "ベクトルを平面へ投影",
            "ベクトルから法線方向の成分を取り除き、平面に沿った成分だけを残します。長さは短くなります。",
            "project vector onto plane tangent component remove normal 投影 平面 成分",
            DataType::Point,
            [
                g("vector", "ベクトル", DataType::Point),
                g("normal", "平面の法線", DataType::Point)
            ]
        ),
        K::PointProjectAlong => node_spec!(
            "方向に沿って平面へ投影",
            "点から指定した向きに直線を伸ばし、平面とぶつかる点を返します。前向きでも後ろ向きでも当たれば返します。向きが平面と平行ならエラーです。",
            "project point along direction onto plane ray intersect 投影 方向 平面 交点",
            DataType::Point,
            [
                g("point", "点", DataType::Point),
                g("direction", "投影の向き", DataType::Point),
                g("origin", "平面の原点", DataType::Point),
                g("normal", "平面の法線", DataType::Point)
            ]
        ),
        K::PlaneFromNormal => node_spec!(
            "原点と法線から平面",
            "原点と法線から平面を作り、選んだ部品を返します。X 軸は法線との内積の絶対値が最小となる世界軸を平面へ投影して決めます（同値時は X→Y→Z）。Y 軸は法線×X 軸で作り、X×Y=法線となる右手系を保ちます。",
            "plane normal origin construct frame 平面 法線 原点 作る",
            DataType::Point,
            [
                g("origin", "原点", DataType::Point),
                g("normal", "法線", DataType::Point),
                i("part", "部品 (0:原点 1:X軸 2:Y軸 3:法線)", 3., 0., 3.)
            ]
        ),
        K::PlaneOffsetNormal => node_spec!(
            "平面を法線方向へずらす",
            "平面の原点を、法線の向きに距離だけ動かした点を返します。負の距離なら反対側です。軸の向きは変わりません。",
            "plane offset move along normal distance 平面 オフセット ずらす",
            DataType::Point,
            [
                g("origin", "原点", DataType::Point),
                g("axis_x", "X 方向", DataType::Point),
                g("axis_y", "Y 方向", DataType::Point),
                n("distance", "距離", 1., -BIG, BIG, 0.1)
            ]
        ),
        K::PlaneFlip => node_spec!(
            "平面を裏返す",
            "平面の表裏を入れ替えます。X 軸はそのまま、Y 軸と法線を逆向きにして、選んだ部品を返します。",
            "flip plane reverse normal 平面 裏返す 反転",
            DataType::Point,
            [
                g("origin", "原点", DataType::Point),
                g("axis_x", "X 方向", DataType::Point),
                g("axis_y", "Y 方向", DataType::Point),
                i("part", "部品 (0:原点 1:X軸 2:Y軸 3:法線)", 3., 0., 3.)
            ]
        ),
        K::PlaneDeconstruct => node_spec!(
            "平面を分解",
            "平面（原点・X 方向・Y 方向）を、互いに直角で長さ 1 の軸にそろえ、選んだ部品を返します。法線を知りたいときに使います。X と Y が平行ならエラーです。",
            "deconstruct plane axes normal origin 平面 分解 法線 軸",
            DataType::Point,
            [
                g("origin", "原点", DataType::Point),
                g("axis_x", "X 方向", DataType::Point),
                g("axis_y", "Y 方向", DataType::Point),
                i("part", "部品 (0:原点 1:X軸 2:Y軸 3:法線)", 3., 0., 3.)
            ]
        ),
        K::PlaneFromLinePoint => node_spec!(
            "直線と点から平面",
            "点 A・B・P の3点から平面を作り、選んだ部品を返します。原点は A、+X 軸は A から B、法線は (B−A)×(P−A) の向きです。点の順序で法線の向きが決まり、3点が共線またはほぼ共線ならエラーです。",
            "plane line point three points through frame 平面 3点 直線 点 通る",
            DataType::Point,
            [
                g("a", "直線の始点 A", DataType::Point),
                g("b", "直線の終点 B", DataType::Point),
                g("p", "点 P", DataType::Point),
                i("part", "部品 (0:原点 1:X軸 2:Y軸 3:法線)", 3., 0., 3.)
            ]
        ),
        K::ConstructPlane => node_spec!(
            "平面値を作る",
            "原点と、X 方向・Y 方向のベクトルから平面の値を作ります。X と Y が平行なら作れません。",
            "construct plane value origin axes frame 平面 作る 値 原点",
            DataType::Plane,
            [
                g("origin", "原点", DataType::Point),
                g("axis_x", "X 方向", DataType::Point),
                g("axis_y", "Y 方向", DataType::Point)
            ]
        ),
        K::DeconstructPlane => node_spec!(
            "平面値を分解",
            "平面の値から、原点・X 方向・Y 方向・法線のどれかを点として取り出します。",
            "deconstruct plane value part origin axes normal 平面 分解 値",
            DataType::Point,
            [
                g("plane", "平面", DataType::Plane),
                i("part", "部品 (0:原点 1:X軸 2:Y軸 3:法線)", 3., 0., 3.)
            ]
        ),
        K::PlaneSignedDistance => node_spec!(
            "平面からの符号つき距離",
            "点が平面の法線側にあれば正、反対側なら負の、平面までの垂直な距離。平面の上なら 0。",
            "signed distance point plane above below 距離 符号 平面 点",
            DataType::Number,
            [
                g("point", "点", DataType::Point),
                g("origin", "平面の原点", DataType::Point),
                g("normal", "平面の法線", DataType::Point)
            ]
        ),
        K::PointsCollinear => node_spec!(
            "3点が一直線か",
            "点 C が、A と B を通る直線から許容距離以内にあれば 1、離れていれば 0。A と B がほぼ同じ点のときは 1 です。",
            "collinear three points line test 一直線 共線 3点",
            DataType::Number,
            [
                g("a", "点 A", DataType::Point),
                g("b", "点 B", DataType::Point),
                g("c", "点 C", DataType::Point),
                n("tolerance", "許容距離", 0.001, 0., BIG, 0.001)
            ]
        ),
        K::PlaneFit => node_spec!(
            "点群に合う平面",
            "点のリストに一番よく合う平面を作り、選んだ部品を返します。原点は重心、X 軸は点が最も広がる向き、法線は最も薄い向きです。点が 3 つ未満、一直線上、または法線が数値的に一意に決まらない場合はエラーです。",
            "fit plane best points least squares regression 平面 近似 点群 最小二乗",
            DataType::Point,
            [
                g("points", "点のリスト", DataType::Point),
                i("part", "部品 (0:原点 1:X軸 2:Y軸 3:法線)", 3., 0., 3.)
            ]
        ),
        K::PointClosestN => node_spec!(
            "近い順に複数の点",
            "点のリストから、基準の点に近い順に指定した個数の点を返します。同じ距離なら元の順序のままです。個数がリストより多ければ全部返します。",
            "closest points nearest n neighbors k nearest 近い 順 複数 最近傍",
            DataType::Point,
            [
                g("points", "点のリスト", DataType::Point),
                g("target", "基準の点", DataType::Point),
                i("count", "個数", 3., 1., MAX_ITEMS as f64)
            ]
        ),
        K::PointGroups => node_spec!(
            "近い点をグループ分け",
            "距離が指定以内の点どうしを同じグループにします（A と B、B と C が近ければ A と C も同じグループ）。各点のグループ番号を、点と同じ順番で返します。番号は 0 から、出てきた順です。",
            "point groups cluster proximity connected 点 グループ 分ける クラスタ 近い",
            DataType::Number,
            [
                g("points", "点のリスト", DataType::Point),
                n("distance", "つなぐ距離", 1., 0.000001, BIG, 0.1)
            ]
        ),
        K::VectorSum => node_spec!(
            "ベクトルの総和",
            "ベクトル（点）のリストを全部足した 1 つのベクトル。空のリストなら何も出しません。",
            "vector mass addition sum total add all ベクトル 合計 総和 足す",
            DataType::Point,
            [g("vectors", "ベクトルのリスト", DataType::Point)]
        ),
        _ => None,
    }
}

// ---------------------------------------------------------------- shared helpers

type V3 = [f64; 3];

fn number(v: f64) -> Result<Vec<Value>, String> {
    if v.is_finite() {
        Ok(vec![Value::Number(v)])
    } else {
        Err("計算結果が大きすぎます。".into())
    }
}

fn flag(v: bool) -> Result<Vec<Value>, String> {
    number(if v { 1. } else { 0. })
}

fn point(p: V3) -> Result<Vec<Value>, String> {
    if finite_point(p) {
        Ok(vec![Value::Point(p)])
    } else {
        Err("計算結果が大きすぎます。".into())
    }
}

fn pt(a: &[&Value], at: usize) -> Result<V3, String> {
    match a.get(at).copied() {
        Some(Value::Point(p)) if p.iter().all(|c| c.is_finite()) => Ok(*p),
        _ => Err("点を接続してください。".into()),
    }
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

/// Unit vector, scaled by the largest component first so huge inputs cannot overflow.
fn unit(v: V3) -> Result<V3, String> {
    let m = v.iter().fold(0f64, |acc, x| acc.max(x.abs()));
    if !m.is_finite() || m <= TINY {
        return Err("長さ 0 のベクトルは使えません。".into());
    }
    let s = scale(v, 1. / m);
    let l = length(s);
    if !l.is_finite() || l <= 0. {
        return Err("長さ 0 のベクトルは使えません。".into());
    }
    Ok(scale(s, 1. / l))
}

/// The part number of a plane output (0 origin, 1 X, 2 Y, 3 normal).
fn part_of(a: &[&Value], at: usize) -> Result<usize, String> {
    let v = num(a, at)?;
    if v.is_finite() && (0. ..=3.).contains(&v) {
        Ok(v.round() as usize)
    } else {
        Err("部品の番号は 0〜3 にしてください。".into())
    }
}

/// Validated right-handed orthonormal frame for plane component adapters.
/// The legacy graph still exposes individual Point parts, not a native Plane value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaneFrame {
    origin: V3,
    x: V3,
    y: V3,
    z: V3,
}

impl PlaneFrame {
    /// Origin plus X and Y guide directions; Y is made perpendicular to X.
    pub fn from_axes(origin: [f64; 3], x: [f64; 3], y: [f64; 3]) -> Result<Self, String> {
        if origin.iter().any(|v| !v.is_finite()) {
            return Err("平面の原点は有限の数値にしてください。".into());
        }
        let x = unit(x)?;
        let guide = unit(y)?;
        let normal = cross(x, guide);
        if length(normal) <= 1e-9 {
            return Err("平面の X 方向と Y 方向が平行です。".into());
        }
        let z = unit(normal)?;
        let y = unit(cross(z, x))?;
        Ok(Self { origin, x, y, z })
    }

    /// Build a deterministic right-handed frame from an origin and normal.
    /// X is the projection of the least-aligned positive world axis; ties use X, Y, Z.
    /// This avoids the ill-conditioned cross product with world Z near either Z pole.
    pub fn from_normal(origin: [f64; 3], normal: [f64; 3]) -> Result<Self, String> {
        if origin.iter().any(|v| !v.is_finite()) {
            return Err("平面の原点は有限の数値にしてください。".into());
        }
        if normal.iter().any(|v| !v.is_finite()) {
            return Err("平面の法線は有限の数値にしてください。".into());
        }
        let z = unit(normal)?;
        let reference = if z[0].abs() <= z[1].abs() && z[0].abs() <= z[2].abs() {
            [1., 0., 0.]
        } else if z[1].abs() <= z[2].abs() {
            [0., 1., 0.]
        } else {
            [0., 0., 1.]
        };
        let x = unit(sub(reference, scale(z, dot(reference, z))))?;
        let y = unit(cross(z, x))?;
        Self::from_axes(origin, x, y)
    }

    /// Build a frame from three ordered points: origin A, X guide B, and plane point P.
    /// The dimensionless sine test is independent of the model's uniform scale.
    pub fn from_points(
        origin: [f64; 3],
        x_point: [f64; 3],
        plane_point: [f64; 3],
    ) -> Result<Self, String> {
        if origin
            .iter()
            .chain(x_point.iter())
            .chain(plane_point.iter())
            .any(|v| !v.is_finite())
        {
            return Err("平面を作る3点は有限の座標にしてください。".into());
        }
        let x = unit(sub(x_point, origin))?;
        let guide = unit(sub(plane_point, origin))?;
        let sine = length(cross(x, guide));
        if !sine.is_finite() || sine <= 1e-9 {
            return Err("3点がほぼ一直線上にあり、平面を決められません。".into());
        }
        Self::from_axes(origin, x, guide)
    }

    /// The native plane value with the same origin and axes.
    pub fn to_plane(self) -> Plane {
        Plane {
            origin: self.origin,
            x_axis: self.x,
            y_axis: self.y,
        }
    }

    /// Re-validate a stored plane value; the axes are made orthonormal as in `from_axes`.
    pub fn from_plane(plane: &Plane) -> Result<Self, String> {
        Self::from_axes(plane.origin, plane.x_axis, plane.y_axis)
    }

    /// Origin, X, Y and Z in the public Deconstruct Plane order.
    pub fn parts(self) -> [[f64; 3]; 4] {
        [self.origin, self.x, self.y, self.z]
    }

    fn part(self, part: usize) -> Result<Vec<Value>, String> {
        point(match part {
            0 => self.origin,
            1 => self.x,
            2 => self.y,
            _ => self.z,
        })
    }
}

fn frame_args(a: &[&Value]) -> Result<PlaneFrame, String> {
    PlaneFrame::from_axes(pt(a, 0)?, pt(a, 1)?, pt(a, 2)?)
}

/// A native plane value input, validated into a frame.
fn plane_arg(a: &[&Value], at: usize) -> Result<PlaneFrame, String> {
    match a.get(at).copied() {
        Some(Value::Plane(plane)) => PlaneFrame::from_plane(plane),
        _ => Err("平面を接続してください。".into()),
    }
}

/// All four parts of the existing plane representation, computed from one frame.
pub(crate) fn deconstruct_plane_parts(a: &[&Value]) -> Result<[Value; 4], String> {
    let f = frame_args(a)?;
    let parts = [f.origin, f.x, f.y, f.z];
    if parts.iter().any(|&p| !finite_point(p)) {
        return Err("計算結果が大きすぎます。".into());
    }
    Ok(parts.map(Value::Point))
}

fn points_of(list: &[Value]) -> Result<Vec<V3>, String> {
    list.iter()
        .map(|v| match v {
            Value::Point(p) if finite_point(*p) => Ok(*p),
            _ => Err("点のリストを接続してください。".to_string()),
        })
        .collect()
}

fn setting(lists: &[&[Value]], index: usize) -> Result<f64, String> {
    lists
        .get(index)
        .and_then(|l| l.first())
        .ok_or("設定の値がありません。")?
        .number()
}

/// Counterclockwise sweep from a to b around the normal, in [0, 2π).
fn signed_angle(a: V3, b: V3, normal: V3) -> Result<f64, String> {
    // Rescale by an exact power of two instead of unitizing each input:
    // rounding unrelated components independently can erase a small angle.
    // Retain the existing minimum direction magnitude.
    let direction = |v: V3| -> Result<V3, String> {
        let m = v.iter().fold(0.0_f64, |acc, x| acc.max(x.abs()));
        if !v.iter().all(|x| x.is_finite()) || m <= TINY {
            return Err("長さ 0 のベクトルは使えません。".into());
        }
        let power = f64::from_bits(m.to_bits() & 0x7ff0_0000_0000_0000);
        Ok(v.map(|x| x / power))
    };
    // Recover the low product bits in a nearly cancelling determinant.
    // This is local to the projected angle; shared vector kernels are unchanged.
    let det = |a: f64, b: f64, c: f64, d: f64| {
        let q = c * d;
        a.mul_add(b, -q) + (-c).mul_add(d, q)
    };
    let precise_cross = |a: V3, b: V3| {
        [
            det(a[1], b[2], a[2], b[1]),
            det(a[2], b[0], a[0], b[2]),
            det(a[0], b[1], a[1], b[0]),
        ]
    };
    let n = direction(normal)?;
    let n_len = length(n);
    let flat = |v: V3| -> Result<V3, String> {
        let v = direction(v)?;
        // n × v is a 90-degree rotation of the planar projection, times |n|.
        // It avoids subtracting the normal component from the original vector.
        let on = precise_cross(n, v);
        if length(on) <= 1e-9 * n_len * length(v) {
            return Err("ベクトルが法線と平行で、平面上に角度がありません。".into());
        }
        Ok(on)
    };
    let (u, v) = (flat(a)?, flat(b)?);
    let angle = (dot(n, precise_cross(u, v)) / n_len).atan2(dot(u, v));
    let tau = std::f64::consts::TAU;
    Ok(if angle < 0. {
        // A negative angle smaller than half an ULP at tau can round to
        // tau itself. Saturate to the largest representable value below tau
        // to retain clockwise orientation and the documented half-open range.
        (angle + tau).min(f64::from_bits(tau.to_bits() - 1))
    } else if angle == 0. {
        0.
    } else {
        angle
    })
}

// ---------------------------------------------------------------- item nodes

pub fn run_item(kind: K, a: &[&Value], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    match kind {
        K::VectorPlaneAngle => {
            let normal = [num(a, 2)?, num(a, 3)?, num(a, 4)?];
            number(signed_angle(pt(a, 0)?, pt(a, 1)?, normal)?)
        }
        K::PointAngle3 => {
            let b = pt(a, 1)?;
            let u = unit(sub(pt(a, 0)?, b))?;
            let v = unit(sub(pt(a, 2)?, b))?;
            number(length(cross(u, v)).atan2(dot(u, v)))
        }
        K::VectorReflect => {
            let v = pt(a, 0)?;
            let n = unit(pt(a, 1)?)?;
            point(sub(v, scale(n, 2. * dot(v, n))))
        }
        K::VectorPlaneProject => {
            let v = pt(a, 0)?;
            let n = unit(pt(a, 1)?)?;
            point(sub(v, scale(n, dot(v, n))))
        }
        K::PointProjectAlong => {
            let (p, d) = (pt(a, 0)?, unit(pt(a, 1)?)?);
            let (o, n) = (pt(a, 2)?, unit(pt(a, 3)?)?);
            let slope = dot(n, d);
            if slope.abs() <= 1e-9 {
                return Err("投影の向きが平面と平行です。".into());
            }
            let t = dot(n, sub(o, p)) / slope;
            point(add(p, scale(d, t)))
        }
        K::PlaneFromNormal => PlaneFrame::from_normal(pt(a, 0)?, pt(a, 1)?)?.part(part_of(a, 2)?),
        K::PlaneOffsetNormal => {
            let f = frame_args(a)?;
            point(add(f.origin, scale(f.z, num(a, 3)?)))
        }
        K::PlaneFlip => {
            let f = frame_args(a)?;
            PlaneFrame {
                origin: f.origin,
                x: f.x,
                y: scale(f.y, -1.),
                z: scale(f.z, -1.),
            }
            .part(part_of(a, 3)?)
        }
        K::PlaneDeconstruct => frame_args(a)?.part(part_of(a, 3)?),
        K::ConstructPlane => {
            let frame = PlaneFrame::from_axes(pt(a, 0)?, pt(a, 1)?, pt(a, 2)?)?;
            Ok(vec![Value::Plane(frame.to_plane())])
        }
        K::DeconstructPlane => plane_arg(a, 0)?.part(part_of(a, 1)?),
        K::PlaneFromLinePoint => {
            PlaneFrame::from_points(pt(a, 0)?, pt(a, 1)?, pt(a, 2)?)?.part(part_of(a, 3)?)
        }
        K::PlaneSignedDistance => {
            let n = unit(pt(a, 2)?)?;
            number(dot(n, sub(pt(a, 0)?, pt(a, 1)?)))
        }
        K::PointsCollinear => {
            let (p, q, r) = (pt(a, 0)?, pt(a, 1)?, pt(a, 2)?);
            let tolerance = num(a, 3)?;
            let ab = sub(q, p);
            let len = length(ab);
            if !len.is_finite() || len <= TINY {
                return flag(true);
            }
            let off = length(cross(ab, sub(r, p))) / len;
            if !off.is_finite() {
                return Err("計算結果が大きすぎます。".into());
            }
            flag(off <= tolerance)
        }
        _ => Err("このノードは個別の値では計算できません。".into()),
    }
}

// ---------------------------------------------------------------- list nodes

/// Eigen decomposition of a symmetric 3x3 matrix by cyclic Jacobi rotations.
/// Returns the eigenvalues and the eigenvectors as columns of the second matrix.
fn jacobi3(mut m: [[f64; 3]; 3]) -> ([f64; 3], [[f64; 3]; 3]) {
    let mut v = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
    for _ in 0..64 {
        let off = m[0][1] * m[0][1] + m[0][2] * m[0][2] + m[1][2] * m[1][2];
        let diag = m[0][0] * m[0][0] + m[1][1] * m[1][1] + m[2][2] * m[2][2];
        if off <= 1e-30 * diag.max(f64::MIN_POSITIVE) {
            break;
        }
        for (p, q) in [(0usize, 1usize), (0, 2), (1, 2)] {
            let apq = m[p][q];
            if apq == 0. {
                continue;
            }
            let theta = (m[q][q] - m[p][p]) / (2. * apq);
            let sign = if theta < 0. { -1. } else { 1. };
            let t = sign / (theta.abs() + (theta * theta + 1.).sqrt());
            let c = 1. / (t * t + 1.).sqrt();
            let s = t * c;
            for row in m.iter_mut().chain(v.iter_mut()) {
                let (rp, rq) = (row[p], row[q]);
                row[p] = c * rp - s * rq;
                row[q] = s * rp + c * rq;
            }
            let (row_p, row_q) = (m[p], m[q]);
            m[p] = std::array::from_fn(|k| c * row_p[k] - s * row_q[k]);
            m[q] = std::array::from_fn(|k| s * row_p[k] + c * row_q[k]);
        }
    }
    ([m[0][0], m[1][1], m[2][2]], v)
}

/// Make the sign of an axis predictable: its largest component is positive.
fn orient(v: V3) -> V3 {
    // Later axes win a tie, so a tilted normal prefers pointing up (+Z).
    let big = (1..3).fold(0, |best, k| {
        if v[k].abs() >= v[best].abs() * (1. - 1e-9) {
            k
        } else {
            best
        }
    });
    if v[big] < 0. { scale(v, -1.) } else { v }
}

fn fit_plane(points: &[V3], stop: &dyn Fn() -> bool) -> Result<PlaneFrame, String> {
    if points.len() < 3 {
        return Err("平面を決めるには 3 点以上が必要です。".into());
    }
    let first = points[0];
    let count = points.len() as f64;
    let mut mean = [0.; 3];
    for p in points {
        mean = add(mean, sub(*p, first));
    }
    let centre = add(first, scale(mean, 1. / count));
    let spread = points
        .iter()
        .flat_map(|p| sub(*p, centre))
        .fold(0f64, |acc, c| acc.max(c.abs()));
    if !spread.is_finite() || spread <= TINY {
        return Err("点がすべて同じ場所にあります。".into());
    }
    let mut cov = [[0.; 3]; 3];
    for (k, p) in points.iter().enumerate() {
        if k % 1024 == 0 {
            cancelled(stop)?;
        }
        let d = scale(sub(*p, centre), 1. / spread);
        for (row, dr) in cov.iter_mut().zip(d) {
            for (cell, dc) in row.iter_mut().zip(d) {
                *cell += dr * dc;
            }
        }
    }
    let (values, vectors) = jacobi3(cov);
    let mut order = [0usize, 1, 2];
    order.sort_by(|p, q| values[*q].total_cmp(&values[*p]));
    let column = |k: usize| {
        [
            vectors[0][order[k]],
            vectors[1][order[k]],
            vectors[2][order[k]],
        ]
    };
    let [largest, middle, smallest] = order.map(|k| values[k]);
    if values.iter().any(|v| !v.is_finite()) || largest <= 0. {
        return Err("平面近似の共分散が退化しています。".into());
    }
    if middle <= FLAT_RATIO * largest {
        return Err("点が一直線上にあり、平面が決まりません。".into());
    }
    // A repeated (or numerically indistinguishable) smallest eigenvalue
    // leaves the normal undetermined, even when the cloud has full rank.
    if middle - smallest <= NORMAL_GAP_RATIO * largest {
        return Err("点群から一意な平面の法線を推定できません。".into());
    }
    let x = unit(orient(column(0)))?;
    let z = unit(orient(column(2)))?;
    let y = unit(cross(z, x))?;
    let z = unit(cross(x, y))?;
    Ok(PlaneFrame {
        origin: centre,
        x,
        y,
        z,
    })
}

/// Union-find root with path halving; parents only ever point to smaller indices.
fn root(parent: &mut [usize], start: usize) -> usize {
    let mut at = start;
    loop {
        let up = parent.get(at).copied().unwrap_or(at);
        if up == at {
            return at;
        }
        let grand = parent.get(up).copied().unwrap_or(up);
        if let Some(slot) = parent.get_mut(at) {
            *slot = grand;
        }
        at = grand;
    }
}

fn group_points(
    points: &[V3],
    distance: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    if !(distance.is_finite() && distance > 0.) {
        return Err("つなぐ距離は 0 より大きくしてください。".into());
    }
    let cell = |p: V3| -> [i64; 3] { std::array::from_fn(|k| (p[k] / distance).floor() as i64) };
    let mut grid: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    let mut parent: Vec<usize> = (0..points.len()).collect();
    let limit = distance * distance;
    for (index, p) in points.iter().enumerate() {
        if index % 128 == 0 {
            cancelled(stop)?;
        }
        let c = cell(*p);
        for dx in -1i64..=1 {
            for dy in -1i64..=1 {
                for dz in -1i64..=1 {
                    let key = [
                        c[0].saturating_add(dx),
                        c[1].saturating_add(dy),
                        c[2].saturating_add(dz),
                    ];
                    let Some(near) = grid.get(&key) else {
                        continue;
                    };
                    for &other in near {
                        let (ra, rb) = (root(&mut parent, index), root(&mut parent, other));
                        if ra == rb {
                            continue;
                        }
                        let q = points.get(other).copied().unwrap_or(*p);
                        let d = sub(*p, q);
                        if dot(d, d) <= limit
                            && let Some(slot) = parent.get_mut(ra.max(rb))
                        {
                            *slot = ra.min(rb);
                        }
                    }
                }
            }
        }
        grid.entry(c).or_default().push(index);
    }
    let mut names: HashMap<usize, f64> = HashMap::new();
    let mut out = Vec::with_capacity(points.len());
    for index in 0..points.len() {
        let r = root(&mut parent, index);
        let next = names.len() as f64;
        out.push(Value::Number(*names.entry(r).or_insert(next)));
    }
    Ok(out)
}

pub fn run_list(
    kind: K,
    lists: &[&[Value]],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    let list: &[Value] = lists.first().copied().unwrap_or(&[]);
    if list.len() > MAX_ITEMS {
        return Err("リストが長すぎます。要素の数を減らしてください。".into());
    }
    match kind {
        K::PlaneFit => {
            let part = setting(lists, 1)?;
            if !(0. ..=3.).contains(&part) {
                return Err("部品の番号は 0〜3 にしてください。".into());
            }
            fit_plane(&points_of(list)?, stop)?.part(part.round() as usize)
        }
        K::PointClosestN => {
            let points = points_of(list)?;
            let target = match lists.get(1).and_then(|l| l.first()) {
                Some(Value::Point(p)) if finite_point(*p) => *p,
                _ => return Err("基準の点を接続してください。".into()),
            };
            let count = setting(lists, 2)?;
            if !count.is_finite() || count < 1. || count.fract() != 0. {
                return Err("個数は 1 以上の整数にしてください。".into());
            }
            let mut order: Vec<(bool, f64, usize)> = points
                .iter()
                .enumerate()
                .map(|(k, p)| {
                    let d = sub(*p, target);
                    let squared = dot(d, d);
                    // Retain the ordinary squared comparison, but use a stable
                    // length below its normal range, where distinct distances
                    // can round to the same subnormal value (or to zero).
                    if squared < f64::MIN_POSITIVE {
                        (false, d[0].hypot(d[1]).hypot(d[2]), k)
                    } else {
                        (true, squared, k)
                    }
                })
                .collect();
            order.sort_by(|p, q| p.0.cmp(&q.0).then(p.1.total_cmp(&q.1)).then(p.2.cmp(&q.2)));
            Ok(order
                .into_iter()
                .take(count as usize)
                .filter_map(|(_, _, k)| points.get(k).map(|p| Value::Point(*p)))
                .collect())
        }
        K::PointGroups => group_points(&points_of(list)?, setting(lists, 1)?, stop),
        K::VectorSum => {
            let vectors = points_of(list)?;
            if vectors.is_empty() {
                return Ok(Vec::new());
            }
            let mut sum = [0.; 3];
            let mut coordinates = Vec::with_capacity(vectors.len());
            for (axis, total) in sum.iter_mut().enumerate() {
                coordinates.extend(vectors.iter().map(|v| v[axis]));
                *total = crate::number_aggregates::sum_divided(&coordinates, 1, stop)?;
                coordinates.clear();
            }
            point(sum)
        }
        _ => Err("このノードはリストでは計算できません。".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, PI, TAU};

    fn items(kind: K, values: &[Value]) -> Result<Vec<Value>, String> {
        let refs: Vec<&Value> = values.iter().collect();
        run_item(kind, &refs, &|| false)
    }
    fn list(kind: K, lists: &[&[Value]]) -> Result<Vec<Value>, String> {
        run_list(kind, lists, &|| false)
    }
    fn nums(values: &[f64]) -> Vec<Value> {
        values.iter().map(|v| Value::Number(*v)).collect()
    }
    fn pts(values: &[V3]) -> Vec<Value> {
        values.iter().map(|p| Value::Point(*p)).collect()
    }
    fn p(result: Result<Vec<Value>, String>) -> V3 {
        match result.as_deref() {
            Ok([Value::Point(p)]) => *p,
            other => panic!("unexpected {other:?}"),
        }
    }
    fn x(result: Result<Vec<Value>, String>) -> f64 {
        match result.as_deref() {
            Ok([Value::Number(v)]) => *v,
            other => panic!("unexpected {other:?}"),
        }
    }
    fn near(a: V3, b: V3) {
        assert!(length(sub(a, b)) < 1e-9, "{a:?} != {b:?}");
    }
    fn mixed(points: &[V3], tail: &[f64]) -> Vec<Value> {
        let mut v = pts(points);
        v.extend(nums(tail));
        v
    }

    #[test]
    fn every_kind_has_a_spec_and_nothing_else_does() {
        for kind in K::all() {
            assert_eq!(is_kind(*kind), spec(*kind).is_some(), "{kind:?}");
            assert!(!(is_item_kind(*kind) && is_list_kind(*kind)), "{kind:?}");
        }
        assert_eq!(ITEM_KINDS.len() + LIST_KINDS.len(), 18);
    }

    #[test]
    fn plane_value_builds_from_points_and_deconstructs_to_parts() {
        let origin = [2., -3., 4.];
        let made = items(
            K::ConstructPlane,
            &pts(&[origin, [5., 0., 0.], [0., 2., 0.]]),
        )
        .unwrap();
        let plane = match made.as_slice() {
            [Value::Plane(plane)] => *plane,
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(plane.origin, origin);
        assert_eq!(plane.x_axis, [1., 0., 0.]);
        assert_eq!(plane.y_axis, [0., 1., 0.]);

        let part = |n: f64| {
            p(items(
                K::DeconstructPlane,
                &[Value::Plane(plane), Value::Number(n)],
            ))
        };
        near(part(0.), origin);
        near(part(1.), [1., 0., 0.]);
        near(part(2.), [0., 1., 0.]);
        near(part(3.), [0., 0., 1.]);

        // A tilted frame and the existing Plane From Normal output agree on the normal.
        let tilted = PlaneFrame::from_normal([1., 2., 3.], [0., 0., 2.])
            .unwrap()
            .to_plane();
        let part_of_tilted = |n: f64| {
            p(items(
                K::DeconstructPlane,
                &[Value::Plane(tilted), Value::Number(n)],
            ))
        };
        near(part_of_tilted(3.), [0., 0., 1.]);

        // Parallel axes do not make a plane, and a point is not a plane input.
        assert!(
            items(
                K::ConstructPlane,
                &pts(&[[0., 0., 0.], [1., 0., 0.], [2., 0., 0.]])
            )
            .is_err()
        );
        assert!(
            items(
                K::DeconstructPlane,
                &[Value::Point(origin), Value::Number(0.)]
            )
            .is_err()
        );
    }

    #[test]
    fn angles() {
        let plane = |a: V3, b: V3, n: [f64; 3]| {
            let mut v = pts(&[a, b]);
            v.extend(nums(&n));
            x(items(K::VectorPlaneAngle, &v))
        };
        let (ex, ey) = ([1., 0., 0.], [0., 1., 0.]);
        assert!((plane(ex, ey, [0., 0., 1.]) - FRAC_PI_2).abs() < 1e-12);
        assert!((plane(ey, ex, [0., 0., 1.]) - 3. * FRAC_PI_2).abs() < 1e-12);
        assert!((plane(ex, ey, [0., 0., -1.]) - 3. * FRAC_PI_2).abs() < 1e-12);
        assert!(plane(ex, [2., 0., 5.], [0., 0., 1.]).abs() < 1e-12);
        assert!((plane(ex, [-1., 0., 0.], [0., 0., 1.]) - PI).abs() < 1e-12);
        assert!(items(K::VectorPlaneAngle, &mixed(&[ex, ey], &[1., 0., 0.])).is_err());
        assert!(items(K::VectorPlaneAngle, &mixed(&[ex, ey], &[0., 0., 0.])).is_err());
        let a3 = items(
            K::PointAngle3,
            &pts(&[[1., 0., 0.], [0., 0., 0.], [0., 1., 0.]]),
        );
        assert!((x(a3) - FRAC_PI_2).abs() < 1e-12);
        let straight = items(
            K::PointAngle3,
            &pts(&[[1., 0., 0.], [0., 0., 0.], [-3., 0., 0.]]),
        );
        assert!((x(straight) - PI).abs() < 1e-12);
        assert!(
            items(
                K::PointAngle3,
                &pts(&[[0., 0., 0.], [0., 0., 0.], [1., 0., 0.]])
            )
            .is_err()
        );
        assert!(plane(ex, ey, [0., 0., 1.]) < TAU);
    }

    #[test]
    fn reflection_and_projection() {
        let n = [0., 0., 5.];
        near(
            p(items(K::VectorReflect, &pts(&[[1., 2., -3.], n]))),
            [1., 2., 3.],
        );
        near(
            p(items(K::VectorPlaneProject, &pts(&[[1., 2., -3.], n]))),
            [1., 2., 0.],
        );
        assert!(items(K::VectorReflect, &pts(&[[1., 0., 0.], [0., 0., 0.]])).is_err());
    }

    #[test]
    fn barycentric_and_projection_along() {
        let hit = |d: V3| {
            items(
                K::PointProjectAlong,
                &pts(&[[1., 1., 4.], d, [0., 0., 1.], [0., 0., 1.]]),
            )
        };
        near(p(hit([0., 0., -1.])), [1., 1., 1.]);
        near(p(hit([1., 0., -3.])), [2., 1., 1.]);
        near(p(hit([0., 0., 2.])), [1., 1., 1.]);
        assert!(hit([1., 0., 0.]).is_err());
    }

    #[test]
    fn plane_frame_contract_preserves_axes_and_legacy_parts() {
        let origin = [4., -2., 6.];
        let frame = PlaneFrame::from_axes(origin, [5., 0., 0.], [3., 7., 0.]).unwrap();
        let [o, x, y, z] = frame.parts();
        assert_eq!(o, origin);
        near(x, [1., 0., 0.]);
        near(y, [0., 1., 0.]);
        near(z, [0., 0., 1.]);
        for normal in [[0., 0., 1.], [0., 0., -1.], [1., 2., 3.]] {
            let parts = PlaneFrame::from_normal(origin, normal).unwrap().parts();
            for (index, expected) in parts.into_iter().enumerate() {
                let legacy = p(items(
                    K::PlaneFromNormal,
                    &mixed(&[origin, normal], &[index as f64]),
                ));
                near(legacy, expected);
            }
            let [o, x, y, z] = parts;
            assert_eq!(o, origin);
            near(cross(x, y), z);
            assert!(dot(x, y).abs() < 1e-12);
            assert!((length(z) - 1.).abs() < 1e-12);
        }
    }

    #[test]
    fn plane_frame_rejects_nonfinite_and_degenerate_directions() {
        let o = [0.; 3];
        let x = [1., 0., 0.];
        let y = [0., 1., 0.];
        assert!(PlaneFrame::from_axes(o, x, x).is_err());
        assert!(PlaneFrame::from_axes(o, o, y).is_err());
        assert!(PlaneFrame::from_axes(o, x, [f64::NAN, 1., 0.]).is_err());
        assert!(PlaneFrame::from_axes([f64::INFINITY, 0., 0.], x, y).is_err());
        assert!(PlaneFrame::from_normal(o, o).is_err());
        assert!(PlaneFrame::from_normal(o, [0., 0., f64::INFINITY]).is_err());
        assert!(PlaneFrame::from_normal([f64::NAN, 0., 0.], y).is_err());
    }

    #[test]
    fn plane_frame_from_normal_is_deterministic_right_handed_and_pole_stable() {
        let origin = [2., -3., 4.];
        let normals = [
            [0., 0., 1.],
            [2f64.powi(-40), -2f64.powi(-39), 1.],
            [2f64.powi(-40), -2f64.powi(-39), -1.],
            [1., 0., 0.],
            [-1., 0., 0.],
            [0., 1., 0.],
            [0., -1., 0.],
            [1., 2., 3.],
            [-1., 2., 3.],
            [1., -2., 3.],
            [1., 2., -3.],
            [-1., -2., 3.],
            [-1., 2., -3.],
            [1., -2., -3.],
            [-1., -2., -3.],
            [1e200, -2e200, 3e200],
        ];
        for normal in normals {
            let [o, x, y, z] = PlaneFrame::from_normal(origin, normal).unwrap().parts();
            assert_eq!(o, origin);
            let expected_z = unit(normal).unwrap();
            assert!(
                dot(z, expected_z) > 1. - 1e-12,
                "normal={normal:?}, z={z:?}"
            );
            assert!((length(x) - 1.).abs() < 1e-12);
            assert!((length(y) - 1.).abs() < 1e-12);
            assert!((length(z) - 1.).abs() < 1e-12);
            assert!(dot(x, y).abs() < 1e-12);
            assert!(dot(x, z).abs() < 1e-12);
            assert!(dot(y, z).abs() < 1e-12);
            near(cross(x, y), z);
            let opposite = PlaneFrame::from_normal(origin, [-normal[0], -normal[1], -normal[2]])
                .unwrap()
                .parts();
            near(opposite[1], x);
            near(opposite[2], scale(y, -1.));
            near(opposite[3], scale(z, -1.));
        }
        let north = PlaneFrame::from_normal(origin, [2f64.powi(-40), -2f64.powi(-39), 1.])
            .unwrap()
            .parts();
        near(north[1], [1., 0., 0.]);
        near(north[2], [0., 1., 0.]);
        let south = PlaneFrame::from_normal(origin, [2f64.powi(-40), -2f64.powi(-39), -1.])
            .unwrap()
            .parts();
        near(south[1], [1., 0., 0.]);
        near(south[2], [0., -1., 0.]);
        near(
            PlaneFrame::from_normal(origin, [1., 0., 0.])
                .unwrap()
                .parts()[1],
            [0., 1., 0.],
        );
        let tied = PlaneFrame::from_normal(origin, [1., 1., 1.])
            .unwrap()
            .parts();
        let tie_z = unit([1., 1., 1.]).unwrap();
        let tie_x = unit(sub([1., 0., 0.], scale(tie_z, dot([1., 0., 0.], tie_z)))).unwrap();
        near(tied[1], tie_x);
    }

    #[test]
    fn plane_frame_from_points_is_scale_invariant_and_preserves_order() {
        let origin = [2., -3., 4.];
        for scale in [1e-4, 1., 1e4] {
            let x_point = [origin[0] + scale, origin[1], origin[2]];
            let plane_point = [origin[0] + scale, origin[1] + scale * 1e-6, origin[2]];
            let [o, x, y, z] = PlaneFrame::from_points(origin, x_point, plane_point)
                .unwrap()
                .parts();
            assert_eq!(o, origin);
            near(x, [1., 0., 0.]);
            near(y, [0., 1., 0.]);
            near(z, [0., 0., 1.]);
            near(cross(x, y), z);

            let node_parts: Vec<_> = (0..=3)
                .map(|part| {
                    p(items(
                        K::PlaneFromLinePoint,
                        &mixed(&[origin, x_point, plane_point], &[part as f64]),
                    ))
                })
                .collect();
            assert_eq!(node_parts[0], origin);
            near(node_parts[1], x);
            near(node_parts[2], y);
            near(node_parts[3], z);
        }
        let reversed = PlaneFrame::from_points(
            origin,
            [origin[0] + 1., origin[1], origin[2]],
            [origin[0] + 1., origin[1] - 1e-6, origin[2]],
        )
        .unwrap()
        .parts();
        near(reversed[1], [1., 0., 0.]);
        near(reversed[2], [0., -1., 0.]);
        near(reversed[3], [0., 0., -1.]);
    }

    #[test]
    fn plane_frame_from_points_rejects_degenerate_and_nonfinite_inputs() {
        let origin = [0.; 3];
        assert!(PlaneFrame::from_points(origin, origin, [0., 1., 0.]).is_err());
        assert!(PlaneFrame::from_points(origin, [1., 0., 0.], [2., 0., 0.]).is_err());
        assert!(PlaneFrame::from_points(origin, [1., 0., 0.], [2., 1e-10, 0.]).is_err());
        assert!(PlaneFrame::from_points(origin, [1., 0., 0.], [2., 1e-8, 0.]).is_ok());
        assert!(PlaneFrame::from_points(origin, [f64::INFINITY, 0., 0.], [0., 1., 0.]).is_err());
        assert!(PlaneFrame::from_points(origin, [1., 0., 0.], [f64::NAN, 1., 0.]).is_err());
        assert!(PlaneFrame::from_points([f64::NAN, 0., 0.], [1., 0., 0.], [0., 1., 0.]).is_err());
    }

    #[test]
    fn planes() {
        let from = |origin: V3, normal: V3, part: f64| {
            p(items(
                K::PlaneFromNormal,
                &mixed(&[origin, normal], &[part]),
            ))
        };
        near(from([1., 2., 3.], [0., 0., 4.], 0.), [1., 2., 3.]);
        near(from([0., 0., 0.], [0., 0., 4.], 1.), [1., 0., 0.]);
        near(from([0., 0., 0.], [0., 0., 4.], 2.), [0., 1., 0.]);
        near(from([0., 0., 0.], [0., 0., 4.], 3.), [0., 0., 1.]);
        near(from([0., 0., 0.], [0., 0., -1.], 1.), [1., 0., 0.]);
        near(from([0., 0., 0.], [0., 0., -1.], 2.), [0., -1., 0.]);
        let (xs, ys, zs) = (
            from([0., 0., 0.], [1., 1., 1.], 1.),
            from([0., 0., 0.], [1., 1., 1.], 2.),
            from([0., 0., 0.], [1., 1., 1.], 3.),
        );
        near(cross(xs, ys), zs);
        assert!(dot(xs, ys).abs() < 1e-12 && dot(xs, zs).abs() < 1e-12);
        assert!((length(xs) - 1.).abs() < 1e-12);
        assert!(items(K::PlaneFromNormal, &mixed(&[[0.; 3], [0.; 3]], &[3.])).is_err());
        assert!(items(K::PlaneFromNormal, &mixed(&[[0.; 3], [0., 0., 1.]], &[4.])).is_err());

        let frame = [[1., 1., 1.], [2., 0., 0.], [0., 5., 0.]];
        near(
            p(items(K::PlaneOffsetNormal, &mixed(&frame, &[3.]))),
            [1., 1., 4.],
        );
        near(
            p(items(K::PlaneOffsetNormal, &mixed(&frame, &[-1.]))),
            [1., 1., 0.],
        );
        let flip = |part: f64| p(items(K::PlaneFlip, &mixed(&frame, &[part])));
        near(flip(1.), [1., 0., 0.]);
        near(flip(2.), [0., -1., 0.]);
        near(flip(3.), [0., 0., -1.]);
        near(flip(0.), [1., 1., 1.]);
        let dec = |part: f64| p(items(K::PlaneDeconstruct, &mixed(&frame, &[part])));
        near(dec(2.), [0., 1., 0.]);
        near(dec(3.), [0., 0., 1.]);
        let parallel = [[0.; 3], [1., 0., 0.], [3., 0., 0.]];
        assert!(items(K::PlaneDeconstruct, &mixed(&parallel, &[3.])).is_err());

        let line = |pp: V3, part: f64| {
            items(
                K::PlaneFromLinePoint,
                &mixed(&[[0., 0., 0.], [4., 0., 0.], pp], &[part]),
            )
        };
        near(p(line([1., 3., 0.], 2.)), [0., 1., 0.]);
        near(p(line([1., 3., 0.], 3.)), [0., 0., 1.]);
        near(p(line([1., 0., 3.], 3.)), [0., -1., 0.]);
        assert!(line([2., 0., 0.], 3.).is_err());

        let dist = |pp: V3| {
            x(items(
                K::PlaneSignedDistance,
                &pts(&[pp, [0., 0., 1.], [0., 0., 2.]]),
            ))
        };
        assert!((dist([5., 5., 4.]) - 3.).abs() < 1e-12);
        assert!((dist([5., 5., -1.]) + 2.).abs() < 1e-12);
        assert!(dist([0., 0., 1.]).abs() < 1e-12);
    }

    #[test]
    fn near_world_z_plane_parts_roundtrip_the_given_normal() {
        let origin = [2., -3., 4.];
        // Dyadic components survive the graph unmodified. Exercise near each
        // pole, both signs of the X deviation, exact poles, and a normal just
        // outside the near-pole fallback.
        for normal in [
            [2f64.powi(-31), 2f64.powi(-32), 1.],
            [-2f64.powi(-31), 2f64.powi(-32), -1.],
            [2f64.powi(-34), -2f64.powi(-33), -1.],
            [2f64.powi(-29), 2f64.powi(-30), 1.],
            [0., 0., 2.],
            [0., 0., -2.],
        ] {
            let part = |part| {
                p(items(
                    K::PlaneFromNormal,
                    &mixed(&[origin, normal], &[part]),
                ))
            };
            assert_eq!(part(0.), origin);
            let (x, y, z) = (part(1.), part(2.), part(3.));
            assert!((length(x) - 1.).abs() <= 8. * f64::EPSILON);
            assert!((length(y) - 1.).abs() <= 8. * f64::EPSILON);
            assert!(dot(x, z).abs() <= 8. * f64::EPSILON, "{x:?} · {z:?}");
            let recovered = p(items(K::PlaneDeconstruct, &mixed(&[origin, x, y], &[3.])));
            for axis in 0..3 {
                assert!((cross(x, y)[axis] - z[axis]).abs() <= 8. * f64::EPSILON);
                assert!((recovered[axis] - z[axis]).abs() <= 8. * f64::EPSILON);
            }
            if normal[0] == 0. {
                assert_eq!(x, [1., 0., 0.]);
                assert_eq!(y, [0., normal[2].signum(), 0.]);
            }
        }
    }

    #[test]
    fn collinear() {
        let test = |c: V3, tol: f64| {
            x(items(
                K::PointsCollinear,
                &mixed(&[[0., 0., 0.], [4., 0., 0.], c], &[tol]),
            ))
        };
        assert_eq!(test([9., 0., 0.], 0.001), 1.);
        assert_eq!(test([2., 0.5, 0.], 0.001), 0.);
        assert_eq!(test([2., 0.5, 0.], 0.6), 1.);
        let same = items(
            K::PointsCollinear,
            &mixed(&[[1., 1., 1.], [1., 1., 1.], [5., 0., 0.]], &[0.001]),
        );
        assert_eq!(x(same), 1.);
    }

    #[test]
    fn fit_plane_finds_a_tilted_sheet() {
        let flat = pts(&[
            [-4., -1., 2.],
            [4., -1., 2.],
            [4., 1., 2.],
            [-4., 1., 2.],
            [0., 0., 2.],
        ]);
        let part = |k: f64| p(list(K::PlaneFit, &[&flat, &nums(&[k])]));
        near(part(0.), [0., 0., 2.]);
        near(part(1.), [1., 0., 0.]);
        near(part(2.), [0., 1., 0.]);
        near(part(3.), [0., 0., 1.]);
        // A sheet tilted 45 degrees about the Y axis.
        let tilted = pts(&[[-3., -1., -3.], [3., -1., 3.], [3., 1., 3.], [-3., 1., -3.]]);
        let n = p(list(K::PlaneFit, &[&tilted, &nums(&[3.])]));
        let r = 0.5f64.sqrt();
        near(n, [-r, 0., r]);
        assert!(list(K::PlaneFit, &[&pts(&[[0.; 3], [1., 0., 0.]]), &nums(&[3.])]).is_err());
        let line = pts(&[[0.; 3], [1., 1., 1.], [2., 2., 2.], [3., 3., 3.]]);
        assert!(list(K::PlaneFit, &[&line, &nums(&[3.])]).is_err());
        let same = pts(&[[1.; 3], [1.; 3], [1.; 3]]);
        assert!(list(K::PlaneFit, &[&same, &nums(&[3.])]).is_err());
        assert!(list(K::PlaneFit, &[&flat, &nums(&[7.])]).is_err());
    }

    #[test]
    fn nearest_points_and_groups() {
        let cloud = pts(&[[10., 0., 0.], [1., 0., 0.], [-1., 0., 0.], [3., 0., 0.]]);
        let target = pts(&[[0., 0., 0.]]);
        let nearest = list(K::PointClosestN, &[&cloud, &target, &nums(&[3.])]);
        assert_eq!(
            nearest,
            Ok(pts(&[[1., 0., 0.], [-1., 0., 0.], [3., 0., 0.]]))
        );
        let all = list(K::PointClosestN, &[&cloud, &target, &nums(&[99.])]);
        assert_eq!(all.map(|v| v.len()), Ok(4));
        assert!(list(K::PointClosestN, &[&cloud, &[], &nums(&[1.])]).is_err());
        assert!(list(K::PointClosestN, &[&cloud, &target, &nums(&[0.])]).is_err());
        // The public adapter must not truncate a fractional count to an integer.
        assert!(list(K::PointClosestN, &[&cloud, &target, &nums(&[2.5])]).is_err());

        let group = pts(&[
            [0., 0., 0.],
            [10., 0., 0.],
            [1., 0., 0.],
            [2., 0., 0.],
            [11., 0., 0.],
            [50., 50., 50.],
        ]);
        assert_eq!(
            list(K::PointGroups, &[&group, &nums(&[1.5])]),
            Ok(nums(&[0., 1., 0., 0., 1., 2.]))
        );
        assert_eq!(
            list(K::PointGroups, &[&group, &nums(&[0.5])]),
            Ok(nums(&[0., 1., 2., 3., 4., 5.]))
        );
        assert!(list(K::PointGroups, &[&group, &nums(&[0.])]).is_err());
        assert_eq!(list(K::PointGroups, &[&[], &nums(&[1.])]), Ok(Vec::new()));
        let line: Vec<V3> = (0..200).map(|k| [k as f64, 0., 0.]).collect();
        let one = list(K::PointGroups, &[&pts(&line), &nums(&[1.])]).unwrap();
        assert!(one.iter().all(|v| *v == Value::Number(0.)));
    }

    #[test]
    fn numbers_points_and_sums() {
        let cloud = pts(&[[1., 2., 3.], [4., 5., 6.]]);
        near(p(list(K::VectorSum, &[&cloud])), [5., 7., 9.]);
        assert_eq!(list(K::VectorSum, &[&[]]), Ok(Vec::new()));
        assert!(list(K::VectorSum, &[&nums(&[1.])]).is_err());
    }

    #[test]
    fn huge_and_degenerate_input_is_an_error_not_a_panic() {
        let big = 1e300;
        let hostile = pts(&[[big, big, big], [-big, big, 0.], [0., 0., 0.]]);
        for kind in ITEM_KINDS {
            let spec = spec(*kind).unwrap();
            let mut args: Vec<Value> = Vec::new();
            for input in spec.inputs {
                args.push(if input.default.is_some() {
                    Value::Number(big)
                } else {
                    hostile[args.len() % 3].clone()
                });
            }
            let _ = items(*kind, &args);
            let zeros: Vec<Value> = spec
                .inputs
                .iter()
                .map(|input| {
                    if input.default.is_some() {
                        Value::Number(0.)
                    } else {
                        Value::Point([0.; 3])
                    }
                })
                .collect();
            let _ = items(*kind, &zeros);
        }
        let _ = list(K::PlaneFit, &[&hostile, &nums(&[3.])]);
        let _ = list(K::PointGroups, &[&hostile, &nums(&[1e-6])]);
        let _ = list(K::PointClosestN, &[&hostile, &hostile, &nums(&[2.])]);
    }
}
