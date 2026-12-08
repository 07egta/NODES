//! Grasshopper-style components that were still missing after the curve / maths /
//! mesh batches: coordinate conversion, a few set helpers, two transforms, polyline
//! curve helpers and mesh editing queries.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//!
//! Reworked from the closed pull requests #50, #7 and #9 onto the current main. Only
//! components that were not already registered under another name are kept. Every
//! node uses the existing value types: curves made here are plain polylines (no
//! exact geometry) and curve measurements read the display points, so the results
//! are close to, but not always identical with, an exact NURBS evaluation.
use crate::engine::{
    cancelled, cross, dot, finite_point, length, map_affine_shape, num, shape, sub,
};
use crate::model::{
    Curve, DataType, MAX_ITEMS, MAX_TOTAL_WEIGHT, Mesh, NodeKind as K, NodeSpec, Value, g, i, n,
};
use std::collections::BTreeMap;
use std::f64::consts::TAU;
use std::sync::Arc;

const BIG: f64 = 1e12;
const EPS: f64 = 1e-12;
/// Faces handled by one mesh node, so a single node cannot build an enormous result.
const MAX_FACES: usize = 16_384;
/// Faces that get a circle polygon each.
const MAX_CIRCLE_FACES: usize = 2_048;
/// Largest number of copies made by the 3D box array.
const MAX_COPIES: usize = 1_024;

const ITEM_KINDS: &[K] = &[
    K::PointBarycentric,
    K::PointToPolar,
    K::PointToCylindrical,
    K::BoxArray,
    K::CameraObscura,
    K::CurveTangentAtLength,
    K::CurveShortestSegment,
    K::CurveLongestSegment,
    K::CurvePolygonCenterVertices,
    K::CurvePolygonCenterEdges,
    K::CurveRectangleThree,
    K::CurveIncircle,
    K::CurveInEllipse,
    K::CurveLineFour,
    K::CurveCircleCircleXy,
    K::CurveOrientationXy,
    K::CurvePlaneNormal,
    K::CurveHorizontalFrameX,
    K::CurveFrameCircle,
    K::MeshFaceAspectRatio,
    K::MeshInteriorEdges,
    K::MeshFaceCircles,
    K::MeshTriangle,
    K::MeshQuad,
];

const LIST_KINDS: &[K] = &[
    K::PointsToNumbers,
    K::NumbersToPoints,
    K::SetDisjoint,
    K::MeshDeleteFaces,
    K::MeshDeleteVertices,
    K::MeshCullFaces,
    K::MeshCullVertices,
];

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

const SEGMENTS: crate::model::InputSpec = i("segments", "円周の分割数", 48., 8., 512.);

