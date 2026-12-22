//! Curve and surface components that were still missing: analysis (planarity, kinks,
//! point containment, proximity, self intersection, fitting), division (by chord
//! distance, dashes, contours), utilities (extend, trim, fillet, chamfer, seam, smooth,
//! tween, catenary, simple primitives) and a few freeform surface builders.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//!
//! Everything here is an independent implementation written from the public behaviour
//! of the corresponding Grasshopper components. Curves are read as the sampled polyline
//! (`Curve::points`, or a bounded dense sampling of the exact geometry). Results that
//! come from sampling are plain polylines and are documented as approximate.
#![allow(clippy::needless_range_loop)]
use crate::curve_geometry::{CurveGeometry, NurbsCurve};
use crate::engine::{as_mesh, cancelled, cross, dot, finite_point, length, num, sub};
use crate::model::{Curve, DataType, InputSpec, Mesh, NodeKind as K, NodeSpec, Value, g, i, n};
use crate::surface_kernel::{ExactSurface, NurbsSurface, Surface, SurfaceValue};
use std::f64::consts::{PI, TAU};
use std::sync::Arc;

mod closed_split;
mod compat;
pub mod pcx_output;
mod planar_containment;

type P = [f64; 3];
type R<T> = Result<T, String>;

const BIG: f64 = 1e6;
const EPS: f64 = 1e-12;
/// Most points one output curve or one input path may hold.
const MAX_POINTS: usize = 4096;
/// Sampling of exact, non-polyline curves.
const DENSE: usize = 512;
/// Surface grids stay below the kernel's control-point limit (32 per direction).
const MAX_GRID: usize = 32;
const MAX_PIECES: usize = 2048;

const ITEM_KINDS: &[K] = &[
    K::CurveSegmentLengths,
    K::CurvePlanarCheck,
    K::CurveKinks,
    K::PointInCurve,
    K::CurveDistance,
    K::CurveNearestPoints,
    K::CurveSelfIntersection,
    K::CurveCircleCenter,
    K::CurveCircleRadius,
    K::CurveDivideDistance,
    K::CurveDashPattern,
    K::CurveContour,
    K::CurvePlaneIntersect,
    K::CurvePlaneFramePoints,
    K::CurvePlaneFrameParams,
    K::CurvePlaneFrameUv,
    K::CurveSplitByPlane,
    K::CurveSplitByCurve,
    K::CurveTrimEnds,
    K::CurveExtend,
    K::PolylineFillet,
    K::PolylineChamfer,
    K::CurveSeam,
    K::CurveToPolyline,
    K::PolylineCollapse,
    K::PolylineSmooth,
    K::CurveTween,
    K::CurveProjectToPlane,
    K::CurveSplitAtCurve,
    K::CurveExtremeInDirection,
    K::CurveSideInPlane,
    K::CurveFilletAtParameter,
    K::CurveCatenary,
    K::RectangleTwoPoint,
    K::PolygonByEdge,
    K::ArcStartEndTangent,
    K::SurfaceSum,
    K::SurfaceEdge,
    K::SurfaceIsotrim,
    K::SurfaceTiles,
    K::SurfaceClosestUv,
    K::SurfacePlanarCheck,
    K::ExtrudeToPoint,
];

const LIST_KINDS: &[K] = &[
    K::CurveFitLine,
    K::CurveFitCircle,
    K::SurfaceFromGrid,
    K::CurveTweenThrough,
    K::BoundarySurfaces,
];

/// Nodes evaluated one matched item at a time.
pub fn is_item_kind(kind: K) -> bool {
    ITEM_KINDS.contains(&kind)
}

/// Nodes that read a whole list per branch (their first input).
pub fn is_list_kind(kind: K) -> bool {
    LIST_KINDS.contains(&kind)
}

pub fn is_kind(kind: K) -> bool {
    is_item_kind(kind) || is_list_kind(kind)
}

macro_rules! node_spec {
    ($label:literal, $category:literal, $description:literal, $keywords:literal, $out:ident, [$($input:expr),* $(,)?]) => {{
        static SPEC: NodeSpec = NodeSpec {
            label: $label,
            category: $category,
            description: $description,
            keywords: $keywords,
            inputs: &[$($input),*],
            output: DataType::$out,
        };
        Some(&SPEC)
    }};
}

const CURVE: InputSpec = g("curve", "曲線", DataType::Curve);
const SURFACE: InputSpec = g("surface", "曲面", DataType::Surface);
const AXIS: InputSpec = i("axis", "平面の向き (0:X 1:Y 2:Z)", 2., 0., 2.);