pub fn spec(kind: K) -> Option<&'static NodeSpec> {
    use DataType as D;
    match kind {
        K::PointBarycentric => node_spec!(
            "重心座標から点",
            "数値",
            "点 A・B・C を重み U・V・W で混ぜた点。重みは合計が 1 になるよう自動で割ります。合計が 0 のときはエラーです。",
            "barycentric point triangle 重心座標 三角形 補間",
            D::Point,
            [
                g("a", "点 A", D::Point),
                g("b", "点 B", D::Point),
                g("c", "点 C", D::Point),
                n("u", "重み U", 1., -BIG, BIG, 0.01),
                n("v", "重み V", 1., -BIG, BIG, 0.01),
                n("w", "重み W", 1., -BIG, BIG, 0.01)
            ]
        ),
        K::PointToPolar => node_spec!(
            "点を極座標へ変換",
            "数値",
            "世界座標の原点を基準に、方位角 [0, 2π)・仰角 [-π/2, π/2]（いずれもラジアン）・原点からの距離（点と同じ長さ単位）をこの順に返します。方位角は +X 軸から +Y 方向へ反時計回りです。原点では両角を 0、Z 軸上では方位角を 0 とします。",
            "to polar point spherical coordinates 球面座標 方位角 仰角",
            D::Number,
            [g("point", "点", D::Point)]
        ),
        K::PointToCylindrical => node_spec!(
            "点を円筒座標へ変換",
            "数値",
            "世界座標の原点を基準に、方位角 [0, 2π)（ラジアン）・XY 平面上の半径・Z 座標をこの順に返します。方位角は +X 軸から +Y 方向へ反時計回りです。Z 軸上では方位角を 0 とします。",
            "point to cylindrical coordinates azimuth radius height 円筒座標 変換",
            D::Number,
            [g("point", "点", D::Point)]
        ),
        K::PointsToNumbers => node_spec!(
            "点リストを数値へ変換",
            "データ",
            "各点から座標を取り出して並べます。座標順序 123 は X, Y, Z、31 は Z, X。同じ軸を 2 回指定するとエラーです。",
            "points to numbers coordinate mask 座標 抽出",
            D::Number,
            [
                g("points", "点リスト", D::Point),
                i("mask", "座標順序 (1=X 2=Y 3=Z)", 123., 1., 321.)
            ]
        ),
        K::NumbersToPoints => node_spec!(
            "数値リストを点へ変換",
            "データ",
            "数値を座標順序に従って点にまとめます。123 は X, Y, Z、31 は Z, X（省いた軸は 0）。数が足りない組があるとエラーです。",
            "numbers to points coordinate mask 座標 組立",
            D::Point,
            [
                g("values", "数値リスト", D::Number),
                i("mask", "座標順序 (1=X 2=Y 3=Z)", 123., 1., 321.)
            ]
        ),
        K::SetDisjoint => node_spec!(
            "集合の共通要素なし",
            "データ",
            "数値と点の集合 A と B に共通する要素がなければ 1、1 つでもあれば 0 を返します。",
            "disjoint sets overlap 集合 互いに素 共通部分",
            D::Number,
            [g("a", "集合 A", D::Any), g("b", "集合 B", D::Any)]
        ),
        K::BoxArray => node_spec!(
            "箱状配列 3D",
            "配列",
            "形状を X・Y・Z 方向に並べて複製します。元の形も含めて最大 1024 個です。",
            "box array 3d grid lattice copy 立体 三次元 配列 複製",
            D::Geometry,
            [
                g("geometry", "形状", D::Geometry),
                i("nx", "X 個数", 2., 1., 64.),
                i("ny", "Y 個数", 2., 1., 64.),
                i("nz", "Z 個数", 2., 1., 64.),
                n("dx", "X 間隔", 20., -1e6, 1e6, 1.),
                n("dy", "Y 間隔", 20., -1e6, 1e6, 1.),
                n("dz", "Z 間隔", 20., -1e6, 1e6, 1.)
            ]
        ),
        K::CameraObscura => node_spec!(
            "点対称・拡縮",
            "変形",
            "中心点の反対側へ形を映し、中心からの距離に倍率をかけます。倍率 1 で点対称（ピンホールカメラの像）。",
            "camera obscura point mirror central inversion 点対称 中心反転",
            D::Geometry,
            [
                g("geometry", "形状", D::Geometry),
                g("center", "中心点", D::Point),
                n("factor", "倍率", 1., -1e6, 1e6, 0.1)
            ]
        ),
        K::CurveTangentAtLength => node_spec!(
            "弧長位置の接線",
            "曲線",
            "曲線の始点から指定した長さの位置での単位接線（XYZ）。「割合」を 1 にすると長さを 0〜1 の割合として扱います。正確な曲線は弧長と導関数から、折れ線はその辺から求めます。",
            "tangent at length curve evaluate 接線 弧長",
            D::Point,
            [
                g("curve", "曲線", D::Curve),
                n("length", "長さ", 10., 0., BIG, 0.1),
                i("normalized", "割合 (0:実寸 1:0〜1)", 0., 0., 1.)
            ]
        ),
        K::CurveShortestSegment => node_spec!(
            "ポリラインの最短辺長",
            "曲線",
            "曲線を結ぶ線分のうち、いちばん短いものの長さ。閉じた曲線は閉じる辺も含みます。",
            "shortest segment length polyline 最短 辺",
            D::Number,
            [g("curve", "曲線", D::Curve)]
        ),
        K::CurveLongestSegment => node_spec!(
            "ポリラインの最長辺長",
            "曲線",
            "曲線を結ぶ線分のうち、いちばん長いものの長さ。閉じた曲線は閉じる辺も含みます。",
            "longest segment length polyline 最長 辺",
            D::Number,
            [g("curve", "曲線", D::Curve)]
        ),
        K::CurvePolygonCenterVertices => node_spec!(
            "ポリラインの頂点中心",
            "曲線",
            "ポリラインの頂点の平均位置。閉じ目の重複した頂点は 1 度だけ数えます。",
            "polygon center vertex average 頂点 平均 中心",
            D::Point,
            [g("curve", "曲線", D::Curve)]
        ),
        K::CurvePolygonCenterEdges => node_spec!(
            "ポリラインの辺中心",
            "曲線",
            "各辺の中点を、辺の長さで重みづけして平均した位置。",
            "polygon center edge length average 辺 中心 重心",
            D::Point,
            [g("curve", "曲線", D::Curve)]
        ),
        K::CurveRectangleThree => node_spec!(
            "3点の長方形",
            "曲線",
            "A と B を結ぶ辺を 1 辺とし、C を通る反対側の辺を持つ長方形（閉じた折れ線）。C が AB の延長上にあるとエラーです。",
            "rectangle 3pt three points 長方形 3点",
            D::Curve,
            [
                g("a", "点 A", D::Point),
                g("b", "点 B", D::Point),
                g("c", "点 C", D::Point)
            ]
        ),
        K::CurveIncircle => node_spec!(
            "三角形の内接円",
            "曲線",
            "3 点の三角形の 3 辺すべてに接する円（折れ線で近似）。3 点が一直線上ならエラーです。",
            "incircle triangle inscribed circle 内接円 三角形",
            D::Curve,
            [
                g("a", "点 A", D::Point),
                g("b", "点 B", D::Point),
                g("c", "点 C", D::Point),
                SEGMENTS
            ]
        ),
        K::CurveInEllipse => node_spec!(
            "三角形の内接楕円",
            "曲線",
            "3 点の三角形の各辺の中点に接する楕円（シュタイナーの内接楕円、折れ線で近似）。",
            "inellipse steiner triangle inscribed ellipse 内接楕円",
            D::Curve,
            [
                g("a", "点 A", D::Point),
                g("b", "点 B", D::Point),
                g("c", "点 C", D::Point),
                SEGMENTS
            ]
        ),
        K::CurveLineFour => node_spec!(
            "ガイド線に投影した線分",
            "曲線",
            "点 A と点 B をガイド線（曲線の始点と終点を通る直線）へ垂直に投影し、その 2 点を結ぶ線分を作ります。",
            "line 4pt four points project guide 投影 線分",
            D::Curve,
            [
                g("guide", "ガイド線", D::Curve),
                g("a", "点 A", D::Point),
                g("b", "点 B", D::Point)
            ]
        ),
        K::CurveCircleCircleXy => node_spec!(
            "2円の交点 XY",
            "曲線",
            "XY 平面に平行な 2 つの円（中心と半径）の交点を返します。交わらなければ空、同じ円ならエラーです。Z は中心 A の高さを使います。",
            "circle circle intersection 円 交点",
            D::Point,
            [
                g("a", "中心 A", D::Point),
                n("ra", "半径 A", 30., 1e-6, BIG, 0.5),
                g("b", "中心 B", D::Point),
                n("rb", "半径 B", 30., 1e-6, BIG, 0.5)
            ]
        ),
        K::CurveOrientationXy => node_spec!(
            "閉曲線の向き XY",
            "曲線",
            "XY 平面に平行な閉じた曲線の向き。反時計回りなら 1、時計回りなら -1、面積がほぼ 0 なら 0。自己交差は調べません。",
            "curve orientation clockwise counterclockwise 向き 回り",
            D::Number,
            [g("curve", "曲線", D::Curve)]
        ),
        K::CurvePlaneNormal => node_spec!(
            "曲線の平面法線",
            "曲線",
            "平面上にある曲線の単位法線（XYZ）。曲線が平面から許容差より離れる、または一直線のときはエラーです。",
            "curve plane normal planar 平面 法線",
            D::Point,
            [
                g("curve", "曲線", D::Curve),
                n(
                    "tolerance",
                    "許容差（大きさに対する比）",
                    1e-6,
                    1e-12,
                    0.1,
                    1e-6
                )
            ]
        ),
        K::CurveHorizontalFrameX => node_spec!(
            "水平断面 X 軸",
            "曲線",
            "曲線上の位置（長さの割合 0〜1）での接線を XY 平面へ投影して単位化したベクトル。真上や真下を向く点ではエラーです。",
            "horizontal frame x curve 水平 接線",
            D::Point,
            [
                g("curve", "曲線", D::Curve),
                n("t", "位置 (長さの割合)", 0.5, 0., 1., 0.01)
            ]
        ),
        K::CurveFrameCircle => node_spec!(
            "曲線の垂直断面円",
            "曲線",
            "曲線上の位置（長さの割合 0〜1）を中心に、接線に垂直な円を作ります（折れ線で近似）。",
            "frame circle perpendicular curve section 断面 円",
            D::Curve,
            [
                g("curve", "曲線", D::Curve),
                n("t", "位置 (長さの割合)", 0.5, 0., 1., 0.01),
                n("radius", "半径", 5., 1e-6, BIG, 0.5),
                SEGMENTS
            ]
        ),
        K::MeshFaceAspectRatio => node_spec!(
            "面の縦横比",
            "立体",
            "三角形ごとに、最長辺 ÷ 最短の高さ を返します。小さいほど整った形で、細長い面ほど大きくなります。面積 0 の面があるとエラーです。",
            "mesh face aspect ratio quality 縦横比 品質",
            D::Number,
            [g("mesh", "メッシュ", D::Mesh)]
        ),
        K::MeshDeleteFaces => node_spec!(
            "面番号で面を削除",
            "立体",
            "0 から数えた面番号のリストで指定した面を取り除きます。使われなくなった頂点も整理します。範囲外の番号はエラーです。",
            "delete mesh faces index 面 削除",
            D::Mesh,
            [
                g("mesh", "メッシュ", D::Mesh),
                g("indices", "面番号のリスト", D::Number)
            ]
        ),
        K::MeshDeleteVertices => node_spec!(
            "頂点番号で頂点を削除",
            "立体",
            "0 から数えた頂点番号のリストで指定した頂点と、その頂点を使う面を取り除きます。範囲外の番号はエラーです。",
            "delete mesh vertices index 頂点 削除",
            D::Mesh,
            [
                g("mesh", "メッシュ", D::Mesh),
                g("indices", "頂点番号のリスト", D::Number)
            ]
        ),
        K::MeshCullFaces => node_spec!(
            "パターンで面を間引く",
            "立体",
            "0 と 1 のパターンを面の順に繰り返し当てはめ、1 の面を取り除きます。使われなくなった頂点も整理します。",
            "cull mesh faces pattern 面 間引き",
            D::Mesh,
            [
                g("mesh", "メッシュ", D::Mesh),
                g("pattern", "パターン (1:取り除く)", D::Number)
            ]
        ),
        K::MeshCullVertices => node_spec!(
            "パターンで頂点を間引く",
            "立体",
            "0 と 1 のパターンを頂点の順に繰り返し当てはめ、1 の頂点とその頂点を使う面を取り除きます。",
            "cull mesh vertices pattern 頂点 間引き",
            D::Mesh,
            [
                g("mesh", "メッシュ", D::Mesh),
                g("pattern", "パターン (1:取り除く)", D::Number)
            ]
        ),
        K::MeshInteriorEdges => node_spec!(
            "メッシュの内側の辺",
            "立体",
            "ちょうど 2 枚の面に共有されている辺を、2 点の曲線のリストで返します。外周の辺は含みません。面の数は 16384 まで。",
            "mesh interior edges 辺 内側",
            D::Curve,
            [g("mesh", "メッシュ", D::Mesh)]
        ),
        K::MeshFaceCircles => node_spec!(
            "面の外接円",
            "立体",
            "三角形 1 枚ずつの 3 頂点を通る円を、閉じた折れ線のリストで返します。面の数は 2048 まで。面積 0 の面はエラーです。",
            "mesh face circles circumcircle 外接円 面",
            D::Curve,
            [g("mesh", "メッシュ", D::Mesh), SEGMENTS]
        ),
        K::MeshTriangle => node_spec!(
            "3点から三角形メッシュ",
            "立体",
            "3 点を頂点にした 1 枚の三角形メッシュ。A, B, C の順が反時計回りのとき面の表が上を向きます。",
            "mesh triangle three points 三角形 メッシュ",
            D::Mesh,
            [
                g("a", "点 A", D::Point),
                g("b", "点 B", D::Point),
                g("c", "点 C", D::Point)
            ]
        ),
        K::MeshQuad => node_spec!(
            "4点から四角形メッシュ",
            "立体",
            "4 点を順に結んだ四角形を、2 枚の三角形（A-B-C と A-C-D）にしたメッシュ。",
            "mesh quad four points 四角形 メッシュ",
            D::Mesh,
            [
                g("a", "点 A", D::Point),
                g("b", "点 B", D::Point),
                g("c", "点 C", D::Point),
                g("d", "点 D", D::Point)
            ]
        ),
        _ => None,
    }
}

// ----------------------------------------------------------------- helpers

fn pt(a: &[&Value], index: usize) -> Result<[f64; 3], String> {
    match a.get(index).copied() {
        Some(Value::Point(p)) if finite_point(*p) => Ok(*p),
        Some(Value::Point(_)) => Err("点の座標が無効です。".into()),
        _ => Err("点を接続してください。".into()),
    }
}

/// Counter-clockwise azimuth from +X, canonicalized to [0, TAU).
/// The azimuth is undefined on the Z axis, so choose zero there.
fn canonical_azimuth(x: f64, y: f64) -> f64 {
    if x == 0. && y == 0. {
        return 0.;
    }
    let angle = y.atan2(x).rem_euclid(TAU);
    if angle >= TAU { 0. } else { angle }
}

fn curve_arg<'a>(a: &[&'a Value], index: usize) -> Result<&'a Arc<Curve>, String> {
    match a.get(index).copied() {
        Some(Value::Curve(c)) => Ok(c),
        _ => Err("曲線を接続してください。".into()),
    }
}

fn mesh_arg<'a>(a: &[&'a Value], index: usize) -> Result<&'a Arc<Mesh>, String> {
    match a.get(index).copied() {
        Some(Value::Mesh(m)) => Ok(m),
        _ => Err("メッシュを接続してください。".into()),
    }
}

fn number(x: f64) -> Result<Vec<Value>, String> {
    if x.is_finite() {
        Ok(vec![Value::Number(x)])
    } else {
        Err("計算結果が大きすぎます。".into())
    }
}

fn point(p: [f64; 3]) -> Result<Vec<Value>, String> {
    if finite_point(p) {
        Ok(vec![Value::Point(p)])
    } else {
        Err("計算結果が大きすぎます。".into())
    }
}

fn plain_curve(points: Vec<[f64; 3]>, closed: bool) -> Result<Value, String> {
    if points.len() < 2 {
        return Err("曲線には 2 点以上が必要です。".into());
    }
    if points.iter().any(|p| !finite_point(*p)) {
        return Err("曲線の座標が大きすぎます。".into());
    }
    Ok(Value::Curve(Arc::new(Curve {
        points,
        closed,
        geometry: None,
    })))
}