pub fn spec(kind: K) -> Option<&'static NodeSpec> {
    match kind {
        K::CurveSegmentLengths => node_spec!(
            "区間ごとの長さ",
            "曲線",
            "折れ線の頂点と頂点の間の長さを、始点から順にリストで返します。閉じた曲線は最後の戻り区間も含みます。",
            "segment lengths polyline edges 区間 辺 長さ",
            Number,
            [CURVE]
        ),
        K::CurvePlanarCheck => node_spec!(
            "平面上の曲線か",
            "曲線",
            "曲線の点が 1 つの平面にほぼ乗っていれば 1、そうでなければ 0。最も合う平面からのずれが許容差以内かで判定します。",
            "planar curve flat test 平面 平坦 判定",
            Number,
            [CURVE, n("tolerance", "許容差", 0.01, 0., BIG, 0.01)]
        ),
        K::CurveKinks => node_spec!(
            "曲線の角（折れ点）",
            "曲線",
            "進む向きが指定した角度より大きく変わる頂点を点で返します。なめらかな曲線では、表示用の点列の折れを拾うことがあるので角度を大きめにします。",
            "discontinuity kink corner angle 角 折れ 不連続",
            Point,
            [CURVE, n("angle", "しきい値の角度 (度)", 10., 0.1, 179., 1.)]
        ),
        K::PointInCurve => node_spec!(
            "点が曲線の内側か",
            "曲線",
            "0 = 外側、1 = 輪郭線上、2 = 内側。モード 0 は従来の XY 投影（Z を無視）。1 は任意平面の偶奇規則、2 は非ゼロ巻き数。1/2 は折れ線・連続な次数 1 の NURBS のみ。許容差は平面距離と投影境界距離に使用し、平面外の点は外側。",
            "point in curve inside containment winding 内外判定 内側 包含 任意平面",
            Number,
            [
                CURVE,
                g("point", "点", DataType::Point),
                i("plane_mode", "判定 (0:XY 1:偶奇 2:非ゼロ)", 0., 0., 2.),
                n("tolerance", "平面・境界許容差", 0.001, 0., BIG, 0.001)
            ]
        ),
        K::CurveDistance => node_spec!(
            "曲線どうしの最短距離",
            "曲線",
            "2 本の曲線の間の最短距離。曲線を点列にして調べるので、細かい点列ほど正確です。交わっていれば 0 に近い値になります。",
            "curve proximity distance closest 最短距離 近接",
            Number,
            [
                g("a", "曲線 A", DataType::Curve),
                g("b", "曲線 B", DataType::Curve)
            ]
        ),
        K::CurveNearestPoints => node_spec!(
            "曲線どうしの最近点",
            "曲線",
            "2 本の曲線が最も近づく場所の点を 2 つ返します（1 つ目が A 上、2 つ目が B 上）。",
            "curve proximity nearest points closest 最近点 近接",
            Point,
            [
                g("a", "曲線 A", DataType::Curve),
                g("b", "曲線 B", DataType::Curve)
            ]
        ),
        K::CurveSelfIntersection => node_spec!(
            "曲線の自己交差",
            "曲線",
            "1 本の曲線が自分自身と交わる（許容差以内に近づく）場所の点を返します。隣り合う区間は無視します。",
            "self intersection crossing loop 自己交差 交点",
            Point,
            [CURVE, n("tolerance", "許容差", 0.01, 0., BIG, 0.01)]
        ),
        K::CurveFitLine => node_spec!(
            "点群から直線",
            "曲線",
            "点の集まりに最も合う直線（最小二乗）を、点の広がりに合わせた長さの線分として返します。",
            "fit line least squares regression 直線 近似 あてはめ",
            Curve,
            [g("points", "点のリスト", DataType::Point)]
        ),
        K::CurveFitCircle => node_spec!(
            "点群から円",
            "曲線",
            "点の集まりに最も合う円（最小二乗）を返します。点が作る平面上の円になります。3 点以上で、一直線上の点は使えません。",
            "fit circle least squares 円 近似 あてはめ",
            Curve,
            [g("points", "点のリスト", DataType::Point)]
        ),
        K::CurveCircleCenter => node_spec!(
            "円・円弧の中心",
            "曲線",
            "円や円弧に近い曲線の中心点。曲線の点列に円をあてはめて求めます。円弧でない曲線では意味のない値になります。",
            "arc circle center deconstruct 中心 円弧",
            Point,
            [CURVE]
        ),
        K::CurveCircleRadius => node_spec!(
            "円・円弧の半径",
            "曲線",
            "円や円弧に近い曲線の半径。曲線の点列に円をあてはめて求めます。",
            "arc circle radius deconstruct 半径 円弧",
            Number,
            [CURVE]
        ),
        K::CurveDivideDistance => node_spec!(
            "弦の長さで分割",
            "曲線",
            "始点から、直前の点との直線距離がちょうど指定の長さになる点を順に打ちます（弧長ではなく弦の長さ）。始点も含みます。",
            "divide distance chord equal spacing 分割 弦 距離",
            Point,
            [CURVE, n("distance", "距離", 10., 0.001, BIG, 0.5)]
        ),
        K::CurveDashPattern => node_spec!(
            "破線に分割",
            "曲線",
            "指定の線長とすき間を繰り返し、線の部分を順に返します。精密曲線は弧長から元の曲線を切り出し、折れ線化しません。すき間の別出力は未対応。",
            "dash pattern dashed split 破線 点線 分割",
            Curve,
            [
                CURVE,
                n("dash", "線の長さ", 10., 0.001, BIG, 0.5),
                n("gap", "すき間の長さ", 5., 0., BIG, 0.5),
                n("offset", "開始位置のずらし", 0., 0., BIG, 0.5)
            ]
        ),
        K::CurveContour => node_spec!(
            "曲線の等間隔断面",
            "曲線",
            "軸に垂直な平面を一定の間隔で並べ、曲線と交わる点を返します。平面の数は曲線が届く範囲で決まります。",
            "curve contour slice levels 等高線 断面 交点",
            Point,
            [
                CURVE,
                AXIS,
                n("start", "基準位置", 0., -BIG, BIG, 1.),
                n("distance", "間隔", 10., 0.001, BIG, 0.5)
            ]
        ),
        K::CurvePlaneIntersect => node_spec!(
            "曲線と平面の交点",
            "曲線",
            "軸に垂直な平面（X・Y・Z = 位置）との交点・接点を、点列に沿った順で返します。平面と重なる区間は出入りの端だけ返し、全体が重なる場合は点を返しません。",
            "curve plane intersection crossing 交点 平面",
            Point,
            [CURVE, AXIS, n("position", "位置", 0., -BIG, BIG, 1.)]
        ),
        K::CurvePlaneFramePoints => node_spec!(
            "曲線と任意平面の交点候補",
            "曲線",
            "原点と X・Y 方向から平面を作り、曲線の点列上の交点候補を曲線順に返します。滑らかな曲線では近似で、重複区間はエラーです。",
            "curve plane pcx intersection point arbitrary plane 平面 交点 任意",
            Point,
            [
                CURVE,
                g("origin", "平面の原点", DataType::Point),
                g("x_axis", "平面の X 方向", DataType::Point),
                g("y_axis", "平面の Y 方向", DataType::Point)
            ]
        ),
        K::CurvePlaneFrameParams => node_spec!(
            "曲線と任意平面のパラメータ",
            "曲線",
            "任意平面の交点候補に対応する曲線の正規化パラメータ (0〜1)。近接点の復元誤差が許容差を超える場合はエラーです。",
            "curve plane pcx intersection parameter t 平面 交差 パラメータ",
            Number,
            [
                CURVE,
                g("origin", "平面の原点", DataType::Point),
                g("x_axis", "平面の X 方向", DataType::Point),
                g("y_axis", "平面の Y 方向", DataType::Point)
            ]
        ),
        K::CurvePlaneFrameUv => node_spec!(
            "曲線と任意平面の UV",
            "曲線",
            "任意平面上の交点候補を、指定した原点と直交化した X・Y 軸に沿う座標 (u, v, 0) として返します。単位はモデル単位です。",
            "curve plane pcx intersection uv coordinates 平面 交差 座標",
            Point,
            [
                CURVE,
                g("origin", "平面の原点", DataType::Point),
                g("x_axis", "平面の X 方向", DataType::Point),
                g("y_axis", "平面の Y 方向", DataType::Point)
            ]
        ),
        K::CurveSplitByPlane => node_spec!(
            "曲線を平面で分割",
            "曲線",
            "軸に垂直な平面で曲線を切り、できた断片を曲線のリストで返します。交わらなければ元の曲線のままです。",
            "split curve plane cut 分割 平面 切断",
            Curve,
            [CURVE, AXIS, n("position", "位置", 0., -BIG, BIG, 1.)]
        ),
        K::CurveSplitByCurve => node_spec!(
            "曲線を曲線で分割",
            "曲線",
            "1つ目の曲線を、2つ目の曲線との交点（許容距離以内で近づく所）で分割し、断片を曲線のリストで返します。交点がなければ元の曲線のままです。",
            "split curve curve intersection 交点 分割 トリム 交差",
            Curve,
            [
                CURVE,
                g("other", "交わる曲線", DataType::Curve),
                n("tolerance", "許容距離", 0.001, 0., BIG, 0.001)
            ]
        ),
        K::CurveTrimEnds => node_spec!(
            "曲線の両端を切り詰め",
            "曲線",
            "両端から指定の弧長ずつを切り落とします。精密曲線は元の基底を保持し、閉じた曲線は切り詰めると開きます。",
            "trim curve ends shorten 切り詰め 端 トリム",
            Curve,
            [
                CURVE,
                n("start", "始点側の長さ", 1., 0., BIG, 0.5),
                n("end", "終点側の長さ", 1., 0., BIG, 0.5)
            ]
        ),
        K::CurveExtend => node_spec!(
            "曲線を延長",
            "曲線",
            "開いた曲線を端の接線方向へ直線で延長します。元の形状を保てる端点固定NURBSと折れ線に対応します。",
            "extend curve lengthen 延長 のばす",
            Curve,
            [
                CURVE,
                n("start", "始点側の長さ", 5., 0., BIG, 0.5),
                n("end", "終点側の長さ", 5., 0., BIG, 0.5)
            ]
        ),
        K::PolylineFillet => node_spec!(
            "折れ線の角を丸める",
            "曲線",
            "折れ線の角を精密な円弧で丸めます。隣の辺が短い場合は半径を縮めます。分割数は表示用です。",
            "fillet polyline round corners 丸め フィレット 角",
            Curve,
            [
                CURVE,
                n("radius", "半径", 2., 0.001, BIG, 0.5),
                i("steps", "円弧の分割数", 8., 1., 64.)
            ]
        ),
        K::PolylineChamfer => node_spec!(
            "折れ線の角を面取り",
            "曲線",
            "折れ線の角を、頂点から指定の距離で斜めに切り落とします。隣の辺が短いときは辺の半分までにします。",
            "chamfer polyline bevel corners 面取り 角 斜め",
            Curve,
            [CURVE, n("distance", "距離", 2., 0.001, BIG, 0.5)]
        ),
        K::CurveSeam => node_spec!(
            "閉曲線の継ぎ目を動かす",
            "曲線",
            "閉じた曲線の始点（継ぎ目）を、全長に対する割合（0〜1）の位置へ動かします。0 と 1 では元の曲線を保ち、それ以外では曲線を点列で近似する場合があります。",
            "seam closed curve start move 継ぎ目 始点 閉曲線",
            Curve,
            [CURVE, n("position", "位置 (0〜1)", 0.5, 0., 1., 0.01)]
        ),
        K::CurveToPolyline => node_spec!(
            "曲線を折れ線に変換",
            "曲線",
            "弧長が等間隔になる点をつないだ折れ線に変えます。精密曲線は表示点に依存せず評価します。弦長は一般に等しくなりません。",
            "curve to polyline convert segments 折れ線 変換 分割",
            Curve,
            [CURVE, i("segments", "分割数", 24., 2., 1024.)]
        ),
        K::PolylineCollapse => node_spec!(
            "短い辺をつぶす",
            "曲線",
            "指定した長さより短い辺の両端を 1 点（中点）にまとめます。開いた曲線の端点は動かしません。",
            "polyline collapse short segments 短い辺 つぶす 簡略化",
            Curve,
            [CURVE, n("min_length", "最小の長さ", 1., 0., BIG, 0.1)]
        ),
        K::PolylineSmooth => node_spec!(
            "折れ線をなめらかに",
            "曲線",
            "各頂点を両隣の頂点の平均へ近づけて、折れ線をなめらかにします。開いた曲線の両端は動かしません。",
            "smooth polyline laplacian relax なめらか 平滑 折れ線",
            Curve,
            [
                CURVE,
                i("iterations", "回数", 5., 1., 100.),
                n("strength", "強さ (0〜1)", 0.5, 0., 1., 0.05)
            ]
        ),
        K::CurveTween => node_spec!(
            "2 曲線の中間",
            "曲線",
            "割合 0 では曲線 A、1 では曲線 B を形を変えずに返します。中間値では、対応する点を混ぜた折れ線を返します。両方とも開いた曲線か、両方とも閉じた曲線にします。",
            "tween curve blend morph interpolate 中間 補間 ブレンド",
            Curve,
            [
                g("a", "曲線 A", DataType::Curve),
                g("b", "曲線 B", DataType::Curve),
                n("factor", "割合 (0〜1)", 0.5, 0., 1., 0.05),
                i("samples", "分割数", 48., 4., 512.)
            ]
        ),
        K::CurveFilletAtParameter => node_spec!(
            "指定位置の曲線フィレット",
            "曲線",
            "開いた折れ線の指定位置に最も近い角を、指定半径の正確な円弧で丸めます。半径が大きすぎる場合はエラーになり、勝手に縮小しません。結果は二次NURBSとして再パラメータ化します。",
            "curve fillet parameter exact rational corner 曲線 フィレット 角 丸め",
            Curve,
            [
                CURVE,
                n("parameter", "角に近い位置 (0〜1)", 0.5, 0., 1., 0.01),
                n("radius", "半径", 1., 1e-6, BIG, 0.1)
            ]
        ),
        K::CurveExtremeInDirection => node_spec!(
            "曲線の最高点・最低点",
            "曲線",
            "指定方向に沿う最大・最小点を求めます。直線・折れ線・二次有理曲線に対応し、最大と最小を選択して個別に出力します。",
            "curve extremes highest lowest direction 最高点 最低点 極値",
            Point,
            [
                CURVE,
                g("direction", "極値方向", DataType::Point),
                i("mode", "0:最高点 1:最低点", 0., 0., 1.)
            ]
        ),
        K::CurveSideInPlane => node_spec!(
            "平面内の曲線の左右",
            "曲線",
            "平面上の直線・折れ線に対し -1:左、0:一致、1:右を返します。最近区間の側が不定の場合はエラーになります。",
            "curve side plane left right 左右 向き",
            Number,
            [
                CURVE,
                g("point", "測る点", DataType::Point),
                g("origin", "平面の原点", DataType::Point),
                g("point_x", "平面上の点 X", DataType::Point),
                g("point_y", "平面上の点 Y", DataType::Point)
            ]
        ),
        K::CurveProjectToPlane => node_spec!(
            "任意平面に曲線を投影",
            "曲線",
            "平面上の3点で指定した平面へ直交投影します。元の精密曲線を保ちます。退化した平面や点に縮退する投影はエラーになります。",
            "curve orthogonal project plane projection 任意平面 投影",
            Curve,
            [
                CURVE,
                g("origin", "平面の原点", DataType::Point),
                g("point_x", "平面上の点 X", DataType::Point),
                g("point_y", "平面上の点 Y", DataType::Point)
            ]
        ),
        K::CurveSplitAtCurve => node_spec!(
            "曲線の交点で分割",
            "曲線",
            "開いた直線・折れ線を別の直線・折れ線との交点で分割します。重複区間、曲線の高次区間、閉じた対象は未対応です。",
            "curve split intersection shatter 交点 分割",
            Curve,
            [
                CURVE,
                g("cutter", "分割する曲線", DataType::Curve),
                n("tolerance", "許容差", 1e-6, 1e-9, 1., 1e-6)
            ]
        ),
        K::CurveTweenThrough => node_spec!(
            "複数曲線の経由補間",
            "曲線",
            "指定した位置で元の曲線を通過します。中間は弧長に沿って点数をそろえ、位置に応じた三次補間を行う折れ線近似です。2曲線の場合は従来の中間ノードを使います。",
            "tween through curves multi section catmull rom 経由 補間",
            Curve,
            [
                g("curves", "曲線のリスト", DataType::Curve),
                g("positions", "通過位置のリスト (0〜1)", DataType::Number),
                n("factor", "割合 (0〜1)", 0.5, 0., 1., 0.01),
                i("samples", "分割数", 48., 4., 512.)
            ]
        ),
        K::BoundarySurfaces => node_spec!(
            "境界から平面曲面",
            "精密曲面",
            "同じ平面上の閉じた折れ線から精密B-rep面を作ります。穴、島、離れた外周に対応します。交差・接触・非平面・高次曲線はエラーになります。",
            "boundary surfaces planar brep holes 境界 平面 穴",
            Brep,
            [g("curves", "閉じた境界のリスト", DataType::Curve)]
        ),
        K::CurveCatenary => node_spec!(
            "懸垂線（カテナリー）",
            "曲線",
            "2 点の間に、指定の長さのひもを重力でたらしたときの形。重力は -Z 方向。長さは 2 点間の距離より長くします。",
            "catenary hanging chain cable 懸垂線 カテナリー ひも",
            Curve,
            [
                g("start", "始点", DataType::Point),
                g("end", "終点", DataType::Point),
                n("length", "ひもの長さ", 120., 0.001, BIG, 1.),
                i("samples", "分割数", 48., 4., 512.)
            ]
        ),
        K::RectangleTwoPoint => node_spec!(
            "2 点から長方形",
            "曲線",
            "対角の 2 点から、XY 平面に平行な長方形を作ります。高さ（Z）は 1 点目に合わせます。",
            "rectangle two points corners 長方形 2点 対角",
            Curve,
            [
                g("a", "角 A", DataType::Point),
                g("b", "角 B", DataType::Point)
            ]
        ),
        K::PolygonByEdge => node_spec!(
            "辺の長さから正多角形",
            "曲線",
            "辺の長さと辺の数から、原点が中心の XY 平面上の正多角形を作ります。",
            "polygon edge length regular 正多角形 辺 長さ",
            Curve,
            [
                i("sides", "辺の数", 6., 3., 256.),
                n("edge", "辺の長さ", 10., 0.001, BIG, 0.5)
            ]
        ),
        K::ArcStartEndTangent => node_spec!(
            "始点・終点・接線から円弧",
            "曲線",
            "始点で指定の向きに接して終点を通る円弧。向きは「接線の向き」の点を原点からのベクトルとして使います。向きが終点の方向と一直線なら作れません。",
            "arc sed start end direction tangent 円弧 接線",
            Curve,
            [
                g("start", "始点", DataType::Point),
                g("end", "終点", DataType::Point),
                g("tangent", "接線の向き", DataType::Point)
            ]
        ),
        K::SurfaceFromGrid => node_spec!(
            "点群から曲面",
            "精密曲面",
            "格子状に並べた点から曲面を作ります。点は U 方向の列ごとに並べます。次数 1 は点をすべて通る折れ面、2〜3 は点を制御点とするなめらかな面（点は通りません）。",
            "surface from points grid control net 点群 格子 曲面",
            Surface,
            [
                g("points", "点のリスト", DataType::Point),
                i("count_u", "U 方向の点数", 4., 2., MAX_GRID as f64),
                i("degree", "次数", 1., 1., 3.)
            ]
        ),
        K::SurfaceSum => node_spec!(
            "和曲面",
            "精密曲面",
            "2 本の曲線 A・B の「和」でできる曲面。A を B に沿ってずらして掃いた形（平行移動の曲面）です。曲線は点列にして折れ面で作ります。",
            "sum surface translation sweep 和曲面 平行移動",
            Surface,
            [
                g("a", "曲線 A", DataType::Curve),
                g("b", "曲線 B", DataType::Curve),
                i("samples", "分割数", 12., 2., (MAX_GRID - 1) as f64)
            ]
        ),
        K::SurfaceEdge => node_spec!(
            "4 辺から曲面",
            "精密曲面",
            "つながった 4 本の曲線で囲まれた曲面（クーンズパッチ）。底・上・左・右の順に接続します。向きは自動で合わせ、端がつながっていなければエラーにします。",
            "edge surface coons patch boundary 4辺 クーンズ 境界",
            Surface,
            [
                g("bottom", "底の辺", DataType::Curve),
                g("top", "上の辺", DataType::Curve),
                g("left", "左の辺", DataType::Curve),
                g("right", "右の辺", DataType::Curve),
                i("samples", "分割数", 12., 2., (MAX_GRID - 1) as f64),
                n("tolerance", "端の許容差", 0.1, 0., BIG, 0.01)
            ]
        ),
        K::SurfaceIsotrim => node_spec!(
            "曲面の一部を切り出す",
            "精密曲面",
            "正規化 U・V で部分曲面を作ります。全範囲、平面、制御点上限内の非周期NURBSは精密形状を保持します。周期面・解析回転面・上限超過時は格子近似です。",
            "isotrim sub surface extract domain 切り出し 部分 範囲",
            Surface,
            [
                SURFACE,
                n("u0", "U 開始", 0., 0., 1., 0.05),
                n("u1", "U 終了", 0.5, 0., 1., 0.05),
                n("v0", "V 開始", 0., 0., 1., 0.05),
                n("v1", "V 終了", 0.5, 0., 1., 0.05),
                i("samples", "分割数", 16., 2., (MAX_GRID - 1) as f64)
            ]
        ),
        K::SurfaceTiles => node_spec!(
            "曲面を格子状に分割",
            "精密曲面",
            "曲面をU・V方向に等分し、U優先順に返します。1×1、平面、制御点上限内の非周期NURBSは精密。周期面・回転面・上限超過時は格子近似です。",
            "divide surface tiles split patches 分割 タイル 面",
            Surface,
            [
                SURFACE,
                i("tiles_u", "U の分割数", 3., 1., 8.),
                i("tiles_v", "V の分割数", 3., 1., 8.),
                i("samples", "各タイルの分割数", 8., 2., (MAX_GRID - 1) as f64)
            ]
        ),
        K::SurfaceClosestUv => node_spec!(
            "曲面上の最近点の UV",
            "精密曲面",
            "点に最も近い曲面上の位置を [U, V]（0〜1）で返します。解析曲面は既存の厳密投影からUVを復元し、NURBSはノット区間の数値探索（大域最適保証なし）。周期シームと球の極は代表UVを返します。",
            "surface closest point uv parameter 最近点 UV パラメータ",
            Number,
            [SURFACE, g("point", "点", DataType::Point)]
        ),
        K::SurfacePlanarCheck => node_spec!(
            "平面の曲面か",
            "精密曲面",
            "曲面が平面にほぼ乗っていれば 1、そうでなければ 0。曲面上の 9×9 点が最も合う平面から許容差以内かで判定します。",
            "planar surface flat test 平面 平坦 判定",
            Number,
            [SURFACE, n("tolerance", "許容差", 0.01, 0., BIG, 0.01)]
        ),
        K::ExtrudeToPoint => node_spec!(
            "点へ押し出し",
            "精密曲面",
            "曲線の各辺と 1 つの点（頂点）を結んだ三角形でできる、円錐状のメッシュ。閉じた曲線は一周します。底のふたはありません。",
            "extrude to point cone apex 点 円錐 押し出し",
            Mesh,
            [CURVE, g("apex", "頂点の位置", DataType::Point)]
        ),
        _ => None,
    }
}

// ---------------------------------------------------------------- small vector helpers

fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: P, s: f64) -> P {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn lerp(a: P, b: P, t: f64) -> P {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn dist(a: P, b: P) -> f64 {
    length(sub(a, b))
}

fn unit(a: P) -> Option<P> {
    let l = length(a);
    (l.is_finite() && l > EPS).then(|| scale(a, 1. / l))
}

// ---------------------------------------------------------------- argument helpers

fn curve_at<'a>(a: &[&'a Value], k: usize) -> R<&'a Curve> {
    match a.get(k).copied() {
        Some(Value::Curve(c)) => Ok(c.as_ref()),
        _ => Err("曲線を接続してください。".into()),
    }
}

fn point_at_arg(a: &[&Value], k: usize) -> R<P> {
    match a.get(k).copied() {
        Some(Value::Point(p)) => Ok(*p),
        _ => Err("点を接続してください。".into()),
    }
}

fn surface_at<'a>(a: &[&'a Value], k: usize) -> R<&'a Surface> {
    match a.get(k).copied() {
        Some(Value::Surface(s)) => Ok(s.geometry()),
        _ => Err("曲面を接続してください。".into()),
    }
}

fn number(v: f64) -> R<Vec<Value>> {
    if v.is_finite() {
        Ok(vec![Value::Number(v)])
    } else {
        Err("計算結果が大きすぎます。".into())
    }
}

fn flag(v: bool) -> R<Vec<Value>> {
    number(if v { 1. } else { 0. })
}

fn point_value(p: P) -> R<Value> {
    if finite_point(p) {
        Ok(Value::Point(p))
    } else {
        Err("計算結果が大きすぎます。".into())
    }
}

fn setting(lists: &[&[Value]], index: usize) -> R<f64> {
    lists
        .get(index)
        .and_then(|l| l.first())
        .ok_or("設定の値がありません。")?
        .number()
}

fn points_of(list: &[Value]) -> R<Vec<P>> {
    if list.len() > MAX_POINTS * 2 {
        return Err("点が多すぎます。".into());
    }
    list.iter()
        .map(|v| match v {
            Value::Point(p) => Ok(*p),
            _ => Err("点のリストを接続してください。".to_string()),
        })
        .collect()
}

// ---------------------------------------------------------------- curve readers and builders

/// Vertices of the stored point list; a repeated closing point is dropped.
fn vertices(c: &Curve) -> R<Vec<P>> {
    let mut v = c.points.clone();
    if c.closed
        && v.len() > 1
        && let (Some(&f), Some(&l)) = (v.first(), v.last())
        && dist(f, l) <= EPS
    {
        v.pop();
    }
    if v.len() < 2 {
        return Err("曲線の点が足りません。".into());
    }
    if v.len() > MAX_POINTS * 2 {
        return Err("曲線の点が多すぎます。点を間引いてから使ってください。".into());
    }
    Ok(v)
}

/// Vertices as a walkable path; a closed curve returns to its first point.
fn open_path(c: &Curve) -> R<Vec<P>> {
    let mut v = vertices(c)?;
    if c.closed
        && let Some(&f) = v.first()
    {
        v.push(f);
    }
    Ok(v)
}

/// Path for sampling-based nodes: exact non-polyline curves are sampled densely.
fn dense_path(c: &Curve, stop: &dyn Fn() -> bool) -> R<Vec<P>> {
    let curved = c
        .geometry
        .as_ref()
        .filter(|gm| !gm.as_nurbs().is_some_and(|nb| nb.degree() == 1));
    let Some(gm) = curved else {
        let mut path = open_path(c)?;
        path.dedup_by(|cur, prev| dist(*cur, *prev) <= 1e-9);
        return check_path(path);
    };
    let mut path = gm.preview(DENSE, stop)?;
    if gm.closed()?
        && let Some(&f) = path.first()
    {
        path.push(f);
    }
    path.dedup_by(|cur, prev| dist(*cur, *prev) <= 1e-9);
    check_path(path)
}

/// Attach degree-elevated straight Bezier spans to a clamped, full-domain NURBS.
/// The original knots, control points and weights stay in their original order.
/// Interior joins have multiplicity p (C0 in the knot representation); the
/// line is chosen along the endpoint tangent, so the geometric join is G1.
/// A trimmed, unclamped or analytic non-NURBS basis cannot be concatenated
/// using this API without changing its original shape; refuse rather than sample.
fn extend_curve_line(c: &Curve, start: f64, end: f64, stop: &dyn Fn() -> bool) -> R<Value> {
    let legacy;
    let geometry = if let Some(g) = &c.geometry {
        g
    } else {
        legacy = CurveGeometry::nurbs(NurbsCurve::polyline(dense_path(c, stop)?, false)?);
        &legacy
    };
    if geometry.closed()? {
        return Err("閉じた曲線は延長できません。".into());
    }
    let unsupported = "元の形状を保てる端点固定NURBS全区間の直線延長のみ対応しています。";
    let basis = geometry.as_nurbs().ok_or(unsupported)?;
    let [lo, hi] = basis.domain();
    let reversed = geometry.domain() == [hi, lo];
    if basis.periodic() || (!reversed && geometry.domain() != [lo, hi]) {
        return Err(unsupported.into());
    }
    let degree = basis.degree();
    let mut knots = basis.knots().to_vec();
    if !knots[..=degree].iter().all(|&u| u == lo)
        || !knots[knots.len() - degree - 1..].iter().all(|&u| u == hi)
    {
        return Err(unsupported.into());
    }
    // Work in the original native orientation; only reverse the final interval.
    let (start, end) = if reversed { (end, start) } else { (start, end) };
    let native = if reversed {
        geometry.reversed()
    } else {
        geometry.clone()
    };
    let span = hi - lo;
    let mut points = basis.control_points();
    let mut weights = basis.weights();
    let unresolved = "延長区間を数値的に表現できません。";
    if start > 0. {
        let endpoint = points[0];
        let tangent = native.tangent(0.)?;
        let outer = lo - span;
        if !outer.is_finite() || outer >= lo || add(endpoint, scale(tangent, -start)) == endpoint {
            return Err(unresolved.into());
        }
        let mut prefix = Vec::with_capacity(degree + points.len());
        for j in (1..=degree).rev() {
            prefix.push(add(
                endpoint,
                scale(tangent, -start * (j as f64 / degree as f64)),
            ));
        }
        prefix.append(&mut points);
        points = prefix;
        let mut prefix = vec![weights[0]; degree];
        prefix.append(&mut weights);
        weights = prefix;
        let mut prefix = vec![outer; degree + 1];
        // Reduce the original clamped endpoint to an internal join of multiplicity p.
        prefix.extend_from_slice(&knots[1..]);
        knots = prefix;
    }
    if end > 0. {
        let endpoint = *points.last().ok_or(unresolved)?;
        let tangent = native.tangent(1.)?;
        let outer = hi + span;
        if !outer.is_finite() || outer <= hi || add(endpoint, scale(tangent, end)) == endpoint {
            return Err(unresolved.into());
        }
        let weight = *weights.last().ok_or(unresolved)?;
        for j in 1..=degree {
            points.push(add(
                endpoint,
                scale(tangent, end * (j as f64 / degree as f64)),
            ));
            weights.push(weight);
        }
        knots.pop();
        knots.extend(std::iter::repeat_n(outer, degree + 1));
    }
    cancelled(stop)?;
    let basis = NurbsCurve::new(degree, points, weights, knots)?;
    // Degree-one control points are the actual vertices, not a dense sampling.
    let display = (degree == 1).then(|| basis.control_points());
    let geometry = CurveGeometry::nurbs(basis);
    let geometry = if reversed {
        geometry.reversed()
    } else {
        geometry
    };
    if geometry.closed()? {
        return Err("延長後の始点と終点が一致します。".into());
    }
    let points = if let Some(mut display) = display {
        if reversed {
            display.reverse();
        }
        display
    } else {
        geometry.preview(DENSE, stop)?
    };
    let points = check_path(points)?;
    if points.len() > MAX_POINTS * 2 {
        return Err("曲線の点が多すぎます。点を間引いてから使ってください。".into());
    }
    Ok(Value::Curve(Arc::new(Curve {
        points,
        closed: false,
        geometry: Some(geometry),
    })))
}

/// Paths for distance/nearest-point nodes. Stored polylines keep repeated and
/// sub-tolerance vertices so a zero-length edge remains a valid point segment.
/// Exact curved geometry keeps the existing bounded dense-sampling behaviour.
fn distance_path(c: &Curve, stop: &dyn Fn() -> bool) -> R<Vec<P>> {
    let curved = c
        .geometry
        .as_ref()
        .filter(|gm| !gm.as_nurbs().is_some_and(|nb| nb.degree() == 1));
    let Some(gm) = curved else {
        return check_path(open_path(c)?);
    };
    let mut path = gm.preview(DENSE, stop)?;
    if gm.closed()?
        && let Some(&first) = path.first()
    {
        path.push(first);
    }
    path.dedup_by(|cur, prev| dist(*cur, *prev) <= 1e-9);
    check_path(path)
}

fn check_path(path: Vec<P>) -> R<Vec<P>> {
    if path.len() < 2 {
        return Err("曲線の長さがほぼ 0 です。".into());
    }
    if path.iter().any(|p| !finite_point(*p)) {
        return Err("曲線の座標が大きすぎます。".into());
    }
    Ok(path)
}

/// Curve–Plane needs all distinct sampled vertices: a short edge can cross
/// the plane even when its length is below dense_path's cleanup threshold.
/// Keep the legacy sampling density and bounds, but only remove exact repeats
/// (including a repeated closing vertex). No plane distance tolerance is added.
fn curve_plane_sample_path(c: &Curve, stop: &dyn Fn() -> bool) -> R<Vec<P>> {
    let curved = c
        .geometry
        .as_ref()
        .filter(|gm| !gm.as_nurbs().is_some_and(|nb| nb.degree() == 1));
    let (mut path, closed) = if let Some(gm) = curved {
        (gm.preview(DENSE, stop)?, gm.closed()?)
    } else {
        // Degree-one geometry is handled from the stored vertices, but its
        // actual closure is authoritative: a closed flag on open degree-one
        // geometry must not synthesize a phantom closing edge.
        let closed = match c.geometry.as_ref() {
            Some(gm) => gm.closed()?,
            None => c.closed,
        };
        let mut count = c.points.len();
        if closed && count > 1 && c.points.first() == c.points.last() {
            count -= 1;
        }
        if count < 2 {
            return Err("曲線の点が足りません。".into());
        }
        if count > MAX_POINTS * 2 {
            return Err("曲線の点が多すぎます。点を間引いてから使ってください。".into());
        }
        (c.points[..count].to_vec(), closed)
    };
    if closed && let Some(&first) = path.first() {
        path.push(first);
    }
    path.dedup();
    check_path(path)
}

/// Open-curve `CurveSplitByPlane`: keep every distinct sample through cutting,
/// then apply the all-or-nothing fragment resolution and completeness checks.
fn split_open_plane(
    a: &[&Value],
    c: &Curve,
    axis: usize,
    position: f64,
    stop: &dyn Fn() -> bool,
) -> R<Vec<Value>> {
    let path = curve_plane_sample_path(c, stop)?;
    let original_value =
        || -> R<Vec<Value>> { Ok(a.first().map(|v| (*v).clone()).into_iter().collect()) };

    // Open curves classify an isolated on-plane vertex once and isolate every
    // coincident interval, including a start/end boundary overlap.
    // Boundary-overlap symmetry is a NODES decision, not a RhinoCommon claim.
    // Strict crossings keep the plane coordinate exact. Sampling uses
    // curve_plane_sample_path, so distinct adjacent samples within 1e-9 are
    // not merged.
    fn open_split_hits(path: &[P], axis: usize, position: f64) -> Vec<(P, usize)> {
        let mut hits = Vec::new();
        let mut k = 0usize;
        while k < path.len() {
            if path[k][axis] != position {
                if let Some(&next) = path.get(k + 1) {
                    let (fa, fb) = (path[k][axis] - position, next[axis] - position);
                    if (fa < 0. && fb > 0.) || (fa > 0. && fb < 0.) {
                        hits.push((curve_plane_crossing_point(path[k], next, axis, position), k));
                    }
                }
                k += 1;
                continue;
            }

            let start = k;
            let mut end = k;
            while end + 1 < path.len() && path[end + 1][axis] == position {
                end += 1;
            }
            if start > 0 && end + 1 < path.len() {
                hits.push((path[start], start - 1));
                if end > start {
                    hits.push((path[end], end - 1));
                }
            } else if start == 0 && end + 1 < path.len() && end > start {
                hits.push((path[end], end - 1));
            } else if start > 0 && end + 1 == path.len() && end > start {
                hits.push((path[start], start - 1));
            }
            k = end + 1;
        }
        hits
    }

    // Empty event lists cover no-hit, endpoint-only contacts and fully
    // coplanar open paths: those return the original exact Value.
    let hits = open_split_hits(&path, axis, position);
    if hits.is_empty() {
        return original_value();
    }
    let mut pieces: Vec<Vec<P>> = Vec::new();
    let mut current = vec![path[0]];
    let mut next_hit = 0usize;
    for k in 0..path.len() - 1 {
        if let Some((p, seg)) = hits.get(next_hit)
            && *seg == k
        {
            current.push(*p);
            pieces.push(std::mem::replace(&mut current, vec![*p]));
            next_hit += 1;
        }
        current.push(path[k + 1]);
    }
    pieces.push(current);

    let mut usable: Vec<Vec<P>> = Vec::new();
    let mut discarded = false;
    for piece in pieces {
        if piece.len() >= 2 && piece.windows(2).any(|w| dist(w[0], w[1]) > 1e-9) {
            usable.push(piece);
        } else {
            discarded = true;
        }
    }

    // An open split is all-or-nothing: a discarded fragment would shorten an
    // end, bridge over a subthreshold spike, or disconnect the pieces. Return
    // the original exact Value instead of a partial reconstruction. This is a
    // NODES resolution policy, not a RhinoCommon claim.
    if discarded || usable.len() < 2 {
        return original_value();
    }

    // Usable open pieces keep distinct vertices that merely lie close to a cut
    // point. Remove only exact adjacent repeats, then share the same
    // validation and degree-1 build as poly_value.
    let mut out = Vec::new();
    for mut piece in usable {
        piece.dedup();
        out.push(poly_value_deduped(piece, false)?);
    }

    // Completeness: no fragment may be missing, consecutive pieces must share
    // the exact cut point, and every interior boundary must sit exactly on the
    // plane.
    let mut complete = out.len() >= 2;
    if complete {
        let first = match out.first() {
            Some(Value::Curve(curve)) => curve.points.first(),
            _ => None,
        };
        let last = match out.last() {
            Some(Value::Curve(curve)) => curve.points.last(),
            _ => None,
        };
        complete &= first == path.first();
        complete &= last == path.last();
    }
    if complete {
        for pair in out.windows(2) {
            let end = match &pair[0] {
                Value::Curve(curve) => curve.points.last(),
                _ => None,
            };
            let start = match &pair[1] {
                Value::Curve(curve) => curve.points.first(),
                _ => None,
            };
            if end.is_none() || start.is_none() || end != start {
                complete = false;
                break;
            }
        }
    }
    if complete {
        for (i, value) in out.iter().enumerate() {
            let Value::Curve(curve) = value else {
                complete = false;
                break;
            };
            if i > 0 && curve.points.first().is_none_or(|p| p[axis] != position) {
                complete = false;
                break;
            }
            if i + 1 < out.len() && curve.points.last().is_none_or(|p| p[axis] != position) {
                complete = false;
                break;
            }
        }
    }
    if !complete {
        return original_value();
    }
    Ok(out)
}

fn cumulative(path: &[P]) -> Vec<f64> {
    let mut out = Vec::with_capacity(path.len());
    let mut total = 0.;
    for (k, p) in path.iter().enumerate() {
        if k > 0 {
            total += dist(path[k - 1], *p);
        }
        out.push(total);
    }
    out
}

/// Point at arc length `s` (clamped) along the path; `cum` comes from `cumulative`.
fn point_on(path: &[P], cum: &[f64], s: f64) -> P {
    if path.len() < 2 || cum.len() != path.len() {
        return path.first().copied().unwrap_or([0.; 3]);
    }
    let total = cum.last().copied().unwrap_or(0.);
    let s = s.clamp(0., total);
    let idx = cum.partition_point(|x| *x < s).clamp(1, path.len() - 1);
    let span = cum[idx] - cum[idx - 1];
    let t = if span > EPS {
        (s - cum[idx - 1]) / span
    } else {
        0.
    };
    lerp(path[idx - 1], path[idx], t.clamp(0., 1.))
}

/// The part of the path between two arc lengths.
fn sub_path(path: &[P], cum: &[f64], s0: f64, s1: f64) -> Vec<P> {
    let mut out = vec![point_on(path, cum, s0)];
    for (p, c) in path.iter().zip(cum) {
        if *c > s0 + 1e-9 && *c < s1 - 1e-9 {
            out.push(*p);
        }
    }
    out.push(point_on(path, cum, s1));
    out
}