fn add3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale3(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn unit(a: [f64; 3]) -> Result<[f64; 3], String> {
    let l = length(a);
    if l > EPS && l.is_finite() {
        Ok(scale3(a, 1. / l))
    } else {
        Err("方向を決められません（長さが 0 です）。".into())
    }
}

/// Display points of a curve; a closed curve gets its closing point appended.
fn path(c: &Curve) -> Vec<[f64; 3]> {
    let mut p = c.points.clone();
    if c.closed
        && let Some(first) = p.first().copied()
        && p.last() != Some(&first)
    {
        p.push(first);
    }
    p
}

/// Vertices without a repeated closing point.
fn vertices(c: &Curve) -> Vec<[f64; 3]> {
    let mut p = c.points.clone();
    if p.len() > 1 && p.first() == p.last() {
        p.pop();
    }
    p
}

fn segment_lengths(p: &[[f64; 3]]) -> Vec<f64> {
    p.windows(2).map(|w| length(sub(w[1], w[0]))).collect()
}

/// Point and unit tangent at arc length `s` along the polyline.
fn locate(p: &[[f64; 3]], s: f64) -> Result<([f64; 3], [f64; 3]), String> {
    if p.len() < 2 {
        return Err("曲線には 2 点以上が必要です。".into());
    }
    let lens = segment_lengths(p);
    let total: f64 = lens.iter().sum();
    if !total.is_finite() || total <= EPS {
        return Err("曲線の長さが 0 です。".into());
    }
    if !s.is_finite() || s < 0. || s > total * (1. + 1e-12) {
        return Err("長さが曲線の範囲外です。".into());
    }
    let mut walked = 0.;
    for (k, l) in lens.iter().enumerate() {
        if *l <= EPS {
            continue;
        }
        if s <= walked + l || k + 1 == lens.len() {
            let f = ((s - walked) / l).clamp(0., 1.);
            let d = sub(p[k + 1], p[k]);
            let at = add3(p[k], scale3(d, f));
            return Ok((at, unit(d)?));
        }
        walked += l;
    }
    Err("曲線上の位置を求められません。".into())
}

fn total_length(p: &[[f64; 3]]) -> f64 {
    segment_lengths(p).iter().sum()
}

fn tangent_at_length(
    c: &Curve,
    distance: f64,
    normalized: bool,
    stop: &dyn Fn() -> bool,
) -> Result<[f64; 3], String> {
    // Degree-one curves keep the existing incoming segment at corners.
    if let Some(geometry) = &c.geometry
        && geometry.as_nurbs().is_none_or(|nurbs| nurbs.degree() > 1)
    {
        let table = geometry.length_table(stop)?;
        let total = table.total();
        if !total.is_finite() || total <= EPS {
            return Err("曲線の長さが 0 です。".into());
        }
        let s = if normalized {
            distance * total
        } else {
            distance
        };
        if !s.is_finite() || s < 0. || s > total * (1. + 1e-12) {
            return Err("長さが曲線の範囲外です。".into());
        }
        return geometry.tangent(table.parameter(geometry, s.min(total), stop)?);
    }
    let points = path(c);
    let s = if normalized {
        distance * total_length(&points)
    } else {
        distance
    };
    Ok(locate(&points, s)?.1)
}

/// Closed polygon approximating a circle in the plane spanned by `u` and `v`.
fn circle_points(
    center: [f64; 3],
    u: [f64; 3],
    v: [f64; 3],
    r: f64,
    count: usize,
) -> Vec<[f64; 3]> {
    (0..count)
        .map(|k| {
            let t = TAU * k as f64 / count as f64;
            let (s, c) = t.sin_cos();
            add3(center, add3(scale3(u, r * c), scale3(v, r * s)))
        })
        .collect()
}

fn segments_count(a: &[&Value], index: usize) -> Result<usize, String> {
    let s = num(a, index)?;
    if !(8. ..=512.).contains(&s) {
        return Err("円周の分割数は 8〜512 にしてください。".into());
    }
    Ok(s as usize)
}

fn too_many(len: usize, max: usize) -> Result<(), String> {
    if len > max {
        Err(format!("面や要素の数が上限 {max} を超えています。"))
    } else {
        Ok(())
    }
}

/// The three corner positions of a face, rejecting indices outside the vertex list.
fn corners(mesh: &Mesh, t: [u32; 3]) -> Result<[[f64; 3]; 3], String> {
    let get = |k: u32| {
        mesh.vertices
            .get(k as usize)
            .copied()
            .ok_or_else(|| "メッシュの面が存在しない頂点を参照しています。".to_string())
    };
    Ok([get(t[0])?, get(t[1])?, get(t[2])?])
}

// -------------------------------------------------------------- item nodes

pub fn run_item(kind: K, a: &[&Value], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    match kind {
        K::PointBarycentric => barycentric(a),
        K::PointToPolar => {
            let p = pt(a, 0)?;
            let horizontal = p[0].hypot(p[1]);
            let radius = horizontal.hypot(p[2]);
            let azimuth = canonical_azimuth(p[0], p[1]);
            let elevation = if radius == 0. {
                0.
            } else {
                p[2].atan2(horizontal)
            };
            Ok([azimuth, elevation, radius].map(Value::Number).to_vec())
        }
        K::PointToCylindrical => {
            let p = pt(a, 0)?;
            let radius = p[0].hypot(p[1]);
            Ok([
                canonical_azimuth(p[0], p[1]),
                radius,
                p[2],
            ]
            .map(Value::Number)
            .to_vec())
        }
        K::BoxArray => box_array(a, stop),
        K::CameraObscura => camera_obscura(a, stop),
        K::CurveTangentAtLength => point(tangent_at_length(
            curve_arg(a, 0)?,
            num(a, 1)?,
            num(a, 2)? != 0.,
            stop,
        )?),
        K::CurveShortestSegment | K::CurveLongestSegment => {
            let lens = segment_lengths(&path(curve_arg(a, 0)?));
            let pick = if kind == K::CurveShortestSegment {
                lens.iter().copied().reduce(f64::min)
            } else {
                lens.iter().copied().reduce(f64::max)
            };
            number(pick.ok_or("曲線には 2 点以上が必要です。")?)
        }
        K::CurvePolygonCenterVertices => {
            let v = vertices(curve_arg(a, 0)?);
            if v.is_empty() {
                return Err("曲線に頂点がありません。".into());
            }
            let mut sum = [0.; 3];
            for p in &v {
                sum = add3(sum, scale3(*p, 1. / v.len() as f64));
            }
            point(sum)
        }
        K::CurvePolygonCenterEdges => {
            let p = path(curve_arg(a, 0)?);
            let lens = segment_lengths(&p);
            let total: f64 = lens.iter().sum();
            if !total.is_finite() || total <= EPS {
                return Err("曲線の長さが 0 です。".into());
            }
            let mut sum = [0.; 3];
            for (w, l) in p.windows(2).zip(&lens) {
                let mid = scale3(add3(w[0], w[1]), 0.5);
                sum = add3(sum, scale3(mid, l / total));
            }
            point(sum)
        }
        K::CurveRectangleThree => {
            let (p, q, r) = (pt(a, 0)?, pt(a, 1)?, pt(a, 2)?);
            let d = unit(sub(q, p))?;
            let v = sub(r, p);
            let across = sub(v, scale3(d, dot(v, d)));
            if length(across) <= EPS * length(v).max(1.) {
                return Err("点 C が線分 AB の延長上にあります。".into());
            }
            Ok(vec![plain_curve(
                vec![p, q, add3(q, across), add3(p, across)],
                true,
            )?])
        }
        K::CurveIncircle | K::CurveInEllipse => triangle_curve(kind, a),
        K::CurveLineFour => {
            let guide = path(curve_arg(a, 0)?);
            let (first, last) = (
                *guide.first().ok_or("ガイド線に点がありません。")?,
                *guide.last().ok_or("ガイド線に点がありません。")?,
            );
            let d = unit(sub(last, first))?;
            let project = |p: [f64; 3]| add3(first, scale3(d, dot(sub(p, first), d)));
            let (p, q) = (project(pt(a, 1)?), project(pt(a, 2)?));
            if length(sub(p, q)) <= EPS {
                return Err("2 点の投影位置が同じです。".into());
            }
            Ok(vec![plain_curve(vec![p, q], false)?])
        }
        K::CurveCircleCircleXy => circle_circle(a),
        K::CurveOrientationXy => {
            let c = curve_arg(a, 0)?;
            let v = vertices(c);
            if v.len() < 3 {
                return Err("閉じた曲線には 3 点以上が必要です。".into());
            }
            if !c.closed && c.points.first() != c.points.last() {
                return Err("閉じた曲線を接続してください。".into());
            }
            let mut twice_area = 0.;
            let mut scale: f64 = 0.;
            for (k, p) in v.iter().enumerate() {
                let q = v[(k + 1) % v.len()];
                twice_area += p[0] * q[1] - q[0] * p[1];
                scale = scale.max(p[0].abs()).max(p[1].abs());
            }
            let limit = 1e-12 * scale * scale;
            number(if twice_area > limit {
                1.
            } else if twice_area < -limit {
                -1.
            } else {
                0.
            })
        }
        K::CurvePlaneNormal => plane_normal(a),
        K::CurveHorizontalFrameX => {
            let p = path(curve_arg(a, 0)?);
            let t = num(a, 1)?;
            let (_, tangent) = locate(&p, t * total_length(&p))?;
            if tangent[0].hypot(tangent[1]) <= 1e-9 {
                return Err("接線が真上または真下を向いています。".into());
            }
            point(unit([tangent[0], tangent[1], 0.])?)
        }
        K::CurveFrameCircle => {
            let p = path(curve_arg(a, 0)?);
            let t = num(a, 1)?;
            let radius = num(a, 2)?;
            let count = segments_count(a, 3)?;
            let (at, tangent) = locate(&p, t * total_length(&p))?;
            let (u, v) = plane_axes(tangent)?;
            Ok(vec![plain_curve(
                circle_points(at, u, v, radius, count),
                true,
            )?])
        }
        K::MeshFaceAspectRatio => face_aspect_ratio(mesh_arg(a, 0)?, stop),
        K::MeshInteriorEdges => interior_edges(mesh_arg(a, 0)?, stop),
        K::MeshFaceCircles => face_circles(mesh_arg(a, 0)?, segments_count(a, 1)?, stop),
        K::MeshTriangle | K::MeshQuad => {
            let count = if kind == K::MeshTriangle { 3 } else { 4 };
            let vertices: Vec<[f64; 3]> = (0..count).map(|k| pt(a, k)).collect::<Result<_, _>>()?;
            let triangles = if count == 3 {
                vec![[0, 1, 2]]
            } else {
                vec![[0, 1, 2], [0, 2, 3]]
            };
            Ok(vec![Value::Mesh(Arc::new(Mesh {
                vertices,
                triangles,
            }))])
        }
        _ => Err("未対応のノードです。".into()),
    }
}

fn barycentric(a: &[&Value]) -> Result<Vec<Value>, String> {
    let points = [pt(a, 0)?, pt(a, 1)?, pt(a, 2)?];
    let mut weights = [num(a, 3)?, num(a, 4)?, num(a, 5)?];
    // Keep the products representable when every weight is tiny.
    let largest = weights.iter().map(|w| w.abs()).fold(0., f64::max);
    if largest > 0. && largest < f64::MIN_POSITIVE.sqrt() {
        weights = weights.map(|w| w / largest);
    }
    let total: f64 = weights.iter().sum();
    if total == 0. || !total.is_finite() {
        return Err("重みの和は 0 にできません。".into());
    }
    let mut out = [0.; 3];
    for (p, w) in points.iter().zip(weights) {
        out = add3(out, scale3(*p, w / total));
    }
    point(out)
}

/// Two unit vectors that span the plane perpendicular to `normal`.
fn plane_axes(normal: [f64; 3]) -> Result<([f64; 3], [f64; 3]), String> {
    let n = unit(normal)?;
    let helper = if n[2].abs() < 0.9 {
        [0., 0., 1.]
    } else {
        [1., 0., 0.]
    };
    let u = unit(cross(helper, n))?;
    let v = unit(cross(n, u))?;
    Ok((u, v))
}

fn triangle_curve(kind: K, a: &[&Value]) -> Result<Vec<Value>, String> {
    let (pa, pb, pc) = (pt(a, 0)?, pt(a, 1)?, pt(a, 2)?);
    let count = segments_count(a, 3)?;
    let normal = cross(sub(pb, pa), sub(pc, pa));
    let twice_area = length(normal);
    let (la, lb, lc) = (
        length(sub(pc, pb)),
        length(sub(pa, pc)),
        length(sub(pb, pa)),
    );
    let scale = la.max(lb).max(lc);
    if !twice_area.is_finite() || twice_area <= 1e-9 * scale * scale {
        return Err("3 点が一直線上にあります。".into());
    }
    if kind == K::CurveIncircle {
        let perimeter = la + lb + lc;
        let center = add3(
            add3(scale3(pa, la / perimeter), scale3(pb, lb / perimeter)),
            scale3(pc, lc / perimeter),
        );
        let radius = twice_area / perimeter;
        let u = unit(sub(pb, pa))?;
        let v = unit(cross(normal, u))?;
        Ok(vec![plain_curve(
            circle_points(center, u, v, radius, count),
            true,
        )?])
    } else {
        // Steiner inellipse: half of the circumscribed Steiner ellipse about the centroid.
        let g = scale3(add3(add3(pa, pb), pc), 1. / 3.);
        let (ga, gb, gc) = (sub(pa, g), sub(pb, g), sub(pc, g));
        let minor = scale3(sub(gb, gc), 1. / 3f64.sqrt());
        let points = (0..count)
            .map(|k| {
                let (s, c) = (TAU * k as f64 / count as f64).sin_cos();
                add3(g, scale3(add3(scale3(ga, c), scale3(minor, s)), 0.5))
            })
            .collect();
        Ok(vec![plain_curve(points, true)?])
    }
}

fn circle_circle(a: &[&Value]) -> Result<Vec<Value>, String> {
    let (pa, pb) = (pt(a, 0)?, pt(a, 2)?);
    let (ra, rb) = (num(a, 1)?, num(a, 3)?);
    if ra <= 0. || rb <= 0. {
        return Err("半径は 0 より大きくしてください。".into());
    }
    let (dx, dy) = (pb[0] - pa[0], pb[1] - pa[1]);
    let d = dx.hypot(dy);
    if d == 0. {
        return if ra == rb {
            Err("2 つの円が同じです。".into())
        } else {
            Ok(Vec::new())
        };
    }
    // Heron's formula with sorted sides keeps the small triangle gap
    // separate from the large squared radii. A negative gap means no hit.
    let mut sides = [d, ra, rb];
    sides.sort_by(|a, b| b.total_cmp(a));
    let [long, mid, short] = sides;
    let gap = short - (long - mid);
    if gap < 0. {
        return Ok(Vec::new());
    }
    // Both small factors are at most 2*d for an intersecting pair.
    // Dividing separately avoids underflow when equal circles are very close.
    let h = (long + (mid + short)).sqrt()
        * (long + (mid - short)).sqrt()
        * (gap / d).sqrt()
        * ((short + (long - mid)) / d).sqrt()
        * 0.5;
    let along = if d >= rb * 0.5 {
        ((d - rb) * (d + rb) + ra * ra) / (2. * d)
    } else {
        d * 0.5 + ((ra - rb) / d) * ((ra + rb) * 0.5)
    };
    let (ux, uy) = (dx / d, dy / d);
    let base = [pa[0] + ux * along, pa[1] + uy * along, pa[2]];
    let mut out = vec![Value::Point([base[0] - uy * h, base[1] + ux * h, base[2]])];
    if h > 0. {
        out.push(Value::Point([base[0] + uy * h, base[1] - ux * h, base[2]]));
    }
    if out
        .iter()
        .any(|v| matches!(v, Value::Point(p) if !finite_point(*p)))
    {
        return Err("計算結果が大きすぎます。".into());
    }
    Ok(out)
}

fn plane_normal(a: &[&Value]) -> Result<Vec<Value>, String> {
    let v = vertices(curve_arg(a, 0)?);
    let tolerance = num(a, 1)?;
    if v.len() < 3 {
        return Err("平面を決めるには 3 点以上が必要です。".into());
    }
    let centroid = v
        .iter()
        .fold([0.; 3], |s, p| add3(s, scale3(*p, 1. / v.len() as f64)));
    // Newell's method gives the normal of a possibly non-convex planar polygon.
    let mut normal = [0.; 3];
    for (k, p) in v.iter().enumerate() {
        let q = v[(k + 1) % v.len()];
        let (p, q) = (sub(*p, centroid), sub(q, centroid));
        normal = add3(
            normal,
            [
                (p[1] - q[1]) * (p[2] + q[2]),
                (p[2] - q[2]) * (p[0] + q[0]),
                (p[0] - q[0]) * (p[1] + q[1]),
            ],
        );
    }
    let size = v
        .iter()
        .map(|p| length(sub(*p, centroid)))
        .fold(0., f64::max);
    let normal_length = length(normal);
    if !normal_length.is_finite() || normal_length <= 1e-12 * size * size {
        return Err("曲線が一直線上にあるため平面法線を決められません。".into());
    }
    let normal = scale3(normal, 1. / normal_length);
    let off_plane = v
        .iter()
        .map(|p| dot(sub(*p, centroid), normal).abs())
        .fold(0., f64::max);
    if off_plane > tolerance * size.max(1e-12) {
        return Err("曲線が平面上にありません。".into());
    }
    point(normal)
}

fn box_array(a: &[&Value], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    let source = shape(a)?;
    let (nx, ny, nz) = (num(a, 1)?, num(a, 2)?, num(a, 3)?);
    if ![nx, ny, nz].iter().all(|c| (1. ..=64.).contains(c)) {
        return Err("個数は 1〜64 にしてください。".into());
    }
    let (nx, ny, nz) = (nx as usize, ny as usize, nz as usize);
    if nx * ny * nz > MAX_COPIES {
        return Err("複製の合計が 1024 個を超えています。".into());
    }
    let step = [num(a, 4)?, num(a, 5)?, num(a, 6)?];
    let mut out = Vec::with_capacity(nx * ny * nz);
    for iz in 0..nz {
        for iy in 0..ny {
            for ix in 0..nx {
                cancelled(stop)?;
                let shift = [
                    step[0] * ix as f64,
                    step[1] * iy as f64,
                    step[2] * iz as f64,
                ];
                out.push(map_affine_shape(source, move |p| add3(p, shift), stop)?);
            }
        }
    }
    Ok(out)
}

fn camera_obscura(a: &[&Value], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    let source = shape(a)?;
    let center = pt(a, 1)?;
    let factor = num(a, 2)?;
    if factor == 0. {
        return Err("倍率は 0 以外にしてください。".into());
    }
    let mut mapped = map_affine_shape(
        source,
        move |p| {
            let d = sub(p, center);
            sub(center, scale3(d, factor))
        },
        stop,
    )?;
    // A positive factor turns the shape inside out (negative determinant): keep faces facing out.
    if factor > 0.
        && let Value::Mesh(mesh) = &mut mapped
    {
        let flipped = Mesh {
            vertices: mesh.vertices.clone(),
            triangles: mesh.triangles.iter().map(|t| [t[0], t[2], t[1]]).collect(),
        };
        *mesh = Arc::new(flipped);
    }
    Ok(vec![mapped])
}

fn face_aspect_ratio(mesh: &Mesh, stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    too_many(mesh.triangles.len(), MAX_FACES)?;
    let mut out = Vec::with_capacity(mesh.triangles.len());
    for (index, t) in mesh.triangles.iter().enumerate() {
        if index % 1024 == 0 {
            cancelled(stop)?;
        }
        let [p, q, r] = corners(mesh, *t)?;
        let twice_area = length(cross(sub(q, p), sub(r, p)));
        let longest = length(sub(q, p))
            .max(length(sub(r, q)))
            .max(length(sub(p, r)));
        if twice_area <= 1e-12 * longest * longest || !twice_area.is_finite() {
            return Err("面積が 0 の面があります。".into());
        }
        // Shortest altitude = 2 * area / longest edge = twice_area / longest.
        let ratio = longest * longest / twice_area;
        if !ratio.is_finite() {
            return Err("計算結果が大きすぎます。".into());
        }
        out.push(Value::Number(ratio));
    }
    Ok(out)
}

fn interior_edges(mesh: &Mesh, stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    too_many(mesh.triangles.len(), MAX_FACES)?;
    let mut count: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    for (index, t) in mesh.triangles.iter().enumerate() {
        if index % 1024 == 0 {
            cancelled(stop)?;
        }
        corners(mesh, *t)?;
        for k in 0..3 {
            let (x, y) = (t[k], t[(k + 1) % 3]);
            *count.entry((x.min(y), x.max(y))).or_insert(0) += 1;
        }
    }
    let mut out = Vec::new();
    for ((x, y), shared) in count {
        if shared != 2 {
            continue;
        }
        let (Some(p), Some(q)) = (mesh.vertices.get(x as usize), mesh.vertices.get(y as usize))
        else {
            return Err("メッシュの面が存在しない頂点を参照しています。".into());
        };
        out.push(plain_curve(vec![*p, *q], false)?);
    }
    Ok(out)
}

fn face_circles(mesh: &Mesh, count: usize, stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    too_many(mesh.triangles.len(), MAX_CIRCLE_FACES)?;
    let mut out = Vec::with_capacity(mesh.triangles.len());
    for (index, t) in mesh.triangles.iter().enumerate() {
        if index % 256 == 0 {
            cancelled(stop)?;
        }
        let [p, q, r] = corners(mesh, *t)?;
        let (u, v) = (sub(q, p), sub(r, p));
        let normal = cross(u, v);
        let n2 = dot(normal, normal);
        let scale = dot(u, u).max(dot(v, v));
        if n2 <= 1e-18 * scale * scale || !n2.is_finite() {
            return Err("面積が 0 の面があります。".into());
        }
        let offset = scale3(
            add3(
                scale3(cross(v, normal), dot(u, u)),
                scale3(cross(normal, u), dot(v, v)),
            ),
            1. / (2. * n2),
        );
        let center = add3(p, offset);
        let radius = length(offset);
        let (x, y) = plane_axes(normal)?;
        out.push(plain_curve(
            circle_points(center, x, y, radius, count),
            true,
        )?);
    }
    Ok(out)
}

// -------------------------------------------------------------- list nodes

fn setting(lists: &[&[Value]], index: usize) -> Result<f64, String> {
    lists
        .get(index)
        .and_then(|l| l.first())
        .ok_or("設定の値がありません。")?
        .number()
}

fn coordinate_axes(mask: f64) -> Result<&'static [usize], String> {
    let axes: &[usize] = match mask as u16 {
        1 => &[0],
        2 => &[1],
        3 => &[2],
        12 => &[0, 1],
        13 => &[0, 2],
        21 => &[1, 0],
        23 => &[1, 2],
        31 => &[2, 0],
        32 => &[2, 1],
        123 => &[0, 1, 2],
        132 => &[0, 2, 1],
        213 => &[1, 0, 2],
        231 => &[1, 2, 0],
        312 => &[2, 0, 1],
        321 => &[2, 1, 0],
        _ => return Err("座標順序には 1 (X)、2 (Y)、3 (Z) を重複なしで指定してください。".into()),
    };
    Ok(axes)
}