/// `count` points (>= 2) spaced evenly by arc length, ends included.
fn sample_even(path: &[P], count: usize) -> Vec<P> {
    let cum = cumulative(path);
    let total = cum.last().copied().unwrap_or(0.);
    let last = (count.max(2) - 1) as f64;
    (0..count.max(2))
        .map(|k| point_on(path, &cum, total * k as f64 / last))
        .collect()
}

/// A new polyline curve value with exact degree-1 geometry.
fn poly_value(mut points: Vec<P>, closed: bool) -> R<Value> {
    points.dedup_by(|cur, prev| dist(*cur, *prev) <= 1e-9);
    poly_value_deduped(points, closed)
}

/// Validation and degree-1 build shared by tolerance-based and exact-repeat
/// outputs. The caller has already removed its chosen adjacent duplicates.
fn poly_value_deduped(mut points: Vec<P>, closed: bool) -> R<Value> {
    if closed
        && points.len() > 1
        && let (Some(&f), Some(&l)) = (points.first(), points.last())
        && dist(f, l) <= 1e-9
    {
        points.pop();
    }
    if points.iter().any(|p| !finite_point(*p)) {
        return Err("曲線の座標が大きすぎます。".into());
    }
    if points.len() < if closed { 3 } else { 2 } {
        return Err("この設定では曲線が残りません。値を調整してください。".into());
    }
    if points.len() > MAX_POINTS * 2 {
        return Err("曲線の点が多すぎます。".into());
    }
    let geometry = CurveGeometry::nurbs(NurbsCurve::polyline(points.clone(), closed)?);
    Ok(Value::Curve(Arc::new(Curve {
        points,
        closed,
        geometry: Some(geometry),
    })))
}

fn geometry_curve(gm: CurveGeometry, segments: usize, stop: &dyn Fn() -> bool) -> R<Value> {
    let closed = gm.closed()?;
    let points = gm.preview(segments, stop)?;
    if points.len() < 2 || points.iter().any(|p| !finite_point(*p)) {
        return Err("曲線の表示点を作れませんでした。".into());
    }
    Ok(Value::Curve(Arc::new(Curve {
        points,
        closed,
        geometry: Some(gm),
    })))
}

// ---------------------------------------------------------------- fitting

/// Symmetric 3x3 eigen-decomposition by Jacobi rotations: (values, vectors as columns).
fn jacobi(mut a: [[f64; 3]; 3]) -> ([f64; 3], [[f64; 3]; 3]) {
    let mut v = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
    for _ in 0..64 {
        let (mut p, mut q, mut big) = (0usize, 1usize, a[0][1].abs());
        if a[0][2].abs() > big {
            (p, q, big) = (0, 2, a[0][2].abs());
        }
        if a[1][2].abs() > big {
            (p, q, big) = (1, 2, a[1][2].abs());
        }
        let trace = a[0][0].abs() + a[1][1].abs() + a[2][2].abs();
        if big <= 1e-15 * trace || big == 0. {
            break;
        }
        let theta = (a[q][q] - a[p][p]) / (2. * a[p][q]);
        let sign = if theta >= 0. { 1. } else { -1. };
        let t = sign / (theta.abs() + (theta * theta + 1.).sqrt());
        let c = 1. / (t * t + 1.).sqrt();
        let s = t * c;
        for k in 0..3 {
            let (akp, akq) = (a[k][p], a[k][q]);
            a[k][p] = c * akp - s * akq;
            a[k][q] = s * akp + c * akq;
        }
        for k in 0..3 {
            let (apk, aqk) = (a[p][k], a[q][k]);
            a[p][k] = c * apk - s * aqk;
            a[q][k] = s * apk + c * aqk;
        }
        for k in 0..3 {
            let (vkp, vkq) = (v[k][p], v[k][q]);
            v[k][p] = c * vkp - s * vkq;
            v[k][q] = s * vkp + c * vkq;
        }
    }
    ([a[0][0], a[1][1], a[2][2]], v)
}

struct Fit {
    center: P,
    /// Principal axes, largest spread first; the last one is the best-fit plane normal.
    axes: [P; 3],
}

fn principal_axes(points: &[P]) -> R<Fit> {
    if points.len() < 2 {
        return Err("点が足りません。".into());
    }
    let nf = points.len() as f64;
    let center = scale(points.iter().fold([0.; 3], |acc, p| add(acc, *p)), 1. / nf);
    let mut m = [[0.; 3]; 3];
    for p in points {
        let d = sub(*p, center);
        for r in 0..3 {
            for q in 0..3 {
                m[r][q] += d[r] * d[q];
            }
        }
    }
    let (values, vectors) = jacobi(m);
    let mut order = [0usize, 1, 2];
    order.sort_by(|x, y| values[*y].total_cmp(&values[*x]));
    let axis = |k: usize| -> P {
        let col = order[k];
        [vectors[0][col], vectors[1][col], vectors[2][col]]
    };
    Ok(Fit {
        center,
        axes: [axis(0), axis(1), axis(2)],
    })
}

/// Least-squares circle (Kasa fit) in the best-fit plane: (center, normal, radius).
fn fit_circle(points: &[P]) -> R<(P, P, f64)> {
    if points.len() < 3 {
        return Err("円をあてはめるには 3 点以上が必要です。".into());
    }
    let fit = principal_axes(points)?;
    let (e1, e2) = (fit.axes[0], fit.axes[1]);
    let normal = unit(cross(e1, e2)).ok_or("点が一直線に近く、円を決められません。")?;
    let (mut sxx, mut sxy, mut syy, mut sxz, mut syz, mut sz) = (0., 0., 0., 0., 0., 0.);
    for p in points {
        let d = sub(*p, fit.center);
        let (x, y) = (dot(d, e1), dot(d, e2));
        let z = x * x + y * y;
        sxx += x * x;
        sxy += x * y;
        syy += y * y;
        sxz += x * z;
        syz += y * z;
        sz += z;
    }
    let det = sxx * syy - sxy * sxy;
    if det.abs() <= 1e-12 * sxx.abs().max(1e-300) * syy.abs().max(1e-300) {
        return Err("点が一直線に近く、円を決められません。".into());
    }
    let a = (sxz * syy - syz * sxy) / det;
    let b = (sxx * syz - sxy * sxz) / det;
    let k = sz / points.len() as f64;
    let (cx, cy) = (a / 2., b / 2.);
    let r2 = k + cx * cx + cy * cy;
    if !(r2.is_finite() && r2 > EPS) {
        return Err("円の半径を決められません。".into());
    }
    let center = add(fit.center, add(scale(e1, cx), scale(e2, cy)));
    if !finite_point(center) {
        return Err("円が大きすぎます。".into());
    }
    Ok((center, normal, r2.sqrt()))
}

/// Points of a curve for fitting: no repeated closing point.
fn fit_points(c: &Curve, stop: &dyn Fn() -> bool) -> R<Vec<P>> {
    let mut path = dense_path(c, stop)?;
    if let (Some(&f), Some(&l)) = (path.first(), path.last())
        && path.len() > 2
        && dist(f, l) <= 1e-9
    {
        path.pop();
    }
    Ok(path)
}

// ---------------------------------------------------------------- segment geometry

/// Cross product with the subtracted product's rounding error recovered.
fn robust_cross(a: P, b: P) -> P {
    std::array::from_fn(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        let q = a[k] * b[j];
        a[j].mul_add(b[k], -q) + (-a[k]).mul_add(b[j], q)
    })
}

/// Closest points of two segments (clamped to both segments).
pub(crate) fn closest_segments(p1: P, q1: P, p2: P, q2: P) -> (P, P) {
    let d1 = sub(q1, p1);
    let d2 = sub(q2, p2);
    let r = sub(p1, p2);
    let a = dot(d1, d1);
    let e = dot(d2, d2);
    let f = dot(d2, r);
    let tiny = 1e-24;
    let (s, t);
    if a <= tiny && e <= tiny {
        return (p1, p2);
    }
    if a <= tiny {
        s = 0.;
        t = (f / e).clamp(0., 1.);
    } else {
        let c = dot(d1, r);
        if e <= tiny {
            t = 0.;
            s = (-c / a).clamp(0., 1.);
        } else {
            let b = dot(d1, d2);
            let denom = a * e - b * b;
            let mut s1 = if denom > 1e-12 * a * e {
                (b * f - c * e) / denom
            } else {
                // A small Gram determinant can lose every significant bit.
                // The perpendicular direction is still usable for shallow
                // crossings; keep the old tie if it yields no usable square.
                let n = robust_cross(d1, d2);
                let n2 = dot(n, n);
                if n2 > 0. {
                    dot(robust_cross(d2, r), n) / n2
                } else {
                    0.
                }
            }
            .clamp(0., 1.);
            let mut t1 = (b * s1 + f) / e;
            if t1 < 0. {
                t1 = 0.;
                s1 = (-c / a).clamp(0., 1.);
            } else if t1 > 1. {
                t1 = 1.;
                s1 = ((b - c) / a).clamp(0., 1.);
            }
            s = s1;
            t = t1;
        }
    }
    (add(p1, scale(d1, s)), add(p2, scale(d2, t)))
}

fn max_abs_component(v: P) -> f64 {
    v[0].abs().max(v[1].abs()).max(v[2].abs())
}

/// Evaluate value * numerator / denominator without needlessly overflowing
/// the intermediate ratio or underflowing a small numerator.
fn scaled_product_ratio(value: f64, numerator: f64, denominator: f64) -> f64 {
    if value == 0. || numerator == 0. {
        return 0.;
    }
    let ratio = numerator / denominator;
    if ratio.is_finite() && ratio != 0. {
        value * ratio
    } else {
        (value * numerator) / denominator
    }
}

/// A scale-independent unit direction and segment length. None means exactly
/// zero length; a nonzero short segment is never classified as a point.
fn segment_frame(a: P, b: P) -> R<Option<(P, f64)>> {
    let delta = sub(b, a);
    if !finite_point(delta) {
        return Err("線分の方向ベクトルが数値範囲を超えています。".into());
    }
    let magnitude = max_abs_component(delta);
    if magnitude == 0. {
        return Ok(None);
    }
    let scaled = [
        delta[0] / magnitude,
        delta[1] / magnitude,
        delta[2] / magnitude,
    ];
    let scaled_length = scaled[0].hypot(scaled[1]).hypot(scaled[2]);
    let length = magnitude * scaled_length;
    if !scaled_length.is_finite() || scaled_length == 0. || !length.is_finite() {
        return Err("線分の長さを数値範囲内で扱えません。".into());
    }
    let direction = [
        scaled[0] / scaled_length,
        scaled[1] / scaled_length,
        scaled[2] / scaled_length,
    ];
    Ok(Some((direction, length)))
}

/// Projection parameter of a point onto a segment, clamped to [0, 1].
fn projected_segment_parameter(point: P, start: P, direction: P, length: f64) -> R<f64> {
    let offset = sub(point, start);
    if !finite_point(offset) {
        return Err("点と線分の相対位置が数値範囲を超えています。".into());
    }
    let magnitude = max_abs_component(offset);
    if magnitude == 0. {
        return Ok(0.);
    }
    let scaled = [
        offset[0] / magnitude,
        offset[1] / magnitude,
        offset[2] / magnitude,
    ];
    let along = dot(scaled, direction);
    if !along.is_finite() {
        return Err("線分への射影を計算できません。".into());
    }
    let parameter = scaled_product_ratio(along, magnitude, length);
    if parameter.is_nan() {
        return Err("線分への射影を計算できません。".into());
    }
    Ok(parameter.clamp(0., 1.))
}

fn project_point_to_segment(point: P, start: P, end: P, frame: Option<(P, f64)>) -> R<P> {
    let Some((direction, length)) = frame else {
        return Ok(start);
    };
    let t = projected_segment_parameter(point, start, direction, length)?;
    let projected = lerp(start, end, t);
    if finite_point(projected) {
        Ok(projected)
    } else {
        Err("最近接点が数値範囲を超えています。".into())
    }
}

fn segment_pair_distance(a: P, b: P) -> R<f64> {
    let delta = sub(a, b);
    if !finite_point(delta) {
        return Err("最近接点間の距離が数値範囲を超えています。".into());
    }
    let distance = delta[0].hypot(delta[1]).hypot(delta[2]);
    if distance.is_finite() {
        Ok(distance)
    } else {
        Err("最近接点間の距離が数値範囲を超えています。".into())
    }
}

fn consider_segment_pair(best: &mut Option<(P, P, f64)>, a: P, b: P) -> R<()> {
    let distance = segment_pair_distance(a, b)?;
    if best.as_ref().is_none_or(|current| distance < current.2) {
        *best = Some((a, b, distance));
    }
    Ok(())
}

/// Analytic finite-segment proximity used only by Curve Distance and
/// Curve Nearest Points. Four boundary projections cover endpoint minima and
/// parallel/collinear cases; the cross-product solution covers an interior
/// minimum for nonparallel supporting lines.
fn closest_segments_for_distance(p1: P, q1: P, p2: P, q2: P) -> R<(P, P, f64)> {
    if [p1, q1, p2, q2].iter().any(|p| !finite_point(*p)) {
        return Err("線分の座標が有限ではありません。".into());
    }

    let frame1 = segment_frame(p1, q1)?;
    let frame2 = segment_frame(p2, q2)?;
    let mut best = None;

    // Every constrained minimum lies on one of the four parameter-box edges,
    // unless the unconstrained line-line minimum lies in the interior.
    let on_second_from_p1 = project_point_to_segment(p1, p2, q2, frame2)?;
    consider_segment_pair(&mut best, p1, on_second_from_p1)?;

    let on_second_from_q1 = project_point_to_segment(q1, p2, q2, frame2)?;
    consider_segment_pair(&mut best, q1, on_second_from_q1)?;

    let on_first_from_p2 = project_point_to_segment(p2, p1, q1, frame1)?;
    consider_segment_pair(&mut best, on_first_from_p2, p2)?;

    let on_first_from_q2 = project_point_to_segment(q2, p1, q1, frame1)?;
    consider_segment_pair(&mut best, on_first_from_q2, q2)?;

    if let (Some((u, length1)), Some((v, length2))) = (frame1, frame2) {
        let normal = robust_cross(u, v);
        let normal_scale = max_abs_component(normal);
        if normal_scale > 0. {
            let normal_unit = [
                normal[0] / normal_scale,
                normal[1] / normal_scale,
                normal[2] / normal_scale,
            ];
            let normal_squared = dot(normal_unit, normal_unit);
            let offset = sub(p1, p2);
            if !finite_point(offset) {
                return Err("線分間の相対位置が数値範囲を超えています。".into());
            }
            let offset_scale = max_abs_component(offset);
            let offset_unit = if offset_scale == 0. {
                [0.; 3]
            } else {
                [
                    offset[0] / offset_scale,
                    offset[1] / offset_scale,
                    offset[2] / offset_scale,
                ]
            };

            // Signed distances along the two unit directions. Scaling the
            // normal and offset separately keeps the cross-product ratio
            // useful for shallow angles and very small coordinate ranges.
            let alpha_coefficient = dot(robust_cross(v, offset_unit), normal_unit) / normal_squared;
            let beta_coefficient = dot(robust_cross(u, offset_unit), normal_unit) / normal_squared;
            let alpha = scaled_product_ratio(alpha_coefficient, offset_scale, normal_scale);
            let beta = scaled_product_ratio(beta_coefficient, offset_scale, normal_scale);

            if alpha.is_finite()
                && beta.is_finite()
                && (0. ..=length1).contains(&alpha)
                && (0. ..=length2).contains(&beta)
            {
                let s = alpha / length1;
                let t = beta / length2;
                consider_segment_pair(&mut best, lerp(p1, q1, s), lerp(p2, q2, t))?;
            }
        }
    }

    best.ok_or_else(|| "最近接点を数値範囲内で計算できません。".into())
}

/// A conservative broad phase for sampled self-intersection. Compare the gap
/// rather than expanding boxes by the tolerance in world coordinates: the
/// expansion can round away at large translations.
fn self_hit_bounds_within(a: (P, P), b: (P, P), tolerance: f64) -> bool {
    (0..3).all(|k| {
        let gap = a.0[k].max(b.0[k]) - a.1[k].min(b.1[k]);
        gap <= tolerance || (gap.is_finite() && gap - tolerance <= 4. * f64::EPSILON * gap.abs())
    })
}

/// Closest pair of points between two paths, with its distance.
fn closest_paths(pa: &[P], pb: &[P], stop: &dyn Fn() -> bool) -> R<(P, P, f64)> {
    if pa.len().saturating_mul(pb.len()) > 16_000_000 {
        return Err("曲線の点が多すぎます。点を間引いてから使ってください。".into());
    }
    let mut best = None;
    for wa in pa.windows(2) {
        cancelled(stop)?;
        for wb in pb.windows(2) {
            let candidate = closest_segments_for_distance(wa[0], wa[1], wb[0], wb[1])?;
            if best
                .as_ref()
                .is_none_or(|current: &(P, P, f64)| candidate.2 < current.2)
            {
                best = Some(candidate);
            }
        }
    }
    best.ok_or_else(|| "最近接点を計算できません。".into())
}

/// Points where two polylines come within `tol` of each other, as (point on `path`, segment
/// index of `path`). Sorted along `path`; hits that merge into one crossing are kept once.
fn curve_hits(path: &[P], other: &[P], tol: f64, stop: &dyn Fn() -> bool) -> R<Vec<(P, usize)>> {
    const MAX_HITS: usize = 4096;
    let mut hits: Vec<(P, usize)> = Vec::new();
    for (k, w) in path.windows(2).enumerate() {
        cancelled(stop)?;
        for v in other.windows(2) {
            let (p, q) = closest_segments(w[0], w[1], v[0], v[1]);
            if dist(p, q) <= tol {
                hits.push((p, k));
                if hits.len() > MAX_HITS {
                    return Err("交点が多すぎます。許容距離を小さくしてください。".into());
                }
            }
        }
    }
    hits.sort_by(|a, b| {
        a.1.cmp(&b.1)
            .then(dist(path[a.1], a.0).total_cmp(&dist(path[b.1], b.0)))
    });
    let mut kept: Vec<(P, usize)> = Vec::new();
    for hit in hits {
        if kept.last().is_none_or(|last| dist(last.0, hit.0) > tol) {
            kept.push(hit);
        }
    }
    Ok(kept)
}

/// Where a path crosses the plane `coordinate[axis] = position`: (point, segment index).
fn plane_hits(path: &[P], axis: usize, position: f64) -> Vec<(P, usize)> {
    let mut out = Vec::new();
    for (k, w) in path.windows(2).enumerate() {
        let fa = w[0][axis] - position;
        let fb = w[1][axis] - position;
        if (fa >= 0.) != (fb >= 0.) {
            let t = fa / (fa - fb);
            out.push((lerp(w[0], w[1], t.clamp(0., 1.)), k));
        }
    }
    out
}

/// Reconstruct an already classified crossing from the nearer endpoint.
/// Avoid subtracting a parameter rounded to one, and keep the normal
/// coordinate exactly on the input plane. This does not classify contacts.
fn curve_plane_crossing_point(a: P, b: P, axis: usize, position: f64) -> P {
    let da = (a[axis] - position).abs();
    let db = (b[axis] - position).abs();
    let span = da + db;
    let mut p = if da <= db {
        lerp(a, b, da / span)
    } else {
        lerp(b, a, db / span)
    };
    p[axis] = position;
    p
}

/// The point-only intersection component, unlike the splitting/contour
/// helper, must include on-plane vertices from either side exactly once.
/// A nonzero coplanar segment cannot be represented as isolated point events.
fn plane_point_events(
    path: &[P],
    signed_distance: impl Fn(P) -> f64,
    tolerance: f64,
    closed: bool,
    stop: &dyn Fn() -> bool,
) -> R<Vec<P>> {
    let distance = |p| -> R<f64> {
        let d = signed_distance(p);
        if !d.is_finite() {
            return Err("平面までの距離が無効です。".into());
        }
        Ok(if d.abs() <= tolerance { 0. } else { d })
    };
    let mut out = Vec::new();
    for (k, &p) in path.iter().enumerate() {
        cancelled(stop)?;
        let fa = distance(p)?;
        if fa == 0. && !(closed && k + 1 == path.len() && path.first() == Some(&p)) {
            out.push(p);
        }
        if let Some(&q) = path.get(k + 1) {
            let fb = distance(q)?;
            if fa == 0. && fb == 0. {
                return Err(
                    "曲線と平面の重複区間は未対応です。交点だけでは表現できません。".into(),
                );
            }
            if (fa < 0. && fb > 0.) || (fa > 0. && fb < 0.) {
                out.push(lerp(p, q, fa / (fa - fb)));
            }
        }
    }
    Ok(out)
}

/// Use the existing curve sampling and parameter evaluator; do not imply
/// certified root isolation for smooth curves or a native Plane value.
fn framed_plane_intersection(kind: K, a: &[&Value], stop: &dyn Fn() -> bool) -> R<Vec<Value>> {
    let c = curve_at(a, 0)?;
    let origin = point_at_arg(a, 1)?;
    let x0 = point_at_arg(a, 2)?;
    let y0 = point_at_arg(a, 3)?;
    if !finite_point(origin) || !finite_point(x0) || !finite_point(y0) {
        return Err("平面の原点または軸が無効です。".into());
    }
    let x = unit(x0).ok_or("平面の X 方向が無効です。")?;
    let y = unit(y0).ok_or("平面の Y 方向が無効です。")?;
    let normal = unit(cross(x, y)).ok_or("平面の軸が平行です。")?;
    let y = cross(normal, x);
    let path = dense_path(c, stop)?;
    let tolerance = crate::kernel_bridge::tol::ABS;
    let hits = plane_point_events(
        &path,
        |p| dot(sub(p, origin), normal),
        tolerance,
        c.closed,
        stop,
    )?;
    match kind {
        K::CurvePlaneFramePoints => hits.into_iter().map(point_value).collect(),
        K::CurvePlaneFrameUv => hits
            .into_iter()
            .map(|p| {
                let r = sub(p, origin);
                point_value([dot(r, x), dot(r, y), 0.])
            })
            .collect(),
        K::CurvePlaneFrameParams => {
            let g = crate::curve_nodes::geometry(c)?;
            hits.into_iter()
                .map(|p| {
                    cancelled(stop)?;
                    let t = g.closest_parameter(p, stop)?;
                    let q = g.point(t)?;
                    if !(0. ..=1.).contains(&t)
                        || dist(p, q) > tolerance * 10.
                        || dot(sub(q, origin), normal).abs() > tolerance * 10.
                    {
                        return Err("交点候補の曲線パラメータを許容差内で復元できません。".into());
                    }
                    Ok(Value::Number(t))
                })
                .collect()
        }
        _ => Err("不明な曲線・平面交差出力です。".into()),
    }
}
/// Discrete contacts along a sampled path. Crossing a segment interior or visiting
/// an on-plane vertex are distinct cases; the latter must not depend on which
/// half-space the neighboring segments occupy.
fn plane_contact_points(path: &[P], closed: bool, axis: usize, position: f64) -> Vec<P> {
    // dense_path represents a closed path by appending its starting point.
    let looped = closed && path.len() > 1 && path.first() == path.last();
    let count = path.len() - usize::from(looped);
    let mut out = Vec::new();
    for k in 0..count {
        let p = path[k];
        let next = path.get(k + 1);
        if p[axis] == position {
            let prev = if k > 0 {
                path.get(k - 1)
            } else if looped {
                path.get(count - 1)
            } else {
                None
            };
            // Don't emit samples inside a coincident interval. Its endpoints
            // are reported only where the sampled curve enters or leaves it.
            if prev.into_iter().chain(next).any(|q| q[axis] != position) {
                out.push(p);
            }
        } else if let Some(&q) = next
            && ((p[axis] < position && q[axis] > position)
                || (p[axis] > position && q[axis] < position))
        {
            out.push(curve_plane_crossing_point(p, q, axis, position));
        }
    }
    out
}

fn axis_of(a: &[&Value], k: usize) -> R<usize> {
    let v = num(a, k)?;
    if v == 0. || v == 1. || v == 2. {
        Ok(v as usize)
    } else {
        Err("平面の向きは 0（X）・1（Y）・2（Z）のどれかにしてください。".into())
    }
}

/// Winding test in XY: 0 outside, 1 on the curve, 2 inside.
fn locate_in_xy(path: &[P], p: P) -> u8 {
    let mut inside = false;
    for w in path.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (abx, aby) = (b[0] - a[0], b[1] - a[1]);
        let len2 = abx * abx + aby * aby;
        // A short but nonzero projected edge still has a closest point.
        // EPS is a length-scale cutoff, not a squared-length degeneracy test.
        let t = if len2 > 0. {
            (((p[0] - a[0]) * abx + (p[1] - a[1]) * aby) / len2).clamp(0., 1.)
        } else {
            0.
        };
        let (cx, cy) = (a[0] + abx * t, a[1] + aby * t);
        let near = ((p[0] - cx).powi(2) + (p[1] - cy).powi(2)).sqrt();
        if near <= 1e-9 * (1. + len2.sqrt()) {
            return 1;
        }
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) * abx / (b[1] - a[1]);
            if p[0] < x {
                inside = !inside;
            }
        }
    }
    if inside { 2 } else { 0 }
}

// ---------------------------------------------------------------- corner rounding

/// Rebuilds a polyline, replacing every corner by the points `corner` returns.
fn map_corners(v: &[P], closed: bool, corner: impl Fn(P, P, P) -> Vec<P>) -> Vec<P> {
    let count = v.len();
    let mut out = Vec::with_capacity(count * 2);
    for k in 0..count {
        let edge_vertex = !closed && (k == 0 || k + 1 == count);
        if edge_vertex {
            out.push(v[k]);
            continue;
        }
        let prev = v[(k + count - 1) % count];
        let next = v[(k + 1) % count];
        out.extend(corner(prev, v[k], next));
    }
    out
}

mod fillet;

fn chamfer_corner(a: P, b: P, c: P, distance: f64) -> Vec<P> {
    let (u, w) = (sub(a, b), sub(c, b));
    let (lu, lw) = (length(u), length(w));
    if lu <= EPS || lw <= EPS {
        return vec![b];
    }
    let (uu, ww) = (scale(u, 1. / lu), scale(w, 1. / lw));
    if dot(uu, ww) <= -1. + 1e-9 {
        return vec![b];
    }
    let t = distance.min(0.5 * lu.min(lw));
    vec![add(b, scale(uu, t)), add(b, scale(ww, t))]
}

// ---------------------------------------------------------------- catenary

/// Points of a hanging chain of the given length between two points (gravity -Z).
fn catenary(start: P, end: P, rope: f64, samples: usize) -> R<Vec<P>> {
    let (dx, dy, dz) = (end[0] - start[0], end[1] - start[1], end[2] - start[2]);
    let h = (dx * dx + dy * dy).sqrt();
    let chord = (h * h + dz * dz).sqrt();
    if h <= 1e-9 {
        return Err("2 点が真上と真下に並んでいます。水平方向にずらしてください。".into());
    }
    if rope <= chord * (1. + 1e-9) {
        return Err("ひもの長さを 2 点間の距離より長くしてください。".into());
    }
    let span = (rope * rope - dz * dz).sqrt();
    // Solve 2 a sinh(h / 2a) = span for a (the left side falls as a grows).
    let (mut lo, mut hi) = (h / 1400., h.max(rope) * 1e6);
    for _ in 0..200 {
        let a = 0.5 * (lo + hi);
        if 2. * a * (h / (2. * a)).sinh() > span {
            lo = a;
        } else {
            hi = a;
        }
    }
    let a = 0.5 * (lo + hi);
    let x0 = h / 2. - a * (dz / rope).atanh();
    let c = -a * (x0 / a).cosh();
    let dir = [dx / h, dy / h];
    Ok((0..=samples)
        .map(|k| {
            let x = h * k as f64 / samples as f64;
            let z = a * ((x - x0) / a).cosh() + c;
            [start[0] + dir[0] * x, start[1] + dir[1] * x, start[2] + z]
        })
        .collect())
}

// ---------------------------------------------------------------- surfaces

fn clamped_knots(count: usize, degree: usize) -> Vec<f64> {
    let mut k = vec![0.; degree + 1];
    let inner = count - degree - 1;
    for j in 1..=inner {
        k.push(j as f64 / (inner + 1) as f64);
    }
    k.extend(vec![1.; degree + 1]);
    k
}

/// A tensor-product surface from a grid (index = i * count_v + j) of control points.
fn grid_surface(
    points: Vec<P>,
    count_u: usize,
    count_v: usize,
    degree: usize,
    stop: &dyn Fn() -> bool,
) -> R<Value> {
    if count_u < 2 || count_v < 2 || count_u > MAX_GRID || count_v > MAX_GRID {
        return Err(format!("格子の点数は 2〜{MAX_GRID} にしてください。"));
    }
    if points.len() != count_u * count_v {
        return Err("点の数が格子の大きさと合いません。".into());
    }
    if points.iter().any(|p| !finite_point(*p)) {
        return Err("曲面の座標が大きすぎます。".into());
    }
    let pu = degree.min(count_u - 1).max(1);
    let pv = degree.min(count_v - 1).max(1);
    let weights = vec![1.; points.len()];
    let surface = NurbsSurface::new(
        count_u,
        count_v,
        pu,
        pv,
        clamped_knots(count_u, pu),
        clamped_knots(count_v, pv),
        points,
        weights,
    )?;
    Ok(Value::Surface(Arc::new(SurfaceValue::new(
        Surface::nurbs(surface),
        stop,
    )?)))
}