/// Exact-equality key for numbers and points (the only values sets compare).
fn set_key(v: &Value) -> Result<[u64; 4], String> {
    let bits = |x: f64| if x == 0. { 0 } else { x.to_bits() };
    match v {
        Value::Number(x) if x.is_finite() => Ok([0, bits(*x), 0, 0]),
        Value::Point(p) if p.iter().all(|c| c.is_finite()) => {
            Ok([1, bits(p[0]), bits(p[1]), bits(p[2])])
        }
        _ => Err("集合の比較は数値と点のみ対応します。".into()),
    }
}

/// Mesh made of the faces flagged `true`, with unused vertices removed.
fn keep_faces(mesh: &Mesh, keep: &[bool], stop: &dyn Fn() -> bool) -> Result<Value, String> {
    let mut remap: Vec<Option<u32>> = vec![None; mesh.vertices.len()];
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    for (index, t) in mesh.triangles.iter().enumerate() {
        if index % 1024 == 0 {
            cancelled(stop)?;
        }
        if !keep.get(index).copied().unwrap_or(false) {
            continue;
        }
        let mut face = [0u32; 3];
        for (slot, k) in face.iter_mut().zip(t) {
            let entry = remap
                .get_mut(*k as usize)
                .ok_or("メッシュの面が存在しない頂点を参照しています。")?;
            *slot = match entry {
                Some(new) => *new,
                None => {
                    let new = u32::try_from(vertices.len()).map_err(|_| "頂点が多すぎます。")?;
                    vertices.push(mesh.vertices[*k as usize]);
                    *entry = Some(new);
                    new
                }
            };
        }
        triangles.push(face);
    }
    Ok(Value::Mesh(Arc::new(Mesh {
        vertices,
        triangles,
    })))
}