/// Crop one axis of a nonperiodic clamped NURBS. Insert each interior bound
/// until it has degree multiplicity, then extract the corresponding control
/// net and clamp its end knots. Only public kernel refinement/validation
/// APIs are used; the rational weights and native knot units are retained.
/// None means the existing grid approximation is needed due to kernel limits.
fn trim_nurbs_axis(
    source: &Surface,
    along_u: bool,
    range: [f64; 2],
    stop: &dyn Fn() -> bool,
) -> R<Option<Surface>> {
    cancelled(stop)?;
    if range == [0., 1.] {
        return Ok(Some(source.clone()));
    }
    let ExactSurface::Nurbs {
        nu,
        nv,
        pu,
        pv,
        ku,
        kv,
        ..
    } = source.exact_form()?
    else {
        return Ok(None);
    };
    let (n, degree, knots) = if along_u {
        (nu, pu, &ku)
    } else {
        (nv, pv, &kv)
    };
    let (first, last) = (knots[degree], knots[n]);
    let native = |t: f64| {
        if t == 1. {
            last
        } else {
            first + (last - first) * t
        }
    };
    let [lo, hi] = range.map(native);
    if hi - lo < 1e-9 || (range[0] > 0. && lo <= first) || (range[1] < 1. && hi >= last) {
        return Ok(None);
    }

    let mut insertions = [0; 2];
    for (index, t) in [lo, hi].into_iter().enumerate() {
        if t > first && t < last {
            insertions[index] = degree.saturating_sub(knots.iter().filter(|&&k| k == t).count());
        }
    }
    if n + insertions.iter().sum::<usize>() > MAX_GRID {
        return Ok(None);
    }
    let mut refined = source.clone();
    for (normalized, count) in range.into_iter().zip(insertions) {
        for _ in 0..count {
            cancelled(stop)?;
            refined = refined.insert_nurbs_knot(along_u, normalized, stop)?;
        }
    }

    let ExactSurface::Nurbs {
        nu,
        nv,
        pu,
        pv,
        ku,
        kv,
        points,
        weights,
    } = refined.exact_form()?
    else {
        return Err("切り出しに必要なNURBS格子がありません。".into());
    };
    let (n, knots) = if along_u { (nu, &ku) } else { (nv, &kv) };
    // An internal knot of multiplicity degree shares the control point
    // immediately before the first occurrence between its two pieces.
    let begin = if lo == first {
        0
    } else {
        knots.partition_point(|k| *k < lo) - 1
    };
    let end = if hi == last {
        n
    } else {
        knots.partition_point(|k| *k < hi)
    };
    let mut subset_knots = vec![lo; degree + 1];
    subset_knots.extend(knots.iter().copied().filter(|k| *k > lo && *k < hi));
    subset_knots.extend(std::iter::repeat_n(hi, degree + 1));
    if begin >= end || subset_knots.len() != end - begin + degree + 1 {
        return Err("切り出し区間のノットと制御点の対応を確認できません。".into());
    }
    let (u0, u1, v0, v1) = if along_u {
        (begin, end, 0, nv)
    } else {
        (0, nu, begin, end)
    };
    let mut subset_points = Vec::with_capacity((u1 - u0) * (v1 - v0));
    let mut subset_weights = Vec::with_capacity(subset_points.capacity());
    for i in u0..u1 {
        cancelled(stop)?;
        for j in v0..v1 {
            let index = i * nv + j;
            subset_points.push(points[index]);
            subset_weights.push(weights[index]);
        }
    }
    let (ku, kv) = if along_u {
        (subset_knots, kv)
    } else {
        (ku, subset_knots)
    };
    let surface = NurbsSurface::new(
        u1 - u0,
        v1 - v0,
        pu,
        pv,
        ku,
        kv,
        subset_points,
        subset_weights,
    )?;
    Ok(Some(Surface::nurbs(surface)))
}

/// Part of a surface between two UV ranges. Retain exact planar and supported
/// nonperiodic rational geometry, otherwise use the documented sampled path.
fn isotrim(
    s: &Surface,
    u: [f64; 2],
    v: [f64; 2],
    samples: usize,
    stop: &dyn Fn() -> bool,
) -> R<Value> {
    if u.into_iter().chain(v).any(|t| !(0. ..=1.).contains(&t))
        || u[1] - u[0] < 1e-6
        || v[1] - v[0] < 1e-6
    {
        return Err("終了は開始より大きくしてください（0〜1 の範囲）。".into());
    }
    if s.name() == "Plane" {
        let at = |a: f64, b: f64| s.evaluate(a, b).map(|x| x.point);
        let surface = NurbsSurface::bilinear(
            at(u[0], v[0])?,
            at(u[0], v[1])?,
            at(u[1], v[0])?,
            at(u[1], v[1])?,
        )?;
        return Ok(Value::Surface(Arc::new(SurfaceValue::new(
            Surface::nurbs(surface),
            stop,
        )?)));
    }
    if s.name() == "NURBS"
        && s.exact_form().is_ok()
        && let Some(us) = trim_nurbs_axis(s, true, u, stop)?
        && let Some(uvs) = trim_nurbs_axis(&us, false, v, stop)?
    {
        return Ok(Value::Surface(Arc::new(SurfaceValue::new(uvs, stop)?)));
    }
    let count = samples + 1;
    let mut points = Vec::with_capacity(count * count);
    for a in 0..count {
        cancelled(stop)?;
        let uu = u[0] + (u[1] - u[0]) * a as f64 / samples as f64;
        for b in 0..count {
            let vv = v[0] + (v[1] - v[0]) * b as f64 / samples as f64;
            points.push(s.evaluate(uu.clamp(0., 1.), vv.clamp(0., 1.))?.point);
        }
    }
    grid_surface(points, count, count, 1, stop)
}

/// Reverses a path when its far end is closer to `want` than its start.
fn oriented(mut path: Vec<P>, want: P) -> Vec<P> {
    if let (Some(&f), Some(&l)) = (path.first(), path.last())
        && dist(l, want) < dist(f, want)
    {
        path.reverse();
    }
    path
}

/// The largest endpoint gap for the named bottom/top/left/right sides.
fn coons_gap(paths: &[Vec<P>; 4], reversed: usize) -> f64 {
    let [bottom, top, left, right]: [[P; 2]; 4] = std::array::from_fn(|i| {
        let path = &paths[i];
        let ends = [path[0], path[path.len() - 1]];
        if reversed & (1 << i) == 0 {
            ends
        } else {
            [ends[1], ends[0]]
        }
    });
    [
        dist(left[0], bottom[0]),
        dist(right[0], bottom[1]),
        dist(top[0], left[1]),
        dist(right[1], top[1]),
    ]
    .into_iter()
    .fold(0., f64::max)
}

fn coons_surface(
    a: &[&Value],
    samples: usize,
    tolerance: f64,
    stop: &dyn Fn() -> bool,
) -> R<Value> {
    let bottom = dense_path(curve_at(a, 0)?, stop)?;
    let top = dense_path(curve_at(a, 1)?, stop)?;
    let left = dense_path(curve_at(a, 2)?, stop)?;
    let right = dense_path(curve_at(a, 3)?, stop)?;
    let (p00, p10) = (bottom[0], bottom[bottom.len() - 1]);
    let left = oriented(left, p00);
    let right = oriented(right, p10);
    let p01 = left[left.len() - 1];
    let top = oriented(top, p01);
    let mut paths = [bottom, top, left, right];
    let mut gap = coons_gap(&paths, 0);
    if gap > tolerance {
        // Preserve the original orientation whenever it works. Otherwise try
        // just the 15 remaining orientations, including a reversed bottom.
        let mut mask = 0;
        for candidate in 1..16 {
            let candidate_gap = coons_gap(&paths, candidate);
            if candidate_gap < gap {
                (mask, gap) = (candidate, candidate_gap);
            }
        }
        if gap > tolerance {
            return Err(
                "4 本の曲線の端がつながっていません。端を合わせるか、許容差を大きくしてください。"
                    .into(),
            );
        }
        for (i, path) in paths.iter_mut().enumerate() {
            if mask & (1 << i) != 0 {
                path.reverse();
            }
        }
    }
    let [bottom, top, left, right] = paths;
    let (p00, p10) = (bottom[0], bottom[bottom.len() - 1]);
    let (p01, p11) = (left[left.len() - 1], top[top.len() - 1]);
    let count = samples + 1;
    let (cb, ct) = (sample_even(&bottom, count), sample_even(&top, count));
    let (cl, cr) = (sample_even(&left, count), sample_even(&right, count));
    let mut points = Vec::with_capacity(count * count);
    for ii in 0..count {
        let u = ii as f64 / samples as f64;
        for jj in 0..count {
            cancelled(stop)?;
            let v = jj as f64 / samples as f64;
            let mut p = [0.; 3];
            for k in 0..3 {
                let ruled_v = (1. - v) * cb[ii][k] + v * ct[ii][k];
                let ruled_u = (1. - u) * cl[jj][k] + u * cr[jj][k];
                let bilinear = (1. - u) * (1. - v) * p00[k]
                    + u * (1. - v) * p10[k]
                    + (1. - u) * v * p01[k]
                    + u * v * p11[k];
                p[k] = ruled_v + ruled_u - bilinear;
            }
            points.push(p);
        }
    }
    grid_surface(points, count, count, 1, stop)
}

/// Nearest normalized UV; use native knot cells when present.
fn closest_uv(s: &Surface, target: P, stop: &dyn Fn() -> bool) -> R<(f64, f64)> {
    cancelled(stop)?;
    if let Some([u, v]) = s.closest_plane_uv(target)? {
        return Ok((u, v));
    }
    if let Some([u, v]) = s.closest_nurbs_uv_cancellable(target, stop)? {
        return Ok((u, v));
    }
    // Invert the existing analytic closest point instead of running a second
    // approximate minimizer. Its deterministic tie policy is retained.
    let q = crate::surface_nodes::checked_closest_point(s, target, stop)?;
    let rho = q[0].hypot(q[1]);
    let angle = |y: f64, x: f64| {
        if x == 0. && y == 0. {
            return 0.;
        }
        let t = y.atan2(x).rem_euclid(TAU) / TAU;
        // rem_euclid can round a tiny negative angle to the upper seam.
        if t == 1. { 0. } else { t }
    };
    let u = angle(q[1], q[0]);
    let v = match s.exact_form()? {
        crate::surface_kernel::ExactSurface::Frustum { h, .. } => (q[2] / h).clamp(0., 1.),
        crate::surface_kernel::ExactSurface::Sphere { .. } => {
            (q[2].atan2(rho) / PI + 0.5).clamp(0., 1.)
        }
        crate::surface_kernel::ExactSurface::Torus { major, .. } => angle(q[2], rho - major),
        _ => return Err("この曲面の最近点UVを復元できません。".into()),
    };
    // Catch a nonrepresentable kernel projection or inverse rather than
    // silently returning an unrelated UV. Use a relative geometric residual.
    let p = s.evaluate(u, v)?.point;
    let error = crate::curve_geometry::norm(std::array::from_fn(|i| p[i] - q[i]));
    let scale = p.into_iter().chain(q).map(f64::abs).fold(0., f64::max);
    if !error.is_finite() || error > scale * 1e-10 {
        return Err("最近点と復元したUVが一致しません。座標や寸法を確認してください。".into());
    }
    Ok((u, v))
}

// ---------------------------------------------------------------- item nodes

fn bounded_count(value: f64, min: usize, max: usize) -> R<usize> {
    if !(min as f64..=max as f64).contains(&value) || value.fract() != 0. {
        return Err(format!("分割数は{min}〜{max}の整数にしてください。"));
    }
    Ok(value as usize)
}

fn nonnegative_length(value: f64) -> R<f64> {
    if value.is_finite() && value >= 0. {
        Ok(value)
    } else {
        Err("長さは有限の0以上の値にしてください。".into())
    }
}

// Use the existing arc-length inverse and oriented interval, not the preview
// polyline, when a curve has exact geometry.
fn arc_piece(
    gm: &CurveGeometry,
    table: &crate::curve_geometry::LengthTable,
    start: f64,
    end: f64,
    stop: &dyn Fn() -> bool,
) -> R<Value> {
    arc_piece_segments(gm, table, start, end, 32, stop)
}

fn arc_piece_segments(
    gm: &CurveGeometry,
    table: &crate::curve_geometry::LengthTable,
    start: f64,
    end: f64,
    segments: usize,
    stop: &dyn Fn() -> bool,
) -> R<Value> {
    let lo = table.parameter(gm, start, stop)?;
    let hi = table.parameter(gm, end, stop)?;
    if lo >= hi {
        return Err("切り出し区間の精度を確認できません。".into());
    }
    geometry_curve(gm.subcurve(lo, hi)?, segments, stop)
}

fn dash_ranges(
    total: f64,
    dash: f64,
    gap: f64,
    offset: f64,
    stop: &dyn Fn() -> bool,
) -> R<Vec<[f64; 2]>> {
    let period = dash + gap;
    if !total.is_finite() || total <= 0. || !period.is_finite() || period <= 0. {
        return Err("曲線長または破線の周期が無効です。".into());
    }
    if total / period > MAX_PIECES as f64 {
        return Err("破線の数が多すぎます。線の長さを大きくしてください。".into());
    }
    let shift = offset % period;
    let mut ranges = Vec::new();
    for k in 0..=MAX_PIECES + 1 {
        cancelled(stop)?;
        let begin = (k as f64).mul_add(period, -shift);
        if begin >= total {
            return Ok(ranges);
        }
        let (lo, hi) = (begin.max(0.), (begin + dash).min(total));
        if hi > lo {
            if ranges.len() == MAX_PIECES {
                return Err("破線の数が多すぎます。".into());
            }
            ranges.push([lo, hi]);
        }
    }
    Err("破線の分割が上限に達しました。".into())
}

pub fn run_item(kind: K, a: &[&Value], stop: &dyn Fn() -> bool) -> R<Vec<Value>> {
    cancelled(stop)?;
    match kind {
        K::CurveSegmentLengths => {
            let path = open_path(curve_at(a, 0)?)?;
            Ok(path
                .windows(2)
                .map(|w| Value::Number(dist(w[0], w[1])))
                .collect())
        }
        K::CurvePlanarCheck => {
            let tolerance = num(a, 1)?;
            let points = fit_points(curve_at(a, 0)?, stop)?;
            if points.len() <= 3 {
                return flag(true);
            }
            let fit = principal_axes(&points)?;
            let normal = fit.axes[2];
            let worst = points
                .iter()
                .map(|p| dot(sub(*p, fit.center), normal).abs())
                .fold(0., f64::max);
            flag(worst <= tolerance)
        }
        K::CurveKinks => {
            let c = curve_at(a, 0)?;
            let threshold = num(a, 1)?.to_radians();
            let v = vertices(c)?;
            let count = v.len();
            let mut out = Vec::new();
            for k in 0..count {
                if !c.closed && (k == 0 || k + 1 == count) {
                    continue;
                }
                let into = sub(v[k], v[(k + count - 1) % count]);
                let outof = sub(v[(k + 1) % count], v[k]);
                let (Some(x), Some(y)) = (unit(into), unit(outof)) else {
                    continue;
                };
                if dot(x, y).clamp(-1., 1.).acos() > threshold {
                    out.push(point_value(v[k])?);
                }
            }
            Ok(out)
        }
        K::PointInCurve => {
            let c = curve_at(a, 0)?;
            if !c.closed {
                return Err("閉じた曲線を接続してください。".into());
            }
            let point = point_at_arg(a, 1)?;
            let mode = if a.len() > 2 { num(a, 2)? } else { 0. };
            if mode == 0. {
                let path = dense_path(c, stop)?;
                return number(f64::from(locate_in_xy(&path, point)));
            }
            if mode != 1. && mode != 2. {
                return Err("判定モードは 0・1・2 のいずれかにしてください。".into());
            }
            let tolerance = if a.len() > 3 { num(a, 3)? } else { 0.001 };
            number(f64::from(planar_containment::locate(
                c,
                point,
                tolerance,
                mode == 2.,
                stop,
            )?))
        }
        K::CurveDistance | K::CurveNearestPoints => {
            let pa = distance_path(curve_at(a, 0)?, stop)?;
            let pb = distance_path(curve_at(a, 1)?, stop)?;
            let (x, y, d) = closest_paths(&pa, &pb, stop)?;
            if kind == K::CurveDistance {
                number(d)
            } else {
                Ok(vec![point_value(x)?, point_value(y)?])
            }
        }
        K::CurveSelfIntersection => {
            let tolerance = num(a, 1)?;
            let path = dense_path(curve_at(a, 0)?, stop)?;
            let closed = curve_at(a, 0)?.closed;
            let segments = path.len() - 1;
            if segments > MAX_POINTS {
                return Err("曲線の点が多すぎます。点を間引いてから使ってください。".into());
            }
            // A fixed world-unit merge floor hides distinct crossings on small
            // geometry. Merge according to the user's tolerance instead.
            let merge = 2. * tolerance;
            let bounds: Vec<(P, P)> = path
                .windows(2)
                .map(|w| {
                    (
                        std::array::from_fn(|k| w[0][k].min(w[1][k])),
                        std::array::from_fn(|k| w[0][k].max(w[1][k])),
                    )
                })
                .collect();
            let mut found: Vec<P> = Vec::new();
            for s in 0..segments {
                cancelled(stop)?;
                for t in s + 2..segments {
                    if t % 256 == 0 {
                        cancelled(stop)?;
                    }
                    if (closed && s == 0 && t == segments - 1)
                        || !self_hit_bounds_within(bounds[s], bounds[t], tolerance)
                    {
                        continue;
                    }
                    let (x, y) = closest_segments(path[s], path[s + 1], path[t], path[t + 1]);
                    if dist(x, y) <= tolerance {
                        let mid = lerp(x, y, 0.5);
                        if found.iter().all(|f| dist(*f, mid) > merge) {
                            found.push(mid);
                            if found.len() >= 1024 {
                                return Err("交点が多すぎます。許容差を小さくしてください。".into());
                            }
                        }
                    }
                }
            }
            found.into_iter().map(point_value).collect()
        }
        K::CurveCircleCenter | K::CurveCircleRadius => {
            let points = fit_points(curve_at(a, 0)?, stop)?;
            let (center, _, radius) = fit_circle(&points)?;
            if kind == K::CurveCircleCenter {
                Ok(vec![point_value(center)?])
            } else {
                number(radius)
            }
        }
        K::CurveDivideDistance => {
            let step = num(a, 1)?;
            let path = dense_path(curve_at(a, 0)?, stop)?;
            let mut out = vec![path[0]];
            let mut current = path[0];
            let mut start = path[0];
            let mut s = 0usize;
            while s + 1 < path.len() {
                cancelled(stop)?;
                let b = path[s + 1];
                let dv = sub(b, start);
                let w = sub(start, current);
                let qa = dot(dv, dv);
                let qb = 2. * dot(dv, w);
                let qc = dot(w, w) - step * step;
                let disc = qb * qb - 4. * qa * qc;
                // qa is squared length, not a distance. A nonzero short edge
                // can hold the next chord crossing just as a long one can.
                if qa > 0. && qc <= 0. && disc >= 0. && dist(b, current) >= step - 1e-12 {
                    let t = ((-qb + disc.sqrt()) / (2. * qa)).clamp(0., 1.);
                    current = add(start, scale(dv, t));
                    start = current;
                    out.push(current);
                    if out.len() > MAX_POINTS {
                        return Err("点が多すぎます。距離を大きくしてください。".into());
                    }
                } else {
                    s += 1;
                    start = path.get(s).copied().unwrap_or(b);
                }
            }
            out.into_iter().map(point_value).collect()
        }
        K::CurveDashPattern => {
            let dash = nonnegative_length(num(a, 1)?)?;
            let gap = nonnegative_length(num(a, 2)?)?;
            let offset = nonnegative_length(num(a, 3)?)?;
            if dash == 0. {
                return Err("線の長さは0より大きくしてください。".into());
            }
            let c = curve_at(a, 0)?;
            if let Some(gm) = &c.geometry {
                let table = gm.length_table(stop)?;
                let ranges = dash_ranges(table.total(), dash, gap, offset, stop)?;
                return ranges
                    .into_iter()
                    .map(|[lo, hi]| arc_piece(gm, &table, lo, hi, stop))
                    .collect();
            }
            let path = dense_path(c, stop)?;
            let cum = cumulative(&path);
            let total = cum.last().copied().unwrap_or(0.);
            dash_ranges(total, dash, gap, offset, stop)?
                .into_iter()
                .filter(|[lo, hi]| hi - lo > 1e-9)
                .map(|[lo, hi]| poly_value(sub_path(&path, &cum, lo, hi), false))
                .collect()
        }
        K::CurveContour => {
            let axis = axis_of(a, 1)?;
            let (start, distance) = (num(a, 2)?, num(a, 3)?);
            let c = curve_at(a, 0)?;
            // Use the same exact-repeat, short-edge-preserving path as
            // Curve–Plane so closed seams and short edges reach the contact
            // classifier with the closure invariant it expects.
            let path = curve_plane_sample_path(c, stop)?;
            let lo = path.iter().map(|p| p[axis]).fold(f64::INFINITY, f64::min);
            let hi = path
                .iter()
                .map(|p| p[axis])
                .fold(f64::NEG_INFINITY, f64::max);
            let first = ((lo - start) / distance).ceil();
            let last = ((hi - start) / distance).floor();
            if last - first > 1024. {
                return Err("断面の数が多すぎます。間隔を大きくしてください。".into());
            }
            let mut out = Vec::new();
            let mut k = first;
            while k <= last {
                cancelled(stop)?;
                // Classify on-plane vertices once, exactly like Curve–Plane
                // intersection. A tangent contact below the plane used to emit
                // the same vertex twice, while a contact above emitted none.
                for p in plane_contact_points(&path, c.closed, axis, start + k * distance) {
                    out.push(point_value(p)?);
                }
                k += 1.;
            }
            Ok(out)
        }
        K::CurvePlaneIntersect => {
            let axis = axis_of(a, 1)?;
            let c = curve_at(a, 0)?;
            let path = curve_plane_sample_path(c, stop)?;
            plane_contact_points(&path, c.closed, axis, num(a, 2)?)
                .into_iter()
                .map(point_value)
                .collect()
        }
        K::CurvePlaneFramePoints | K::CurvePlaneFrameParams | K::CurvePlaneFrameUv => {
            framed_plane_intersection(kind, a, stop)
        }
        K::CurveSplitByCurve => {
            let c = curve_at(a, 0)?;
            let other = curve_at(a, 1)?;
            let tol = num(a, 2)?.max(0.);
            let path = dense_path(c, stop)?;
            let crossing = dense_path(other, stop)?;
            let hits = curve_hits(&path, &crossing, tol, stop)?;
            if hits.is_empty() {
                return Ok(a.first().map(|v| (*v).clone()).into_iter().collect());
            }
            let mut pieces: Vec<Vec<P>> = Vec::new();
            let mut current = vec![path[0]];
            let mut next_hit = 0usize;
            for k in 0..path.len() - 1 {
                while let Some((p, seg)) = hits.get(next_hit)
                    && *seg == k
                {
                    current.push(*p);
                    pieces.push(std::mem::replace(&mut current, vec![*p]));
                    next_hit += 1;
                }
                current.push(path[k + 1]);
            }
            pieces.push(current);
            if c.closed && pieces.len() > 1 {
                let head = pieces.remove(0);
                if let Some(last) = pieces.last_mut() {
                    last.extend(head.into_iter().skip(1));
                }
            }
            let mut out = Vec::new();
            for piece in pieces {
                if piece.len() >= 2 && piece.windows(2).any(|w| dist(w[0], w[1]) > 1e-9) {
                    out.push(poly_value(piece, false)?);
                }
            }
            Ok(out)
        }
        K::CurveSplitByPlane => {
            // Preserve main's axis -> position -> curve input evaluation order,
            // so the first invalid input reports the same error as before.
            // The open branch keeps the exact-sample splitter; the closed path
            // below keeps its existing bindings and behavior.
            let (split_axis, split_position, open_curve) =
                (axis_of(a, 1)?, num(a, 2)?, curve_at(a, 0)?);
            if !open_curve.closed {
                return split_open_plane(a, open_curve, split_axis, split_position, stop);
            }
            let axis = axis_of(a, 1)?;
            let position = num(a, 2)?;
            let c = curve_at(a, 0)?;
            if c.closed {
                return closed_split::run(a, c, axis, position, stop);
            }
            let path = dense_path(c, stop)?;
            let hits = plane_hits(&path, axis, position);
            if hits.is_empty() {
                return Ok(a.first().map(|v| (*v).clone()).into_iter().collect());
            }
            let mut pieces: Vec<Vec<P>> = Vec::new();
            let mut current = vec![path[0]];
            let mut next_hit = 0usize;
            for k in 0..path.len() - 1 {
                if let Some((p, seg)) = hits.get(next_hit)
                    && *seg == k
                {
                    current.push(*p);
                    pieces.push(std::mem::replace(&mut current, vec![*p]));
                    next_hit += 1;
                }
                current.push(path[k + 1]);
            }
            pieces.push(current);
            if pieces.len() > 1 {
                let head = pieces.remove(0);
                if let Some(last) = pieces.last_mut() {
                    last.extend(head.into_iter().skip(1));
                }
            }
            let mut out = Vec::new();
            for piece in pieces {
                if piece.len() >= 2 && piece.windows(2).any(|w| dist(w[0], w[1]) > 1e-9) {
                    out.push(poly_value(piece, false)?);
                }
            }
            Ok(out)
        }
        K::CurveTrimEnds => {
            let cut_start = nonnegative_length(num(a, 1)?)?;
            let cut_end = nonnegative_length(num(a, 2)?)?;
            let c = curve_at(a, 0)?;
            if let Some(gm) = &c.geometry {
                let table = gm.length_table(stop)?;
                let total = table.total();
                if total <= 0. || cut_start + cut_end >= total {
                    return Err("切り詰める長さが曲線の長さ以上です。".into());
                }
                if cut_start == 0. && cut_end == 0. {
                    return Ok(vec![Value::clone(a[0])]);
                }
                // Degree-one knot breaks already contain every corner. Do not
                // add artificial display vertices to a piecewise linear trim.
                let segments = if gm.as_nurbs().is_some_and(|n| n.degree() == 1) {
                    1
                } else {
                    32
                };
                return Ok(vec![arc_piece_segments(
                    gm,
                    &table,
                    cut_start,
                    total - cut_end,
                    segments,
                    stop,
                )?]);
            }
            let path = dense_path(c, stop)?;
            let cum = cumulative(&path);
            let total = cum.last().copied().unwrap_or(0.);
            if cut_start + cut_end >= total - 1e-9 {
                return Err("切り詰める長さが曲線の長さ以上です。小さくしてください。".into());
            }
            Ok(vec![poly_value(
                sub_path(&path, &cum, cut_start, total - cut_end),
                false,
            )?])
        }
        K::CurveExtend => {
            let c = curve_at(a, 0)?;
            if c.closed {
                return Err("閉じた曲線は延長できません。開いた曲線を接続してください。".into());
            }
            let (ext_start, ext_end) = (num(a, 1)?, num(a, 2)?);
            if ext_start < 0. || ext_end < 0. {
                return Err("負の延長長には未対応です。曲線の切り詰めを使ってください。".into());
            }
            if ext_start == 0. && ext_end == 0. {
                return Ok(vec![Value::clone(a[0])]);
            }
            Ok(vec![extend_curve_line(c, ext_start, ext_end, stop)?])
        }
        K::PolylineFillet => fillet::run(a, stop),
        K::PolylineChamfer => {
            let c = curve_at(a, 0)?;
            let distance = num(a, 1)?;
            let v = vertices(c)?;
            let out = map_corners(&v, c.closed, |p, q, r| chamfer_corner(p, q, r, distance));
            Ok(vec![poly_value(out, c.closed)?])
        }
        K::CurveSeam => {
            let c = curve_at(a, 0)?;
            if !c.closed {
                return Err("閉じた曲線を接続してください。".into());
            }
            let position = num(a, 1)?;
            // Both ends of the normalized range denote the original seam.
            // A no-op must not replace an exact curve with its sampled polyline.
            if position == 0. || position == 1. {
                return Ok(vec![Value::clone(a[0])]);
            }
            let path = dense_path(c, stop)?;
            let cum = cumulative(&path);
            let total = cum.last().copied().unwrap_or(0.);
            let at = position * total;
            let mut out = vec![point_on(&path, &cum, at)];
            let last = path.len() - 1;
            for k in 1..last {
                if cum[k] > at + 1e-9 {
                    out.push(path[k]);
                }
            }
            for k in 0..last {
                if cum[k] < at - 1e-9 {
                    out.push(path[k]);
                }
            }
            Ok(vec![poly_value(out, true)?])
        }
        K::CurveToPolyline => {
            let c = curve_at(a, 0)?;
            let segments = bounded_count(num(a, 1)?, if c.closed { 3 } else { 2 }, 1024)?;
            if let Some(gm) = &c.geometry {
                let table = gm.length_table(stop)?;
                let total = table.total();
                if total <= 0. {
                    return Err("長さゼロの曲線を分割できません。".into());
                }
                let count = if c.closed { segments } else { segments + 1 };
                let points = (0..count)
                    .map(|k| {
                        cancelled(stop)?;
                        let distance = total * (k as f64 / segments as f64);
                        gm.point(table.parameter(gm, distance, stop)?)
                    })
                    .collect::<R<Vec<P>>>()?;
                return Ok(vec![poly_value(points, c.closed)?]);
            }
            let path = dense_path(c, stop)?;
            let mut out = sample_even(&path, segments + 1);
            if c.closed {
                out.pop();
            }
            Ok(vec![poly_value(out, c.closed)?])
        }
        K::PolylineCollapse => {
            let c = curve_at(a, 0)?;
            let min_length = num(a, 1)?;
            let v = vertices(c)?;
            let mut out: Vec<P> = vec![v[0]];
            for (k, p) in v.iter().enumerate().skip(1) {
                let Some(&last) = out.last() else { break };
                if dist(last, *p) < min_length {
                    let is_end = !c.closed && k + 1 == v.len();
                    let pinned = !c.closed && out.len() == 1;
                    if pinned {
                        // If both remaining vertices are pinned, preserve the final
                        // edge even when its length is below the requested minimum.
                        if is_end {
                            out.push(*p);
                        }
                        continue;
                    }
                    let merged = if is_end { *p } else { lerp(last, *p, 0.5) };
                    if let Some(slot) = out.last_mut() {
                        *slot = merged;
                    }
                } else {
                    out.push(*p);
                }
            }
            if c.closed
                && out.len() > 3
                && let (Some(&f), Some(&l)) = (out.first(), out.last())
                && dist(f, l) < min_length
            {
                out.pop();
                if let Some(slot) = out.first_mut() {
                    *slot = lerp(f, l, 0.5);
                }
            }
            Ok(vec![poly_value(out, c.closed)?])
        }
        K::PolylineSmooth => {
            let c = curve_at(a, 0)?;
            let iterations = num(a, 1)? as usize;
            let strength = num(a, 2)?;
            let mut v = vertices(c)?;
            let count = v.len();
            for _ in 0..iterations {
                cancelled(stop)?;
                let old = v.clone();
                for k in 0..count {
                    if !c.closed && (k == 0 || k + 1 == count) {
                        continue;
                    }
                    let mean = lerp(old[(k + count - 1) % count], old[(k + 1) % count], 0.5);
                    v[k] = lerp(old[k], mean, strength);
                }
            }
            Ok(vec![poly_value(v, c.closed)?])
        }
        K::CurveTween => {
            let (ca, cb) = (curve_at(a, 0)?, curve_at(a, 1)?);
            if ca.closed != cb.closed {
                return Err("両方とも開いた曲線、または両方とも閉じた曲線にしてください。".into());
            }
            let factor = num(a, 2)?;
            let samples = num(a, 3)? as usize;
            if factor == 0. || factor == 1. {
                // A blend endpoint is the original curve, not a sampled approximation.
                return Ok(vec![(*a[usize::from(factor == 1.)]).clone()]);
            }
            let (pa, pb) = (dense_path(ca, stop)?, dense_path(cb, stop)?);
            let (sa, sb) = (sample_even(&pa, samples + 1), sample_even(&pb, samples + 1));
            let mut out: Vec<P> = sa
                .iter()
                .zip(&sb)
                .map(|(x, y)| lerp(*x, *y, factor))
                .collect();
            if ca.closed {
                out.pop();
            }
            Ok(vec![poly_value(out, ca.closed)?])
        }
        K::CurveFilletAtParameter => compat::fillet(a, stop),
        K::CurveExtremeInDirection => compat::extreme(a, stop),
        K::CurveSideInPlane => compat::side(a, stop),
        K::CurveProjectToPlane => compat::project(a, stop),
        K::CurveSplitAtCurve => compat::split(a, stop),
        K::CurveCatenary => {
            let (start, end) = (point_at_arg(a, 0)?, point_at_arg(a, 1)?);
            let points = catenary(start, end, num(a, 2)?, num(a, 3)? as usize)?;
            Ok(vec![poly_value(points, false)?])
        }
        K::RectangleTwoPoint => {
            let (p, q) = (point_at_arg(a, 0)?, point_at_arg(a, 1)?);
            if (p[0] - q[0]).abs() <= EPS || (p[1] - q[1]).abs() <= EPS {
                return Err("2 点の X と Y をどちらも違う値にしてください。".into());
            }
            let z = p[2];
            Ok(vec![poly_value(
                vec![
                    [p[0], p[1], z],
                    [q[0], p[1], z],
                    [q[0], q[1], z],
                    [p[0], q[1], z],
                ],
                true,
            )?])
        }
        K::PolygonByEdge => {
            let sides = num(a, 0)? as usize;
            let edge = num(a, 1)?;
            let radius = edge / (2. * (PI / sides as f64).sin());
            let points = (0..sides)
                .map(|k| {
                    let t = TAU * k as f64 / sides as f64;
                    [radius * t.cos(), radius * t.sin(), 0.]
                })
                .collect();
            Ok(vec![poly_value(points, true)?])
        }
        K::ArcStartEndTangent => {
            let (start, end, tangent) = (
                point_at_arg(a, 0)?,
                point_at_arg(a, 1)?,
                point_at_arg(a, 2)?,
            );
            let t = unit(tangent).ok_or("接線の向きが 0 です。")?;
            let d = sub(end, start);
            let along = dot(d, t);
            let across = sub(d, scale(t, along));
            let dn = length(across);
            let size = length(d);
            if size <= EPS || dn <= 1e-9 * size {
                return Err("接線の向きが終点の方向と一直線です。円弧は作れません。".into());
            }
            let normal = scale(across, 1. / dn);
            let rho = size * size / (2. * dn);
            let center = add(start, scale(normal, rho));
            let ex = scale(normal, -1.);
            let v1 = sub(end, center);
            let sweep = dot(v1, t).atan2(dot(v1, ex)).rem_euclid(TAU);
            if sweep <= 1e-9 {
                return Err("円弧の角度が 0 です。".into());
            }
            let gm = CurveGeometry::arc(center, scale(ex, rho), scale(t, rho), 0., sweep)?;
            Ok(vec![geometry_curve(gm, 96, stop)?])
        }
        K::SurfaceSum => {
            let samples = num(a, 2)? as usize;
            let pa = sample_even(&dense_path(curve_at(a, 0)?, stop)?, samples + 1);
            let pb = sample_even(&dense_path(curve_at(a, 1)?, stop)?, samples + 1);
            let origin = pb[0];
            let mut points = Vec::with_capacity(pa.len() * pb.len());
            for x in &pa {
                for y in &pb {
                    points.push(add(*x, sub(*y, origin)));
                }
            }
            Ok(vec![grid_surface(points, pa.len(), pb.len(), 1, stop)?])
        }
        K::SurfaceEdge => {
            let samples = num(a, 4)? as usize;
            Ok(vec![coons_surface(a, samples, num(a, 5)?, stop)?])
        }
        K::SurfaceIsotrim => {
            let s = surface_at(a, 0)?;
            let (u, v) = ([num(a, 1)?, num(a, 2)?], [num(a, 3)?, num(a, 4)?]);
            let samples = bounded_count(num(a, 5)?, 2, MAX_GRID - 1)?;
            if u == [0., 1.] && v == [0., 1.] {
                return Ok(vec![Value::clone(a[0])]);
            }
            Ok(vec![isotrim(s, u, v, samples, stop)?])
        }
        K::SurfaceTiles => {
            let s = surface_at(a, 0)?;
            let tu = bounded_count(num(a, 1)?, 1, 8)?;
            let tv = bounded_count(num(a, 2)?, 1, 8)?;
            let samples = bounded_count(num(a, 3)?, 2, MAX_GRID - 1)?;
            if tu == 1 && tv == 1 {
                return Ok(vec![Value::clone(a[0])]);
            }
            let mut out = Vec::with_capacity(tu * tv);
            for x in 0..tu {
                for y in 0..tv {
                    cancelled(stop)?;
                    let u = [x as f64 / tu as f64, (x + 1) as f64 / tu as f64];
                    let v = [y as f64 / tv as f64, (y + 1) as f64 / tv as f64];
                    out.push(isotrim(s, u, v, samples, stop)?);
                }
            }
            Ok(out)
        }
        K::SurfaceClosestUv => {
            let surface = surface_at(a, 0)?;
            let target = point_at_arg(a, 1)?;
            // Match the closest-point kernel's input contract before entering
            // the analytic UV fallback, which can otherwise accept NaN or
            // out-of-range coordinates without finding a valid candidate.
            if !finite_point(target) {
                return Err("点の座標が無効です。".into());
            }
            let (u, v) = closest_uv(surface, target, stop)?;
            Ok(vec![Value::Number(u), Value::Number(v)])
        }
        K::SurfacePlanarCheck => {
            let s = surface_at(a, 0)?;
            let tolerance = num(a, 1)?;
            if s.name() == "Plane" {
                return flag(true);
            }
            let mut points = Vec::with_capacity(81);
            for x in 0..9 {
                for y in 0..9 {
                    cancelled(stop)?;
                    points.push(s.evaluate(x as f64 / 8., y as f64 / 8.)?.point);
                }
            }
            let fit = principal_axes(&points)?;
            let worst = points
                .iter()
                .map(|p| dot(sub(*p, fit.center), fit.axes[2]).abs())
                .fold(0., f64::max);
            flag(worst <= tolerance)
        }
        K::ExtrudeToPoint => {
            let c = curve_at(a, 0)?;
            let apex = point_at_arg(a, 1)?;
            let mut path = dense_path(c, stop)?;
            if c.closed {
                path.pop();
            }
            if path.len() < 2 || path.len() > 1024 {
                return Err("曲線の点は 2〜1024 個にしてください。".into());
            }
            let count = path.len();
            let edges = if c.closed { count } else { count - 1 };
            let mut mesh = Mesh {
                vertices: path,
                triangles: Vec::with_capacity(edges),
            };
            mesh.vertices.push(apex);
            for k in 0..edges {
                mesh.triangles
                    .push([k as u32, ((k + 1) % count) as u32, count as u32]);
            }
            as_mesh(mesh, stop)
        }
        _ => Err("このノードは未対応です。".into()),
    }
}