/// Indices from a number list; each must be an integer inside `0..limit`.
fn index_set(list: &[Value], limit: usize, what: &str) -> Result<Vec<bool>, String> {
    let mut flags = vec![false; limit];
    for value in list {
        let x = value.number()?;
        if x.fract() != 0. || x < 0. || x >= limit as f64 {
            return Err(format!(
                "{what}番号が範囲外です。0〜{} の整数にしてください。",
                limit.saturating_sub(1)
            ));
        }
        flags[x as usize] = true;
    }
    Ok(flags)
}

/// Cyclic 0/1 pattern spread over `count` entries; `true` marks the entries to remove.
fn pattern_flags(list: &[Value], count: usize) -> Result<Vec<bool>, String> {
    if list.is_empty() {
        return Err("パターンが空です。0 と 1 を指定してください。".into());
    }
    let mut pattern = Vec::with_capacity(list.len());
    for value in list {
        match value.number()? {
            0. => pattern.push(false),
            1. => pattern.push(true),
            _ => return Err("パターンには 0 か 1 だけを指定してください。".into()),
        }
    }
    Ok((0..count).map(|k| pattern[k % pattern.len()]).collect())
}

pub fn run_list(
    kind: K,
    lists: &[&[Value]],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    let list: &[Value] = lists.first().copied().unwrap_or(&[]);
    let other: &[Value] = lists.get(1).copied().unwrap_or(&[]);
    match kind {
        K::PointsToNumbers => {
            let axes = coordinate_axes(setting(lists, 1)?)?;
            too_many(list.len().saturating_mul(axes.len()), MAX_ITEMS)?;
            let mut out = Vec::with_capacity(list.len() * axes.len());
            for value in list {
                cancelled(stop)?;
                let Value::Point(p) = value else {
                    return Err("点のリストを接続してください。".into());
                };
                out.extend(axes.iter().map(|&axis| Value::Number(p[axis])));
            }
            Ok(out)
        }
        K::NumbersToPoints => {
            let axes = coordinate_axes(setting(lists, 1)?)?;
            let chunks = list.chunks_exact(axes.len());
            if !chunks.remainder().is_empty() {
                return Err("数値の数を座標順序の軸の数の倍数にしてください。".into());
            }
            let mut out = Vec::with_capacity(chunks.len());
            for chunk in chunks {
                cancelled(stop)?;
                let mut p = [0.; 3];
                for (&axis, value) in axes.iter().zip(chunk) {
                    p[axis] = value.number()?;
                }
                if !finite_point(p) {
                    return Err("座標が許容範囲を超えています。".into());
                }
                out.push(Value::Point(p));
            }
            Ok(out)
        }
        K::SetDisjoint => {
            let keys: std::collections::BTreeSet<[u64; 4]> =
                list.iter().map(set_key).collect::<Result<_, _>>()?;
            for value in other {
                if keys.contains(&set_key(value)?) {
                    return Ok(vec![Value::Number(0.)]);
                }
            }
            Ok(vec![Value::Number(1.)])
        }
        K::MeshDeleteFaces | K::MeshCullFaces | K::MeshDeleteVertices | K::MeshCullVertices => {
            edit_mesh_branch(kind, list, other, stop)
        }
        _ => Err("未対応のノードです。".into()),
    }
}