// ---------------------------------------------------------------- list nodes

/// Evaluates one branch of a list node. `lists[k]` is the branch of input `k`.
pub fn run_list(kind: K, lists: &[&[Value]], stop: &dyn Fn() -> bool) -> R<Vec<Value>> {
    cancelled(stop)?;
    let list: &[Value] = lists.first().copied().unwrap_or(&[]);
    match kind {
        K::CurveTweenThrough => compat::tween(lists, stop),
        K::BoundarySurfaces => compat::boundary(list, stop),
        K::CurveFitLine => {
            let points = points_of(list)?;
            let fit = principal_axes(&points)?;
            let axis = fit.axes[0];
            let spread = points.iter().map(|p| dot(sub(*p, fit.center), axis));
            let lo = spread.clone().fold(f64::INFINITY, f64::min);
            let hi = spread.fold(f64::NEG_INFINITY, f64::max);
            if hi - lo <= 1e-9 {
                return Err("点がほぼ 1 か所に集まっていて、直線を決められません。".into());
            }
            let ends = vec![
                add(fit.center, scale(axis, lo)),
                add(fit.center, scale(axis, hi)),
            ];
            Ok(vec![poly_value(ends, false)?])
        }
        K::CurveFitCircle => {
            let (center, normal, radius) = fit_circle(&points_of(list)?)?;
            let gm = CurveGeometry::circle(center, normal, radius)?;
            Ok(vec![geometry_curve(gm, 96, stop)?])
        }
        K::SurfaceFromGrid => {
            let points = points_of(list)?;
            let count_u = setting(lists, 1)? as usize;
            let degree = setting(lists, 2)? as usize;
            if count_u < 2 || points.len() % count_u != 0 {
                return Err(
                    "点の数が「U 方向の点数」の倍数になっていません。格子の大きさを確認してください。"
                        .into(),
                );
            }
            let count_v = points.len() / count_u;
            Ok(vec![grid_surface(points, count_u, count_v, degree, stop)?])
        }
        _ => Err("このノードは未対応です。".into()),
    }
}

#[cfg(test)]
mod shallow_segment_tests {
    use super::*;

    #[test]
    fn shallow_straight_crossing_is_seen_by_distance_nearest_and_self_intersection() {
        let l = 2_f64.powi(20);
        let h = 2_f64.powi(-5);
        let a = [0., 0., 0.];
        let b = [l, 0., 0.];
        let c = [0., -h, 0.];
        let d = [l, h, 0.];
        let mid = [l / 2., 0., 0.];
        let curve = |points: Vec<P>| {
            Value::Curve(Arc::new(Curve {
                points,
                closed: false,
                geometry: None,
            }))
        };
        let v = [curve(vec![a, b]), curve(vec![c, d])];
        let values = v.iter().collect::<Vec<_>>();
        let distance = run_item(K::CurveDistance, &values, &|| false).unwrap();
        assert!(distance[0].number().unwrap() < 1e-8);
        let nearest = run_item(K::CurveNearestPoints, &values, &|| false).unwrap();
        assert_eq!(nearest.len(), 2);
        assert!(
            nearest
                .iter()
                .all(|v| matches!(v, Value::Point(p) if dist(*p, mid) < 1e-8))
        );
        let open = curve(vec![a, b, c, d]);
        let hits = run_item(
            K::CurveSelfIntersection,
            &[&open, &Value::Number(h / 4.)],
            &|| false,
        )
        .unwrap();
        assert!(matches!(&hits[..], [Value::Point(p)] if dist(*p, mid) < 1e-8));
    }

    #[test]
    fn shallow_segments_keep_skew_separation_and_exact_parallel_controls() {
        let l = 2_f64.powi(20);
        let h = 2_f64.powi(-5);
        // Off-axis with a true Z gap: both planar projections cross in the middle.
        let a = [0., 0., 0.];
        let b = [l, l, 0.];
        let c = [0., -h, 0.25];
        let d = [l, l + h, 0.25];
        for (x, y) in [closest_segments(a, b, c, d), closest_segments(b, a, d, c)] {
            assert!(dist(x, [l / 2., l / 2., 0.]) < 1e-8);
            assert!(dist(y, [l / 2., l / 2., 0.25]) < 1e-8);
        }
        // The infinite lines intersect outside both finite intervals.
        let (x, y) = closest_segments(a, [l, 0., 0.], [0., h, 0.], [l, 2. * h, 0.]);
        assert_eq!((x, y), (a, [0., h, 0.]));
        let (x, y) = closest_segments(a, b, [0., 1., 0.], [l, l + 1., 0.]);
        assert!((dist(x, y) - 0.5_f64.sqrt()).abs() < 1e-12);
        let (x, y) = closest_segments(a, a, [1., -1., 0.], [1., 1., 0.]);
        assert_eq!((x, y), (a, [1., 0., 0.]));
    }
}

#[cfg(test)]
mod self_intersection_scale_tests {
    use super::*;

    fn hits(points: Vec<P>, tolerance: f64) -> Vec<Value> {
        let curve = Value::Curve(Arc::new(Curve {
            points,
            closed: false,
            geometry: None,
        }));
        run_item(
            K::CurveSelfIntersection,
            &[&curve, &Value::Number(tolerance)],
            &|| false,
        )
        .unwrap()
    }

    #[test]
    fn separate_small_crossings_do_not_merge_at_fixed_world_tolerance() {
        let h = 1e-8;
        let separation = 5e-7;
        let mut points = Vec::new();
        for x in [0., separation] {
            points.extend([
                [x - h, -h, 0.],
                [x + h, h, 0.],
                [x - h, h, 0.],
                [x + h, -h, 0.],
            ]);
        }
        let result = hits(points, 1e-10);
        assert_eq!(result.len(), 2);
        for (hit, x) in result.iter().zip([0., separation]) {
            assert!(matches!(hit, Value::Point(p) if dist(*p, [x, 0., 0.]) < 1e-12));
        }
    }

    #[test]
    fn broad_phase_keeps_contacts_and_refuses_separated_boxes() {
        let o = 2_f64.powi(28);
        let gap = 2_f64.powi(-20);
        let a = ([o, o, o], [o + 1., o + 1., o]);
        let b = ([o, o, o + gap], [o + 1., o + 1., o + gap]);
        assert!(self_hit_bounds_within(a, a, 0.));
        assert!(self_hit_bounds_within(a, b, gap));
        assert!(self_hit_bounds_within(b, a, gap));
        assert!(!self_hit_bounds_within(a, b, gap / 2.));
        let result = hits(
            vec![
                [o, o, o],
                [o + 2., o + 2., o],
                [o, o + 2., o],
                [o + 2., o, o],
            ],
            gap,
        );
        assert!(matches!(&result[..], [Value::Point(p)] if *p == [o + 1., o + 1., o]));
    }
}