fn edit_mesh_branch(
    kind: K,
    meshes: &[Value],
    selection: &[Value],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    too_many(meshes.len(), MAX_ITEMS)?;
    too_many(selection.len(), MAX_ITEMS)?;
    if meshes.len().saturating_mul(selection.len()) > MAX_TOTAL_WEIGHT {
        return Err("メッシュと選択項目の組み合わせが多すぎます。枝に分けてください。".into());
    }
    let mut weight = 0_usize;
    for item in meshes {
        cancelled(stop)?;
        let Value::Mesh(mesh) = item else {
            return Err("メッシュを接続してください。".into());
        };
        too_many(mesh.triangles.len(), MAX_FACES)?;
        weight = weight.saturating_add(item.weight());
        if weight > MAX_TOTAL_WEIGHT / 2 {
            return Err("メッシュのリストが容量の上限を超えました。".into());
        }
    }
    let edit_vertices = matches!(kind, K::MeshDeleteVertices | K::MeshCullVertices);
    let use_pattern = matches!(kind, K::MeshCullFaces | K::MeshCullVertices);
    let mut out = Vec::with_capacity(meshes.len());
    for item in meshes {
        cancelled(stop)?;
        let Value::Mesh(mesh) = item else {
            return Err("メッシュを接続してください。".into());
        };
        let (count, name) = if edit_vertices {
            (mesh.vertices.len(), "頂点")
        } else {
            (mesh.triangles.len(), "面")
        };
        let remove = if use_pattern {
            pattern_flags(selection, count)?
        } else {
            index_set(selection, count, name)?
        };
        let keep: Vec<bool> = if edit_vertices {
            let mut keep = Vec::with_capacity(mesh.triangles.len());
            for triangle in &mesh.triangles {
                let mut ok = true;
                for &index in triangle {
                    ok &= !*remove
                        .get(index as usize)
                        .ok_or("メッシュの面が存在しない頂点を参照しています。")?;
                }
                keep.push(ok);
            }
            keep
        } else {
            remove.iter().map(|r| !r).collect()
        };
        out.push(keep_faces(mesh, &keep, stop)?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: K, args: &[Value]) -> Result<Vec<Value>, String> {
        let refs: Vec<&Value> = args.iter().collect();
        run_item(kind, &refs, &|| false)
    }

    fn list(kind: K, lists: &[Vec<Value>]) -> Result<Vec<Value>, String> {
        let refs: Vec<&[Value]> = lists.iter().map(Vec::as_slice).collect();
        run_list(kind, &refs, &|| false)
    }

    fn nums(values: &[Value]) -> Vec<f64> {
        values.iter().map(|v| v.number().unwrap()).collect()
    }

    fn gaps_item(kind: K, args: &[Value]) -> Result<Vec<Value>, String> {
        let refs: Vec<&Value> = args.iter().collect();
        crate::gh_gaps::run_item(kind, &refs, &|| false)
    }

    fn point_from(values: &[Value]) -> [f64; 3] {
        match values {
            [Value::Point(point)] => *point,
            other => panic!("expected one point, got {other:?}"),
        }
    }

    fn assert_point_close(values: &[Value], expected: [f64; 3], tolerance: f64) {
        let actual = point_from(values);
        for (got, want) in actual.into_iter().zip(expected) {
            let allowed = tolerance * want.abs().max(1.);
            assert!((got - want).abs() <= allowed, "{got} != {want} (tol {allowed})");
        }
    }

    fn poly(points: &[[f64; 3]], closed: bool) -> Value {
        Value::Curve(Arc::new(Curve {
            points: points.to_vec(),
            closed,
            geometry: None,
        }))
    }

    #[test]
    fn every_kind_has_a_spec_and_one_runner() {
        for kind in ITEM_KINDS.iter().chain(LIST_KINDS) {
            assert!(spec(*kind).is_some(), "{kind:?}");
            assert!(is_item_kind(*kind) != is_list_kind(*kind), "{kind:?}");
        }
    }

    #[test]
    fn coordinates_round_trip() {
        let polar = nums(&item(K::PointToPolar, &[Value::Point([0., 2., 0.])]).unwrap());
        assert!((polar[0] - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        assert!(polar[1].abs() < 1e-12 && (polar[2] - 2.).abs() < 1e-12);
        let mid = item(
            K::PointBarycentric,
            &[
                Value::Point([0., 0., 0.]),
                Value::Point([3., 0., 0.]),
                Value::Point([0., 3., 0.]),
                Value::Number(1.),
                Value::Number(1.),
                Value::Number(1.),
            ],
        )
        .unwrap();
        assert_eq!(mid, vec![Value::Point([1., 1., 0.])]);
        let points = list(
            K::NumbersToPoints,
            &[
                vec![Value::Number(1.), Value::Number(2.)],
                vec![Value::Number(31.)],
            ],
        )
        .unwrap();
        assert_eq!(points, vec![Value::Point([2., 0., 1.])]);
        let back = list(K::PointsToNumbers, &[points, vec![Value::Number(321.)]]).unwrap();
        assert_eq!(nums(&back), vec![1., 0., 2.]);
        assert!(list(K::PointsToNumbers, &[vec![], vec![Value::Number(112.)]]).is_err());
    }

    #[test]
    fn point_xyz_and_legacy_deconstruct_axis_match_cartesian_contract() {
        use crate::engine::Evaluator;
        use crate::model::Graph;

        let mut graph = Graph::default();
        let point = graph.add(K::Point, [0., 0.]).unwrap();
        {
            let params = &mut graph.node_mut(point).unwrap().params;
            params.insert("x".into(), 12.5);
            params.insert("y".into(), -2.25);
            params.insert("z".into(), 3.75);
        }

        let mut components = Vec::new();
        for axis in 0..3 {
            let component = graph.add(K::PointComponent, [200. * (axis as f64 + 1.), 0.]).unwrap();
            graph
                .node_mut(component)
                .unwrap()
                .params
                .insert("axis".into(), axis as f64);
            graph.connect(point, component, "point").unwrap();
            components.push(component);
        }

        graph.validate().unwrap();
        let evaluation = Evaluator::default().evaluate(&graph, &|| false);
        assert_eq!(
            evaluation.outputs[&point].as_ref().unwrap().branches[&vec![0]],
            vec![Value::Point([12.5, -2.25, 3.75])]
        );
        for (component, expected) in components.into_iter().zip([12.5, -2.25, 3.75]) {
            assert_eq!(
                evaluation.outputs[&component].as_ref().unwrap().branches[&vec![0]],
                vec![Value::Number(expected)]
            );
        }
    }

    #[test]
    fn point_coordinate_conversions_cover_singularities_and_round_trip() {
        use std::f64::consts::{FRAC_PI_2, PI, TAU};

        let quadrant = (4.0_f64 / 3.0).atan();
        let root_50 = 50.0_f64.sqrt();
        let cases = [
            ([0., 0., 0.], [0., 0., 0.], [0., 0., 0.]),
            ([2., 0., 0.], [0., 0., 2.], [0., 2., 0.]),
            ([0., 2., 0.], [FRAC_PI_2, 0., 2.], [FRAC_PI_2, 2., 0.]),
            ([-2., 0., 0.], [PI, 0., 2.], [PI, 2., 0.]),
            ([0., -2., 0.], [3. * FRAC_PI_2, 0., 2.], [3. * FRAC_PI_2, 2., 0.]),
            ([0., 0., 2.], [0., FRAC_PI_2, 2.], [0., 0., 2.]),
            ([0., 0., -2.], [0., -FRAC_PI_2, 2.], [0., 0., -2.]),
            ([3., 4., 5.], [quadrant, FRAC_PI_2 / 2., root_50], [quadrant, 5., 5.]),
            ([-3., -4., 5.], [TAU - quadrant, FRAC_PI_2 / 2., root_50], [TAU - quadrant, 5., 5.]),
        ];

        assert_eq!(
            serde_json::to_string(&K::PointToCylindrical).unwrap(),
            "\"point_to_cylindrical\""
        );

        for (point, expected_spherical, expected_cylindrical) in cases {
            let spherical = nums(&item(K::PointToPolar, &[Value::Point(point)]).unwrap());
            let cylindrical = nums(&item(K::PointToCylindrical, &[Value::Point(point)]).unwrap());

            for (got, want) in spherical.into_iter().zip(expected_spherical) {
                assert!((got - want).abs() <= 1e-12 * want.abs().max(1.), "{got} != {want}");
            }
            for (got, want) in cylindrical.iter().copied().zip(expected_cylindrical) {
                assert!((got - want).abs() <= 1e-12 * want.abs().max(1.), "{got} != {want}");
            }
            assert!((0. ..TAU).contains(&cylindrical[0]));

            // Existing constructors default to degrees on the audited main SHA.
            // Convert the radian decomposition explicitly rather than changing saved inputs.
            let spherical_back = gaps_item(
                K::PointPolar,
                &[
                    Value::Number(spherical[0].to_degrees()),
                    Value::Number(spherical[1].to_degrees()),
                    Value::Number(spherical[2]),
                ],
            )
            .unwrap();
            assert_point_close(&spherical_back, point, 1e-10);

            let cylindrical_back = gaps_item(
                K::PointCylindrical,
                &[
                    Value::Number(cylindrical[0].to_degrees()),
                    Value::Number(cylindrical[1]),
                    Value::Number(cylindrical[2]),
                ],
            )
            .unwrap();
            assert_point_close(&cylindrical_back, point, 1e-10);
        }

        let near_wrap = nums(
            &item(K::PointToCylindrical, &[Value::Point([1., -1e-12, 0.])]).unwrap(),
        );
        assert!(near_wrap[0] < TAU && near_wrap[0] > TAU - 1e-10);

        let constructed_spherical = gaps_item(
            K::PointPolar,
            &[Value::Number(45.), Value::Number(30.), Value::Number(10.)],
        )
        .unwrap();
        let expected_xy = 5. * 1.5_f64.sqrt();
        assert_point_close(&constructed_spherical, [expected_xy, expected_xy, 5.], 1e-12);

        let constructed_cylindrical = gaps_item(
            K::PointCylindrical,
            &[Value::Number(90.), Value::Number(3.), Value::Number(-5.)],
        )
        .unwrap();
        assert_point_close(&constructed_cylindrical, [0., 3., -5.], 1e-12);

        assert!(item(K::PointToPolar, &[Value::Point([f64::NAN, 0., 0.])]).is_err());
        assert!(item(K::PointToCylindrical, &[Value::Point([1e10, 0., 0.])]).is_err());
    }

    #[test]
    fn sets_and_weave() {
        let one = |x: f64| Value::Number(x);
        let apart = list(K::SetDisjoint, &[vec![one(1.), one(2.)], vec![one(3.)]]).unwrap();
        assert_eq!(nums(&apart), vec![1.]);
        let shared = list(K::SetDisjoint, &[vec![one(1.), one(2.)], vec![one(2.)]]).unwrap();
        assert_eq!(nums(&shared), vec![0.]);
    }

    #[test]
    fn curve_helpers() {
        let square = poly(
            &[[0., 0., 0.], [4., 0., 0.], [4., 4., 0.], [0., 4., 0.]],
            true,
        );
        assert_eq!(
            nums(&item(K::CurveShortestSegment, std::slice::from_ref(&square)).unwrap()),
            vec![4.]
        );
        assert_eq!(
            nums(&item(K::CurveLongestSegment, std::slice::from_ref(&square)).unwrap()),
            vec![4.]
        );
        assert_eq!(
            nums(&item(K::CurveOrientationXy, std::slice::from_ref(&square)).unwrap()),
            vec![1.]
        );
        let reversed = poly(
            &[[0., 0., 0.], [0., 4., 0.], [4., 4., 0.], [4., 0., 0.]],
            true,
        );
        assert_eq!(
            nums(&item(K::CurveOrientationXy, &[reversed]).unwrap()),
            vec![-1.]
        );
        assert_eq!(
            item(K::CurvePolygonCenterVertices, std::slice::from_ref(&square)).unwrap(),
            vec![Value::Point([2., 2., 0.])]
        );
        assert_eq!(
            item(K::CurvePolygonCenterEdges, std::slice::from_ref(&square)).unwrap(),
            vec![Value::Point([2., 2., 0.])]
        );
        let normal = item(K::CurvePlaneNormal, &[square.clone(), Value::Number(1e-6)]).unwrap();
        assert_eq!(normal, vec![Value::Point([0., 0., 1.])]);
        let tangent = item(
            K::CurveTangentAtLength,
            &[square, Value::Number(5.), Value::Number(0.)],
        )
        .unwrap();
        assert_eq!(tangent, vec![Value::Point([0., 1., 0.])]);
    }

    #[test]
    fn constructions() {
        let rect = item(
            K::CurveRectangleThree,
            &[
                Value::Point([0., 0., 0.]),
                Value::Point([4., 0., 0.]),
                Value::Point([1., 3., 0.]),
            ],
        )
        .unwrap();
        let Value::Curve(c) = &rect[0] else { panic!() };
        assert_eq!(c.points[3], [0., 3., 0.]);
        assert!(
            item(
                K::CurveRectangleThree,
                &[
                    Value::Point([0., 0., 0.]),
                    Value::Point([4., 0., 0.]),
                    Value::Point([9., 0., 0.]),
                ]
            )
            .is_err()
        );
        // Right triangle with legs 3 and 4: inradius = (3 + 4 - 5) / 2 = 1.
        let circle = item(
            K::CurveIncircle,
            &[
                Value::Point([0., 0., 0.]),
                Value::Point([4., 0., 0.]),
                Value::Point([0., 3., 0.]),
                Value::Number(32.),
            ],
        )
        .unwrap();
        let Value::Curve(c) = &circle[0] else {
            panic!()
        };
        for p in &c.points {
            let d = ((p[0] - 1.).powi(2) + (p[1] - 1.).powi(2)).sqrt();
            assert!((d - 1.).abs() < 1e-9);
        }
        let hits = item(
            K::CurveCircleCircleXy,
            &[
                Value::Point([0., 0., 0.]),
                Value::Number(5.),
                Value::Point([6., 0., 0.]),
                Value::Number(5.),
            ],
        )
        .unwrap();
        assert_eq!(hits.len(), 2);
        let Value::Point(p) = hits[0] else { panic!() };
        assert!((p[0] - 3.).abs() < 1e-12 && (p[1].abs() - 4.).abs() < 1e-12);
        let apart = item(
            K::CurveCircleCircleXy,
            &[
                Value::Point([0., 0., 0.]),
                Value::Number(1.),
                Value::Point([9., 0., 0.]),
                Value::Number(1.),
            ],
        )
        .unwrap();
        assert!(apart.is_empty());
    }

    #[test]
    fn circle_circle_keeps_small_gaps_and_nearly_coincident_centers() {
        let hits = |d, ra, rb| {
            item(
                K::CurveCircleCircleXy,
                &[
                    Value::Point([0., 0., 7.]),
                    Value::Number(ra),
                    Value::Point([d, 0., -3.]),
                    Value::Number(rb),
                ],
            )
        };
        assert!(hits(50_000.021, 0.001, 50_000.).unwrap().is_empty());
        assert!(hits(49_999.979, 0.001, 50_000.).unwrap().is_empty());
        assert!(hits(0., 50_000., 50_000.).is_err());
        assert_eq!(hits(10., 5., 5.).unwrap(), vec![Value::Point([5., 0., 7.])]);
        for (d, ra, rb) in [(1e-8, 50_000., 50_000.), (50_000., 0.001, 50_000.)] {
            let points = hits(d, ra, rb).unwrap();
            assert_eq!(points.len(), 2);
            for hit in points {
                let Value::Point([x, y, z]) = hit else {
                    panic!("expected an intersection point")
                };
                assert_eq!(z, 7.);
                assert!((x.hypot(y) - ra).abs() < 1e-9);
                assert!(((x - d).hypot(y) - rb).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn tangent_uses_exact_arc_length_instead_of_preview_chords() {
        let g = crate::curve_geometry::CurveGeometry::arc(
            [0.; 3],
            [100., 0., 0.],
            [0., 100., 0.],
            0.,
            std::f64::consts::FRAC_PI_2,
        )
        .unwrap();
        let curve = Curve {
            points: (0..=8)
                .map(|i| g.point(f64::from(i) / 8.).unwrap())
                .collect(),
            closed: false,
            geometry: Some(g.clone()),
        };
        let check = |curve: &Curve, distance, normalized, expected: [f64; 3]| {
            let tangent = tangent_at_length(curve, distance, normalized, &|| false).unwrap();
            for k in 0..3 {
                assert!(
                    (tangent[k] - expected[k]).abs() < 1e-9,
                    "{tangent:?} != {expected:?}"
                );
            }
        };
        let total = 50. * std::f64::consts::PI;
        let (sin, cos) = (0.375 * std::f64::consts::FRAC_PI_2).sin_cos();
        check(&curve, 0., false, [0., 1., 0.]);
        check(&curve, 0.375, true, [-sin, cos, 0.]);
        check(&curve, 0.375 * total, false, [-sin, cos, 0.]);
        check(&curve, total, false, [-1., 0., 0.]);
        check(&curve, 1. + 5e-13, true, [-1., 0., 0.]);
        assert!(tangent_at_length(&curve, 1.001, true, &|| false).is_err());
        assert!(tangent_at_length(&curve, -0.1, false, &|| false).is_err());
        assert!(tangent_at_length(&curve, 0.5, true, &|| true).is_err());

        let reversed = Curve {
            points: curve.points.iter().rev().copied().collect(),
            closed: false,
            geometry: Some(g.reversed()),
        };
        check(&reversed, 0., true, [1., 0., 0.]);
        check(&reversed, 1., true, [0., -1., 0.]);
    }

    #[test]
    fn tangent_at_polyline_corner_keeps_incoming_segment() {
        let points = vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 0.]];
        let nurbs = crate::curve_geometry::NurbsCurve::polyline(points.clone(), false).unwrap();
        for geometry in [
            None,
            Some(crate::curve_geometry::CurveGeometry::nurbs(nurbs)),
        ] {
            let curve = Curve {
                points: points.clone(),
                closed: false,
                geometry,
            };
            assert_eq!(
                tangent_at_length(&curve, 1., false, &|| false).unwrap(),
                [1., 0., 0.]
            );
            assert_eq!(
                tangent_at_length(&curve, 0.75, true, &|| false).unwrap(),
                [0., 1., 0.]
            );
        }
    }

    fn two_quads() -> Value {
        Value::Mesh(Arc::new(Mesh {
            vertices: vec![
                [0., 0., 0.],
                [1., 0., 0.],
                [2., 0., 0.],
                [0., 1., 0.],
                [1., 1., 0.],
                [2., 1., 0.],
            ],
            triangles: vec![[0, 1, 4], [0, 4, 3], [1, 2, 5], [1, 5, 4]],
        }))
    }

    #[test]
    fn mesh_queries_and_edits() {
        let mesh = two_quads();
        let ratios = nums(&item(K::MeshFaceAspectRatio, std::slice::from_ref(&mesh)).unwrap());
        assert!(ratios.iter().all(|r| (r - 2.).abs() < 1e-9));
        // Edges 1-4 (shared by faces 0 and 3) and 0-4 (faces 0 and 1) and 1-4 ... count interior ones.
        let interior = item(K::MeshInteriorEdges, std::slice::from_ref(&mesh)).unwrap();
        assert_eq!(interior.len(), 3);
        let deleted = list(
            K::MeshDeleteFaces,
            &[
                vec![mesh.clone()],
                vec![Value::Number(0.), Value::Number(1.)],
            ],
        )
        .unwrap();
        let Value::Mesh(m) = &deleted[0] else {
            panic!()
        };
        assert_eq!(m.triangles.len(), 2);
        assert_eq!(m.vertices.len(), 4);
        assert!(
            list(
                K::MeshDeleteFaces,
                &[vec![mesh.clone()], vec![Value::Number(9.)]]
            )
            .is_err()
        );
        let culled = list(
            K::MeshCullFaces,
            &[
                vec![mesh.clone()],
                vec![Value::Number(0.), Value::Number(1.)],
            ],
        )
        .unwrap();
        let Value::Mesh(m) = &culled[0] else { panic!() };
        assert_eq!(m.triangles.len(), 2);
        let no_vertex = list(
            K::MeshDeleteVertices,
            &[vec![mesh.clone()], vec![Value::Number(0.)]],
        )
        .unwrap();
        let Value::Mesh(m) = &no_vertex[0] else {
            panic!()
        };
        assert_eq!(m.triangles.len(), 2);
        let circles = item(K::MeshFaceCircles, &[mesh, Value::Number(16.)]).unwrap();
        assert_eq!(circles.len(), 4);
    }

    #[test]
    fn arrays_and_inversion_stay_bounded() {
        let seed = Value::Point([1., 0., 0.]);
        let copies = item(
            K::BoxArray,
            &[
                seed.clone(),
                Value::Number(2.),
                Value::Number(2.),
                Value::Number(2.),
                Value::Number(10.),
                Value::Number(10.),
                Value::Number(10.),
            ],
        )
        .unwrap();
        assert_eq!(copies.len(), 8);
        assert!(
            item(
                K::BoxArray,
                &[
                    seed.clone(),
                    Value::Number(64.),
                    Value::Number(64.),
                    Value::Number(64.),
                    Value::Number(1.),
                    Value::Number(1.),
                    Value::Number(1.),
                ],
            )
            .is_err()
        );
        let flipped = item(
            K::CameraObscura,
            &[seed, Value::Point([0., 0., 0.]), Value::Number(2.)],
        )
        .unwrap();
        assert_eq!(flipped, vec![Value::Point([-2., 0., 0.])]);
    }
}
