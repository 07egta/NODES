//! Standard-style components for Params (typed inputs, sliders, toggles), Display
//! (helper curves for preview) and Mesh (analysis, small primitives, edits).
//! SPDX-License-Identifier: MIT OR Apache-2.0
//! Every node uses only the existing value types. There is no colour or text value
//! yet, so colour swatches, panels with text and text tags are not part of this file.
//! Display helpers are ordinary polyline curves; results are independent
//! implementations and are not claimed to match Grasshopper (see docs/GH_COVERAGE.md).
use crate::engine::{as_mesh, cancelled, cross, dot, num, shape, sub};
use crate::model::{
    Curve, DataType, MAX_ITEMS, MAX_TRIANGLES, Mesh, NodeKind as K, NodeSpec, Value, g, i, n,
};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::f64::consts::{PI, TAU};
use std::sync::Arc;

mod decimation;

const BIG: f64 = 1e12;
const EPS: f64 = 1e-12;
/// Largest triangle count for analyses that build an edge table.
const MAX_FACES: usize = 65_536;
/// Largest value of a point coordinate that is passed on.
const COORD_LIMIT: f64 = 1e9;
/// Key of the press counter of a `ManualTrigger` (edited by the node's button).
pub const TRIGGER_PRESS_KEY: &str = "press";
/// Largest press count. Keeps repeated presses finite and bounded.
pub const TRIGGER_MAX_PRESSES: f64 = 1_000_000.;
/// Shortest timer interval in seconds. Shorter intervals are refused, so a
/// timer can never be asked to fire faster than this floor.
pub const TIMER_MIN_INTERVAL: f64 = 0.1;
/// Largest number of ticks a timer reports. Downstream loops stop here.
pub const TIMER_MAX_TICKS: f64 = 10_000.;
const TIMER_MAX_ELAPSED: f64 = 1e9;
const TIMER_MAX_INTERVAL: f64 = 1e6;
/// Pilot hole table for M2 to M6: (nominal size, tap drill mm, heat-set insert hole mm).
/// Tap drill values are the usual ISO metric tap drill sizes; insert holes follow the
/// common insert-maker pilot values (M2 3.0 to 3.2 range, taken as 3.2). Check on real prints.
const SCREW_HOLES: [(f64, f64, f64); 5] = [
    (2., 1.6, 3.2),
    (3., 2.5, 4.0),
    (4., 3.3, 5.6),
    (5., 4.2, 6.4),
    (6., 5.0, 8.0),
];

const KINDS: &[K] = &[
    K::ParamInteger,
    K::ParamToggle,
    K::ParamRangeSlider,
    K::ParamMdSlider,
    K::ParamBoolean,
    K::ManualTrigger,
    K::Timer,
    K::Invert,
    K::ParamMesh,
    K::ParamCurve,
    K::ParamPoint,
    K::ParamNumberPanel,
    K::ParamVector,
    K::ParamSurface,
    K::ParamBrep,
    K::ParamSolid,
    K::ParamGeometry,
    K::ParamValueList,
    K::DisplayDots,
    K::DisplayPlaneFrame,
    K::DisplayLinearDimension,
    K::DisplayAngleArc,
    K::DisplayMeshNormals,
    K::DisplayGrid,
    K::DisplaySwitch,
    K::MeshVertexNormals,
    K::MeshFaceBoundaries,
    K::MeshEdgeLengths,
    K::MeshEdgeAngles,
    K::MeshSharpEdges,
    K::MeshVertexValence,
    K::MeshAngleDefect,
    K::MeshVolumeCentroid,
    K::MeshTriangleFrom3,
    K::MeshQuadFrom4,
    K::MeshFacetDome,
    K::MeshFaceRange,
    K::MeshDecimate,
    K::MeshRayHits,
    K::MeshRayFirst,
    K::MeshRayHit,
    K::BrepPlaneSectionApprox,
    K::MeshInclusion,
    K::MeshPlaneSection,
    K::MeshEvalPoint,
    K::MeshFaceSlope,
    K::MeshSupportColumns,
    K::ScrewHoleDiameter,
];

pub fn is_kind(kind: K) -> bool {
    KINDS.contains(&kind)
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

pub fn spec(kind: K) -> Option<&'static NodeSpec> {
    match kind {
        K::ParamInteger => node_spec!(
            "整数",
            "数値",
            "整数を渡す入力部品です。手で入れる値は整数だけですが、配線でつないだ小数は整数に変換し、0.5 の境界はゼロから遠い方へ丸めます。個数や段数などの指定に使います。",
            "integer param slider whole number 整数 パラメータ 入力",
            DataType::Number,
            // Same signed Int32 range as the cast in run_item.
            [i("value", "値", 0., i32::MIN as f64, i32::MAX as f64)]
        ),
        K::ParamToggle => node_spec!(
            "オン・オフ切替",
            "数値",
            "オン (1) かオフ (0) を渡すスイッチ。機能の有効・無効の切り替えなど、真偽を選びたいときに使います。",
            "boolean toggle switch on off true false 真偽 切替 スイッチ トグル",
            DataType::Number,
            [i("on", "オン (1) / オフ (0)", 0., 0., 1.)]
        ),
        K::ParamRangeSlider => node_spec!(
            "範囲つきスライダー",
            "数値",
            "つまみの位置 (0〜1) を指定範囲の値に変えます。最小と最大を逆にすると向きも逆になります。整数モードは範囲内の整数だけを返し、整数がなければエラーになります。",
            "number slider range min max bounds integer スライダー 範囲 最小 最大",
            DataType::Number,
            [
                n("t", "つまみの位置 (0〜1)", 0.5, 0., 1., 0.01),
                n("min", "最小", 0., -BIG, BIG, 1.),
                n("max", "最大", 10., -BIG, BIG, 1.),
                i("integer", "整数にする (1)", 0., 0., 1.)
            ]
        ),
        K::ParamMdSlider => node_spec!(
            "2D スライダー",
            "数値",
            "横 (0〜1) と縦 (0〜1) の 2 つの位置を、幅と高さの長方形の中の点 (X, Y, 0) に変えて渡します。平面上で位置を決めたいときに使います。",
            "md slider 2d slider point xy pad 2次元 スライダー 点",
            DataType::Point,
            [
                n("x", "横の位置 (0〜1)", 0.5, 0., 1., 0.01),
                n("y", "縦の位置 (0〜1)", 0.5, 0., 1., 0.01),
                n("width", "幅", 10., -BIG, BIG, 1.),
                n("height", "高さ", 10., -BIG, BIG, 1.)
            ]
        ),
        K::ParamBoolean => node_spec!(
            "真偽値に変換",
            "数値",
            "0 以外の数値を 1、0 を 0 に変えて渡します。数値を「はい / いいえ」の形にそろえたいときに使います。",
            "boolean param convert true false nonzero 真偽 変換 論理",
            DataType::Number,
            [n("value", "値", 1., -BIG, BIG, 1.)]
        ),
        K::ManualTrigger => node_spec!(
            "手動トリガー",
            "数値",
            "「押す」ボタンを押すたびに回数を 1 増やし、その回数を渡します。押したときだけ後ろの計算が更新されます。「通す」を 0 にすると 0 を渡して止めます。回数の上限は 1,000,000 回です。",
            "trigger button press pulse counter manual 手動 トリガー ボタン 押す 回数",
            DataType::Number,
            [
                i(TRIGGER_PRESS_KEY, "押した回数", 0., 0., TRIGGER_MAX_PRESSES),
                i("pass", "通す (1) / 止める (0)", 1., 0., 1.)
            ]
        ),
        K::Timer => node_spec!(
            "タイマー",
            "数値",
            "経過秒と間隔秒から、間隔が何回ぶん過ぎたかを数えて渡します。実時計は使わず、経過秒は入力で受け取ります。「動作」を 0 にすると 0 回のまま止まります。小数の区切り（0.3 秒 ÷ 0.1 秒など）も数えます。間隔は 0.1 秒以上、回数は最大 10,000 回です。",
            "timer interval tick clock stop elapsed delay タイマー 間隔 時計 停止 経過",
            DataType::Number,
            [
                n("elapsed", "経過秒", 0., 0., TIMER_MAX_ELAPSED, 0.1),
                n(
                    "interval",
                    "間隔 (秒, 0.1 以上)",
                    1.,
                    TIMER_MIN_INTERVAL,
                    TIMER_MAX_INTERVAL,
                    0.1
                ),
                i("run", "動作 (1) / 停止 (0)", 0., 0., 1.)
            ]
        ),
        K::ScrewHoleDiameter => node_spec!(
            "ねじ穴の下穴径",
            "数値",
            "M2〜M6 の呼び径から、種類 0 はねじを切るときの下穴径、種類 1 はヘリサート（埋め込みナット）用の穴径を mm で渡します。ISO の下穴径と、インサート各社の目安穴径（M3 は 4.0 など）による一般的な値です。製品ごとの推奨値を優先し、必ず実機で確かめてください。",
            "screw hole tap drill pilot heat set insert helicoil thread ねじ 下穴 ヘリサート 埋め込み ナット 穴 寸法 M3",
            DataType::Number,
            [
                i("size", "呼び径 M (2〜6, 整数)", 3., 2., 6.),
                i("kind", "種類 (0 下穴 / 1 ヘリサート)", 0., 0., 1.)
            ]
        ),
        K::Invert => node_spec!(
            "反転",
            "数値",
            "0 を 1 に、0 以外を 0 に変えて渡します。オン・オフの反対を作るときや、条件を逆にしたいときに使います。",
            "invert not negate boolean toggle 反転 否定 真偽 論理",
            DataType::Number,
            [n("value", "値", 0., -BIG, BIG, 1.)]
        ),
        K::ParamMesh => node_spec!(
            "メッシュ入力",
            "データ",
            "メッシュだけを受けて、そのまま渡します。ほかの種類の形を間違ってつないだときにエラーで気づけます。",
            "mesh param passthrough parameter container メッシュ パラメータ 入力",
            DataType::Mesh,
            [g("mesh", "メッシュ", DataType::Mesh)]
        ),
        K::ParamCurve => node_spec!(
            "曲線入力",
            "データ",
            "曲線だけを受けて、そのまま渡します。ほかの種類の形を間違ってつないだときにエラーで気づけます。",
            "curve param passthrough parameter container 曲線 パラメータ 入力",
            DataType::Curve,
            [g("curve", "曲線", DataType::Curve)]
        ),
        K::ParamPoint => node_spec!(
            "点入力",
            "データ",
            "点だけを受けて、そのまま渡します。ほかの種類の形を間違ってつないだときにエラーで気づけます。",
            "point param passthrough parameter container 点 パラメータ 入力",
            DataType::Point,
            [g("point", "点", DataType::Point)]
        ),
        K::ParamNumberPanel => node_spec!(
            "数値の一覧",
            "数値",
            "最大 8 個の数値をまとめて書き、先頭から「個数」ぶんをリストにして渡します。個数 0 は空のリストになります。短い数値リストを手で入れたいときに使います。",
            "panel number list values constant 数値 一覧 リスト パネル",
            DataType::Number,
            [
                i("count", "個数", 3., 0., 8.),
                n("v1", "値 1", 1., -BIG, BIG, 1.),
                n("v2", "値 2", 2., -BIG, BIG, 1.),
                n("v3", "値 3", 3., -BIG, BIG, 1.),
                n("v4", "値 4", 0., -BIG, BIG, 1.),
                n("v5", "値 5", 0., -BIG, BIG, 1.),
                n("v6", "値 6", 0., -BIG, BIG, 1.),
                n("v7", "値 7", 0., -BIG, BIG, 1.),
                n("v8", "値 8", 0., -BIG, BIG, 1.)
            ]
        ),
        K::ParamVector => node_spec!(
            "ベクトル入力",
            "データ",
            "方向と長さを XYZ の 3 成分として受け取り、そのまま渡します。現在は点と共通の値型を使います。ゼロベクトルも渡せます。",
            "vector param direction xyz ベクトル パラメータ 入力",
            DataType::Point,
            [g("vector", "ベクトル (XYZ)", DataType::Point)]
        ),
        K::ParamSurface => node_spec!(
            "曲面入力",
            "データ",
            "数学曲面をそのまま渡します。曲面の種類や制御点、パラメータを変えず、メッシュには変換しません。",
            "surface param nurbs passthrough 曲面 パラメータ 入力",
            DataType::Surface,
            [g("surface", "数学曲面", DataType::Surface)]
        ),
        K::ParamBrep => node_spec!(
            "厳密 B-rep 入力",
            "データ",
            "厳密 B-rep の面や立体をそのまま渡します。メッシュには変換せず、元の位相と幾何を保持します。",
            "brep param exact solid sheet 厳密 立体 パラメータ 入力",
            DataType::Brep,
            [g("brep", "厳密 B-rep", DataType::Brep)]
        ),
        K::ParamSolid => node_spec!(
            "B-rep 立体入力",
            "データ",
            "既存の B-rep 立体型をそのまま渡します。厳密 B-rep 入力とは別の値型です。",
            "solid param legacy brep 立体 パラメータ 入力",
            DataType::Solid,
            [g("solid", "B-rep 立体", DataType::Solid)]
        ),
        K::ParamGeometry => node_spec!(
            "形状入力",
            "データ",
            "点、曲線、メッシュ、数学曲面、B-rep、SubD ケージを元の値型のまま渡します。数値や G コードは受け取りません。",
            "geometry param generic passthrough 形状 パラメータ 入力",
            DataType::DisplayGeometry,
            [g("geometry", "形状", DataType::DisplayGeometry)]
        ),
        K::ParamValueList => node_spec!(
            "数値の選択リスト",
            "数値",
            "最大 8 個の候補から番号で 1 個を選びます。番号は 0 始まりで、候補数の範囲外や小数はエラーです。候補と番号は作品に保存されます。",
            "value list selection dropdown numeric enum 選択 リスト 候補 入力",
            DataType::Number,
            [
                i("count", "候補数", 3., 1., 8.),
                i("index", "番号 (0 始まり)", 0., 0., 7.),
                n("v1", "候補 0", 1., -BIG, BIG, 1.),
                n("v2", "候補 1", 2., -BIG, BIG, 1.),
                n("v3", "候補 2", 3., -BIG, BIG, 1.),
                n("v4", "候補 3", 0., -BIG, BIG, 1.),
                n("v5", "候補 4", 0., -BIG, BIG, 1.),
                n("v6", "候補 5", 0., -BIG, BIG, 1.),
                n("v7", "候補 6", 0., -BIG, BIG, 1.),
                n("v8", "候補 7", 0., -BIG, BIG, 1.)
            ]
        ),
        K::DisplayDots => node_spec!(
            "点の十字印",
            "曲線",
            "点の位置に、3 方向 (X・Y・Z) の短い線を十字に描きます。点の場所を目で見て確かめるための表示用の線です。",
            "dot display point marker cross symbol 点 十字 印 表示",
            DataType::Curve,
            [
                g("point", "点", DataType::Point),
                n("size", "印の大きさ", 0.5, 0.001, BIG, 0.1)
            ]
        ),
        K::DisplayPlaneFrame => node_spec!(
            "平面の枠",
            "曲線",
            "原点と法線 (XYZ) で決まる平面を、正方形の枠と法線の線で描きます。向きの確認用の表示です。",
            "plane display frame normal preview 平面 枠 法線 表示",
            DataType::Curve,
            [
                g("origin", "原点", DataType::Point),
                g("normal", "法線 (XYZ)", DataType::Point),
                n("size", "大きさ", 5., 0.001, BIG, 0.5)
            ]
        ),
        K::DisplayLinearDimension => node_spec!(
            "寸法線",
            "曲線",
            "2 点の間の長さを示す寸法線を、補助線・寸法線・両端の矢じりの線で描きます。文字は付きません。ずらす距離で線を横へ離します。",
            "linear dimension measure annotation 寸法 寸法線 距離 表示",
            DataType::Curve,
            [
                g("a", "点 A", DataType::Point),
                g("b", "点 B", DataType::Point),
                n("offset", "ずらす距離", 1., -BIG, BIG, 0.1)
            ]
        ),
        K::DisplayAngleArc => node_spec!(
            "角度の弧",
            "曲線",
            "中心から 2 つの点の方向がつくる角度を、半径の弧で描きます。短い方の角度を示します。文字は付きません。",
            "angular dimension angle arc annotation 角度 弧 寸法 表示",
            DataType::Curve,
            [
                g("center", "中心", DataType::Point),
                g("from", "始点側の点", DataType::Point),
                g("to", "終点側の点", DataType::Point),
                n("radius", "半径", 1., 0.001, BIG, 0.1)
            ]
        ),
        K::DisplayMeshNormals => node_spec!(
            "頂点の法線の針",
            "曲線",
            "メッシュの頂点ごとに、法線の向きへ伸びる短い線を描きます。面の向きがそろっているかを見るための表示です。頂点は 16384 個までです。",
            "vector display mesh normals needles 法線 針 頂点 表示",
            DataType::Curve,
            [
                g("mesh", "メッシュ", DataType::Mesh),
                n("length", "針の長さ", 0.5, 0.001, BIG, 0.1)
            ]
        ),
        K::DisplayGrid => node_spec!(
            "格子の表示",
            "曲線",
            "XY 平面に、等間隔の格子の線を描きます。大きさの目安として置く表示用の線です。",
            "grid display floor reference lines 格子 グリッド 床 表示",
            DataType::Curve,
            [
                n("x", "原点 X", 0., -BIG, BIG, 1.),
                n("y", "原点 Y", 0., -BIG, BIG, 1.),
                n("z", "原点 Z", 0., -BIG, BIG, 1.),
                i("count_x", "横のマス数", 10., 1., 64.),
                i("count_y", "縦のマス数", 10., 1., 64.),
                n("step", "間隔", 1., 0.001, BIG, 0.1)
            ]
        ),
        K::DisplaySwitch => node_spec!(
            "条件で表示",
            "曲線",
            "「表示」が 1 のときだけ形をそのまま渡し、0 のときは何も渡しません。プレビューや後ろの処理を、スイッチ 1 つで切り替えるのに使います。",
            "hide show preview toggle display switch 表示 非表示 切替 プレビュー",
            DataType::Geometry,
            [
                g("geometry", "形状", DataType::Geometry),
                i("show", "表示 (1) / 非表示 (0)", 1., 0., 1.)
            ]
        ),
        K::MeshVertexNormals => node_spec!(
            "頂点の法線",
            "立体",
            "メッシュの頂点ごとの向き (法線) を、長さ 1 のベクトル (XYZ の点) のリストで渡します。まわりの面の面積で重みを付けた平均です。どの面にも使われていない頂点は (0, 0, 0)。頂点は 16384 個までです。",
            "vertex normals mesh normal 頂点 法線 メッシュ",
            DataType::Point,
            [g("mesh", "メッシュ", DataType::Mesh)]
        ),
        K::MeshFaceBoundaries => node_spec!(
            "面の輪郭",
            "立体",
            "メッシュの三角形 1 枚ずつの輪郭を、閉じた曲線として面の順に並べて渡します。面は 16384 枚までです。",
            "face boundaries outline mesh edges loops 面 輪郭 境界 メッシュ",
            DataType::Curve,
            [g("mesh", "メッシュ", DataType::Mesh)]
        ),
        K::MeshEdgeLengths => node_spec!(
            "辺の長さ",
            "立体",
            "メッシュの辺 1 本ずつの長さのリスト。共有する辺は 1 本と数え、頂点番号の小さい順に並べます。三角形は 65536 枚まで、辺は 16384 本までです。",
            "edge lengths mesh measure 辺 長さ メッシュ",
            DataType::Number,
            [g("mesh", "メッシュ", DataType::Mesh)]
        ),
        K::MeshEdgeAngles => node_spec!(
            "辺の折れ角",
            "立体",
            "ちょうど 2 枚の面がつながる辺ごとに、2 枚の面の向きの差を度で渡します。0 度は平ら、90 度は直角に折れた辺です。面の向きがそろったメッシュ向けです。",
            "edge angle dihedral fold crease mesh 折れ角 二面角 辺 角度",
            DataType::Number,
            [g("mesh", "メッシュ", DataType::Mesh)]
        ),
        K::MeshSharpEdges => node_spec!(
            "鋭い辺",
            "立体",
            "折れ角が「しきい値」より大きい辺だけを、2 点の線にして渡します。角ばった境目を見つけるのに使います。",
            "sharp edges crease feature angle threshold mesh 鋭い 辺 しきい値 折れ線",
            DataType::Curve,
            [
                g("mesh", "メッシュ", DataType::Mesh),
                n("angle", "しきい値 (度)", 30., 0., 180., 1.)
            ]
        ),
        K::MeshVertexValence => node_spec!(
            "頂点の次数",
            "立体",
            "頂点ごとに、辺でつながっている頂点の数を頂点の順に並べて渡します。三角形が規則正しい並びかを調べるのに使います。",
            "vertex valence degree neighbours mesh 次数 頂点 隣接",
            DataType::Number,
            [g("mesh", "メッシュ", DataType::Mesh)]
        ),
        K::MeshAngleDefect => node_spec!(
            "頂点の角度の不足",
            "立体",
            "頂点ごとに、まわりの角の合計が平らな場合 (内側は 360 度、縁は 180 度) からどれだけ足りないかをラジアンで渡します。尖った所ほど大きく、離散的なガウス曲率に当たります。非多様体や重複面はエラーです。",
            "angle defect gaussian curvature discrete mesh vertex 角度 不足 曲率 頂点",
            DataType::Number,
            [g("mesh", "メッシュ", DataType::Mesh)]
        ),
        K::MeshVolumeCentroid => node_spec!(
            "体積の重心",
            "立体",
            "閉じたメッシュの、中身の重心を点で渡します。開いた辺、ばらばらの面の向き、非多様体、ほぼ 0 の体積はエラーです。",
            "volume centroid center of mass mesh solid 重心 体積 メッシュ",
            DataType::Point,
            [g("mesh", "メッシュ", DataType::Mesh)]
        ),
        K::MeshTriangleFrom3 => node_spec!(
            "三角形メッシュ",
            "立体",
            "3 つの点から、三角形 1 枚のメッシュを作ります。3 点が一直線に並ぶとエラーです。",
            "mesh triangle three points face 三角形 メッシュ 3点",
            DataType::Mesh,
            [
                g("a", "点 A", DataType::Point),
                g("b", "点 B", DataType::Point),
                g("c", "点 C", DataType::Point)
            ]
        ),
        K::MeshQuadFrom4 => node_spec!(
            "四角形メッシュ",
            "立体",
            "4 つの点から、四角形のメッシュ (三角形 2 枚) を作ります。点は A, B, C, D の順にぐるりと並べます。",
            "mesh quad four points face 四角形 メッシュ 4点",
            DataType::Mesh,
            [
                g("a", "点 A", DataType::Point),
                g("b", "点 B", DataType::Point),
                g("c", "点 C", DataType::Point),
                g("d", "点 D", DataType::Point)
            ]
        ),
        K::MeshFacetDome => node_spec!(
            "面を山形にする",
            "立体",
            "三角形ごとに中心を法線の向きへ「高さ」だけ持ち上げて、3 枚の三角形に分けた山形にします。マイナスの高さでへこみます。面は 16384 枚までです。",
            "facet dome pyramid mesh extrude faces 山形 ピラミッド 面 突起",
            DataType::Mesh,
            [
                g("mesh", "メッシュ", DataType::Mesh),
                n("height", "高さ", 0.5, -BIG, BIG, 0.1)
            ]
        ),
        K::MeshFaceRange => node_spec!(
            "面の範囲を取り出す",
            "立体",
            "面の番号が「開始番号」から「枚数」ぶんの面だけを取り出して、新しいメッシュにします。使わない頂点は取り除きます。",
            "extract faces range sub mesh select 面 範囲 取り出す 部分 メッシュ",
            DataType::Mesh,
            [
                g("mesh", "メッシュ", DataType::Mesh),
                i("start", "開始番号", 0., 0., 1000000.),
                i("count", "枚数", 1., 1., 1000000.)
            ]
        ),
        K::MeshDecimate => node_spec!(
            "メッシュの簡略化",
            "立体",
            "目標面数を正の整数にすると、境界を固定し、位相と法線の向きを確認しながら QEM で面を減らします。許容誤差は元形状との双方向サンプル距離の上限（0 は無制限）です。目標面数 0 は従来の格子方式です。",
            "reduce decimate simplify mesh QEM target triangles vertex clustering 簡略化 間引き 面を減らす",
            DataType::Mesh,
            [
                g("mesh", "メッシュ", DataType::Mesh),
                n("cell", "格子の大きさ（従来方式）", 1., 0.001, BIG, 0.1),
                i(
                    "target",
                    "目標面数（0 は従来方式）",
                    0.,
                    0.,
                    MAX_TRIANGLES as f64
                ),
                n("max_error", "許容誤差（0 は無制限）", 0., 0., BIG, 0.01)
            ]
        ),
        K::MeshRayHits => node_spec!(
            "メッシュと光線の交点",
            "立体",
            "始点から方向 (XYZ) へ伸ばした光線が、メッシュの面と交わる点を、近い順に並べて渡します。始点の交点は含み、始点より後ろは数えません。交点は 16384 個までです。",
            "mesh ray intersection raycast line hit 光線 交点 メッシュ 交差",
            DataType::Point,
            [
                g("mesh", "メッシュ", DataType::Mesh),
                g("origin", "始点", DataType::Point),
                g("direction", "方向 (XYZ)", DataType::Point)
            ]
        ),
        K::MeshRayFirst => node_spec!(
            "メッシュと光線の最初の交点",
            "立体",
            "半直線の始点から最も近い交点を1つ返します。交差なしは空です。三角面と同一平面内の光線は未分類です。全交点は従来のノードを使ってください。",
            "mesh ray meshray first intersection raycast 光線 最初 交点",
            DataType::Point,
            [
                g("mesh", "メッシュ", DataType::Mesh),
                g("origin", "始点", DataType::Point),
                g("direction", "方向 (XYZ)", DataType::Point)
            ]
        ),
        K::MeshRayHit => node_spec!(
            "メッシュと光線の交差判定",
            "立体",
            "半直線の三角面交点があれば 1、なければ 0。無効な入力はエラーです。同一平面内の光線の重複は未分類です。",
            "mesh ray meshray hit boolean raycast 光線 交差 判定",
            DataType::Number,
            [
                g("mesh", "メッシュ", DataType::Mesh),
                g("origin", "始点", DataType::Point),
                g("direction", "方向 (XYZ)", DataType::Point)
            ]
        ),
        K::BrepPlaneSectionApprox => node_spec!(
            "B-rep と平面の近似断面",
            "立体",
            "B-rep の表示メッシュを任意平面（原点と法線）で切った近似断面の折れ線です。厳密曲線、接触点、面の重複は未対応で、表示頂点と平面が許容差内で接触する場合はエラーを返します。",
            "brep plane section sec approximate B-rep 平面 断面 交線 近似",
            DataType::Curve,
            [
                g("brep", "B-rep", DataType::Brep),
                g("origin", "平面の原点", DataType::Point),
                g("normal", "平面の法線 (XYZ)", DataType::Point)
            ]
        ),
        K::MeshInclusion => node_spec!(
            "点がメッシュの内側か",
            "立体",
            "点が閉じたメッシュの内側なら 1、外側なら 0。3 方向に光線を飛ばして交わる回数の偶奇で、多数決します。閉じたメッシュ向けです。",
            "point in mesh inclusion inside outside containment 内側 外側 包含 メッシュ",
            DataType::Number,
            [
                g("mesh", "メッシュ", DataType::Mesh),
                g("point", "点", DataType::Point)
            ]
        ),
        K::MeshPlaneSection => node_spec!(
            "メッシュと平面の断面線",
            "立体",
            "メッシュを平面 (原点と法線 (XYZ)) で切った断面の線を、つながった折れ線にして渡します。閉じた断面は閉じた曲線になります。交わらないときは何も出ません。",
            "mesh plane section slice intersection contour 断面 スライス 交線 メッシュ 平面",
            DataType::Curve,
            [
                g("mesh", "メッシュ", DataType::Mesh),
                g("origin", "平面の原点", DataType::Point),
                g("normal", "平面の法線 (XYZ)", DataType::Point)
            ]
        ),
        K::MeshEvalPoint => node_spec!(
            "メッシュ上の点",
            "立体",
            "面の番号と、その三角形の中の位置 (u, v) から、メッシュ上の点を求めます。点 = 頂点 0 + u×(頂点 1 − 頂点 0) + v×(頂点 2 − 頂点 0)。u + v は 1 以下にします。",
            "mesh evaluate point barycentric sample face 面 点 重心座標 メッシュ",
            DataType::Point,
            [
                g("mesh", "メッシュ", DataType::Mesh),
                i("face", "面の番号", 0., 0., 1000000.),
                n("u", "u (0〜1)", 0.33, 0., 1., 0.01),
                n("v", "v (0〜1)", 0.33, 0., 1., 0.01)
            ]
        ),
        K::MeshFaceSlope => node_spec!(
            "面の傾き",
            "立体",
            "三角形ごとに、面の向きと真上 (+Z) の間の角度を度で渡します。0 度は真上向き、90 度は垂直な壁、180 度は真下向きです。面は 16384 枚までです。",
            "face slope tilt angle overhang mesh normal 傾き 角度 面 勾配 メッシュ",
            DataType::Number,
            [g("mesh", "メッシュ", DataType::Mesh)]
        ),
        K::MeshSupportColumns => node_spec!(
            "サポート候補（柱）",
            "立体",
            "張り出し面（床から見て傾きが張り出し角より急な面）の真下に、床または下の面へ向かう柱を候補として別のメッシュで作ります。柱の先端は面から先端の隙間だけ離れ、元の形状と交差する柱は作りません。柱は候補の提示までで、自動では確定しません。柱の本数は上限までです。実機での印刷と除去のしやすさは未検証です。",
            "support overhang column pillar candidate tower 柱 サポート 張り出し 候補 造形 支え",
            DataType::Mesh,
            [
                g("mesh", "メッシュ", DataType::Mesh),
                n("limit", "張り出し角（度）", 45., 0., 90., 1.),
                n("gap", "先端の隙間 (mm)", 0.2, 0., 5., 0.05),
                n("radius", "柱の半径 (mm)", 1., 0.2, 10., 0.1),
                n("spacing", "柱の間隔 (mm)", 10., 1., 100., 0.5),
                n("max", "柱の本数の上限", 100., 1., 300., 1.)
            ]
        ),
        _ => None,
    }
}

// ---------------------------------------------------------------- shared helpers

fn finite_coords(p: [f64; 3]) -> bool {
    p.into_iter()
        .all(|v| v.is_finite() && v.abs() <= COORD_LIMIT)
}

fn number(v: f64) -> Result<Vec<Value>, String> {
    if v.is_finite() {
        Ok(vec![Value::Number(v)])
    } else {
        Err("計算結果が大きすぎます。".into())
    }
}

fn point(p: [f64; 3]) -> Result<Vec<Value>, String> {
    if finite_coords(p) {
        Ok(vec![Value::Point(p)])
    } else {
        Err("計算結果が大きすぎます。".into())
    }
}

fn numbers_out(values: Vec<f64>) -> Result<Vec<Value>, String> {
    if values.len() > MAX_ITEMS {
        return Err("結果が多すぎます。要素の数を減らしてください。".into());
    }
    if values.iter().any(|v| !v.is_finite()) {
        return Err("計算結果が大きすぎます。".into());
    }
    Ok(values.into_iter().map(Value::Number).collect())
}

fn points_out(points: Vec<[f64; 3]>) -> Result<Vec<Value>, String> {
    if points.len() > MAX_ITEMS {
        return Err("結果が多すぎます。要素の数を減らしてください。".into());
    }
    if points.iter().any(|p| !finite_coords(*p)) {
        return Err("計算結果が大きすぎます。".into());
    }
    Ok(points.into_iter().map(Value::Point).collect())
}

fn pt(a: &[&Value], at: usize) -> Result<[f64; 3], String> {
    match a.get(at).copied() {
        Some(Value::Point(p)) if p.iter().all(|c| c.is_finite()) => Ok(*p),
        _ => Err("点を接続してください。".into()),
    }
}

// Interpret inputs as their shortest round-trip decimals, not as rounded
// binary quotients. Decimal boundaries count; a distinct value below does not.
fn timer_tick_count(elapsed: f64, interval: f64) -> Option<u32> {
    if elapsed < interval {
        return Some(0);
    }

    fn digits(value: f64) -> Option<(u128, u32)> {
        let mut n = 0u128;
        let mut fractional = false;
        let mut scale = 0u32;
        // Both remaining operands are validated in [0.1, 1e9]. Display uses
        // ordinary fixed-point notation over this range.
        for ch in value.to_string().bytes() {
            match ch {
                b'.' if !fractional => fractional = true,
                b'0'..=b'9' => {
                    n = n.checked_mul(10)?.checked_add(u128::from(ch - b'0'))?;
                    if fractional {
                        scale = scale.checked_add(1)?;
                    }
                }
                _ => return None,
            }
        }
        Some((n, scale))
    }

    let (a, a_scale) = digits(elapsed)?;
    let (b, b_scale) = digits(interval)?;
    let scale = a_scale.max(b_scale);
    let a = a.checked_mul(10u128.checked_pow(scale - a_scale)?)?;
    let b = b.checked_mul(10u128.checked_pow(scale - b_scale)?)?;
    u32::try_from(a.checked_div(b)?.min(TIMER_MAX_TICKS as u128)).ok()
}

fn within(x: f64, lo: f64, hi: f64, message: &str) -> Result<f64, String> {
    if (lo..=hi).contains(&x) {
        Ok(x)
    } else {
        Err(message.to_string())
    }
}

fn mesh_ref<'a>(a: &[&'a Value]) -> Result<&'a Mesh, String> {
    match a.first().copied() {
        Some(Value::Mesh(m)) => Ok(&**m),
        _ => Err("メッシュを接続してください。".into()),
    }
}

/// A plain polyline curve (no exact geometry), with the coordinates checked.
fn plain_curve(points: Vec<[f64; 3]>, closed: bool) -> Result<Value, String> {
    if points.len() < 2 {
        return Err("曲線には 2 点以上が必要です。".into());
    }
    if points.iter().any(|p| !finite_coords(*p)) {
        return Err("曲線の座標が大きすぎます。".into());
    }
    Ok(Value::Curve(Arc::new(Curve {
        points,
        closed,
        geometry: None,
    })))
}

fn add3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|k| a[k] + b[k])
}

fn scaled(a: [f64; 3], s: f64) -> [f64; 3] {
    a.map(|c| c * s)
}

fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let len = dot(v, v).sqrt();
    if len.is_finite() && len > EPS {
        Some(v.map(|c| c / len))
    } else {
        None
    }
}

/// Rejects triangles that point at missing vertices or exceed `limit`.
fn checked_mesh(mesh: &Mesh, limit: usize) -> Result<(), String> {
    if mesh.triangles.len() > limit {
        return Err(format!("面が多すぎます。{limit} 枚までです。"));
    }
    let count = mesh.vertices.len();
    if mesh
        .triangles
        .iter()
        .any(|t| t.iter().any(|&v| v as usize >= count))
    {
        return Err("面が存在しない頂点を参照しています。".into());
    }
    Ok(())
}

fn corners(mesh: &Mesh, t: [u32; 3]) -> Result<[[f64; 3]; 3], String> {
    let get = |index: u32| {
        mesh.vertices
            .get(index as usize)
            .copied()
            .ok_or_else(|| "面が存在しない頂点を参照しています。".to_string())
    };
    Ok([get(t[0])?, get(t[1])?, get(t[2])?])
}

/// Unit normals of every face (0, 0, 0 for a face with no area).
fn face_normals(mesh: &Mesh, stop: &dyn Fn() -> bool) -> Result<Vec<[f64; 3]>, String> {
    let mut out = Vec::with_capacity(mesh.triangles.len());
    for (index, t) in mesh.triangles.iter().enumerate() {
        if index.is_multiple_of(1024) {
            cancelled(stop)?;
        }
        let c = corners(mesh, *t)?;
        out.push(unit(cross(sub(c[1], c[0]), sub(c[2], c[0]))).unwrap_or([0.; 3]));
    }
    Ok(out)
}

/// Area-weighted unit normal of every vertex (0, 0, 0 when unused).
fn vertex_normals(mesh: &Mesh, stop: &dyn Fn() -> bool) -> Result<Vec<[f64; 3]>, String> {
    checked_mesh(mesh, MAX_FACES)?;
    let mut sums = vec![[0.0f64; 3]; mesh.vertices.len()];
    for (index, t) in mesh.triangles.iter().enumerate() {
        if index.is_multiple_of(1024) {
            cancelled(stop)?;
        }
        let c = corners(mesh, *t)?;
        let raw = cross(sub(c[1], c[0]), sub(c[2], c[0]));
        for &v in t {
            if let Some(slot) = sums.get_mut(v as usize) {
                *slot = add3(*slot, raw);
            }
        }
    }
    Ok(sums
        .into_iter()
        .map(|s| unit(s).unwrap_or([0.; 3]))
        .collect())
}

/// Edge (low vertex, high vertex) to the faces that use it, in edge order.
type EdgeMap = BTreeMap<(u32, u32), Vec<usize>>;

fn edge_map(mesh: &Mesh, stop: &dyn Fn() -> bool) -> Result<EdgeMap, String> {
    checked_mesh(mesh, MAX_FACES)?;
    let mut map: EdgeMap = BTreeMap::new();
    for (index, t) in mesh.triangles.iter().enumerate() {
        if index.is_multiple_of(1024) {
            cancelled(stop)?;
        }
        for (p, q) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            if p != q {
                map.entry((p.min(q), p.max(q))).or_default().push(index);
            }
        }
    }
    Ok(map)
}

fn fold_angle(n1: [f64; 3], n2: [f64; 3]) -> f64 {
    if n1 == [0.; 3] || n2 == [0.; 3] {
        0.
    } else {
        dot(n1, n2).clamp(-1., 1.).acos().to_degrees()
    }
}

/// Edges shared by exactly two faces, with the angle between those faces in degrees.
type EdgeAngles = Vec<((u32, u32), f64)>;

fn interior_edges(mesh: &Mesh, stop: &dyn Fn() -> bool) -> Result<EdgeAngles, String> {
    let map = edge_map(mesh, stop)?;
    let normals = face_normals(mesh, stop)?;
    let mut out = Vec::new();
    for (edge, faces) in map {
        if let [f1, f2] = faces.as_slice()
            && let (Some(n1), Some(n2)) = (normals.get(*f1), normals.get(*f2))
        {
            out.push((edge, fold_angle(*n1, *n2)));
        }
    }
    Ok(out)
}

fn edge_ends(mesh: &Mesh, edge: (u32, u32)) -> Result<([f64; 3], [f64; 3]), String> {
    match (
        mesh.vertices.get(edge.0 as usize),
        mesh.vertices.get(edge.1 as usize),
    ) {
        (Some(p), Some(q)) => Ok((*p, *q)),
        _ => Err("面が存在しない頂点を参照しています。".into()),
    }
}

/// Moller-Trumbore. The explicit ray node includes the origin; containment
/// keeps its positive minimum distance so a self-hit does not affect parity.
fn ray_triangle(o: [f64; 3], d: [f64; 3], c: [[f64; 3]; 3], include_origin: bool) -> Option<f64> {
    let e1 = sub(c[1], c[0]);
    let e2 = sub(c[2], c[0]);
    let p = cross(d, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-14 {
        return None;
    }
    let inv = 1. / det;
    let s = sub(o, c[0]);
    let u = dot(s, p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(s, e1);
    let v = dot(d, q) * inv;
    if v < 0. || u + v > 1. {
        return None;
    }
    let t = dot(e2, q) * inv;
    let forward = if include_origin { t >= 0. } else { t > 1e-9 };
    (t.is_finite() && forward).then_some(t)
}

/// Sorted ray parameters of every hit; hits on a shared edge are counted once.
fn ray_hits(
    mesh: &Mesh,
    o: [f64; 3],
    d: [f64; 3],
    include_origin: bool,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    checked_mesh(mesh, MAX_TRIANGLES)?;
    let mut hits = Vec::new();
    for (index, t) in mesh.triangles.iter().enumerate() {
        if index.is_multiple_of(4096) {
            cancelled(stop)?;
        }
        if let Some(x) = ray_triangle(o, d, corners(mesh, *t)?, include_origin) {
            hits.push(x);
        }
    }
    hits.sort_by(|p, q| p.total_cmp(q));
    hits.dedup_by(|later, earlier| (*later - *earlier).abs() <= 1e-9 * (1. + earlier.abs()));
    Ok(hits)
}

/// Largest triangle count the support-column search reads.
const SUPPORT_MAX_TRIANGLES: usize = 20_000;
/// Most overhang anchors one run tests. Each costs nine vertical scans of the mesh.
const SUPPORT_MAX_CANDIDATES: usize = 600;
/// Largest number of columns one run writes.
pub const SUPPORT_MAX_COLUMNS: usize = 300;
/// Sides of each column. Its rim also gives the eight sample lines around the centre.
const SUPPORT_SIDES: usize = 8;
/// Shortest column that is written, in mm.
const SUPPORT_MIN_HEIGHT: f64 = 0.2;

/// Settings of the support-column node: angles in degrees, lengths in mm.
struct SupportSettings {
    limit_deg: f64,
    gap: f64,
    radius: f64,
    spacing: f64,
    max_columns: usize,
}

/// Every crossing of the vertical line through (x, y) with the mesh, sorted by height.
/// Each crossing is `(z, faces_up)`; grazing faces that are parallel to the line are skipped.
fn vertical_crossings(
    mesh: &Mesh,
    x: f64,
    y: f64,
    start_z: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<(f64, bool)>, String> {
    let mut out = Vec::new();
    for (index, t) in mesh.triangles.iter().enumerate() {
        if index.is_multiple_of(4096) {
            cancelled(stop)?;
        }
        let c = corners(mesh, *t)?;
        let (e1, e2) = (sub(c[1], c[0]), sub(c[2], c[0]));
        let nz = e1[0] * e2[1] - e1[1] * e2[0];
        if nz.abs() < 1e-12 {
            continue;
        }
        if let Some(s) = ray_triangle([x, y, start_z], [0., 0., 1.], c, false) {
            out.push((start_z + s, nz > 0.));
        }
    }
    out.sort_by(|p, q| p.0.total_cmp(&q.0));
    out.dedup_by(|later, earlier| (later.0 - earlier.0).abs() <= 1e-9);
    Ok(out)
}

/// Finds the column for one overhang anchor at (x, y), whose underside is at `top0`.
/// The foot stands on the highest upward face under the anchor (or on the bed). The head
/// stops below the lowest face above the foot, at every sample line. Returns `None` when the
/// column would be shorter than the minimum height.
fn support_column(
    mesh: &Mesh,
    anchor: [f64; 3],
    bed: f64,
    start_z: f64,
    s: &SupportSettings,
    stop: &dyn Fn() -> bool,
) -> Result<Option<[f64; 4]>, String> {
    let [x, y, top0] = anchor;
    let mut lines = vec![[x, y]];
    for j in 0..SUPPORT_SIDES {
        let a = TAU * j as f64 / SUPPORT_SIDES as f64;
        lines.push([x + s.radius * a.cos(), y + s.radius * a.sin()]);
    }
    let crossings = lines
        .iter()
        .map(|p| vertical_crossings(mesh, p[0], p[1], start_z, stop))
        .collect::<Result<Vec<_>, String>>()?;
    let mut base = bed;
    for list in &crossings {
        let support = list
            .iter()
            .filter(|(z, up)| *up && *z < top0 - 1e-9)
            .map(|(z, _)| *z)
            .fold(None, |acc: Option<f64>, z| {
                Some(acc.map_or(z, |a| a.max(z)))
            });
        if let Some(z) = support {
            base = base.max(z);
        }
    }
    let mut top = top0;
    for list in &crossings {
        if let Some(z) = list.iter().map(|(z, _)| *z).find(|z| *z > base + 1e-9) {
            top = top.min(z - s.gap);
        }
    }
    if top - base < SUPPORT_MIN_HEIGHT {
        return Ok(None);
    }
    let blocked = crossings.iter().any(|list| {
        list.iter()
            .any(|(z, _)| *z > base + 1e-6 && *z < top - 1e-6)
    });
    if blocked {
        return Ok(None);
    }
    Ok(Some([x, y, base, top]))
}

/// Candidate columns under the overhangs of `mesh`, one per grid cell (spacing `s.spacing`).
/// Each column is a closed prism; the columns are separate bodies in one mesh.
fn support_columns(
    mesh: &Mesh,
    s: &SupportSettings,
    stop: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    checked_mesh(mesh, SUPPORT_MAX_TRIANGLES)?;
    let finite = [s.limit_deg, s.gap, s.radius, s.spacing]
        .iter()
        .all(|v| v.is_finite());
    if !finite || s.gap < 0. || s.radius <= 0. || s.spacing <= 0. {
        return Err("柱の隙間・半径・間隔の設定が無効です。".into());
    }
    if s.spacing < 2. * s.radius {
        return Err("柱の間隔は柱の直径（半径の 2 倍）以上にしてください。".into());
    }
    let lo = mesh
        .vertices
        .iter()
        .map(|p| p[2])
        .fold(f64::INFINITY, f64::min);
    if !lo.is_finite() {
        return Err("メッシュに頂点がありません。".into());
    }
    let bed = lo.min(0.);
    let start_z = lo - 1.;
    let sin_limit = s.limit_deg.clamp(0., 90.).to_radians().sin().max(0.);
    let mut anchors: BTreeMap<[i64; 3], [f64; 3]> = BTreeMap::new();
    for (k, t) in mesh.triangles.iter().enumerate() {
        if k % 512 == 0 {
            cancelled(stop)?;
        }
        let c = corners(mesh, *t)?;
        let Some(n) = unit(cross(sub(c[1], c[0]), sub(c[2], c[0]))) else {
            continue;
        };
        let on_floor = c.iter().all(|p| (p[2] - lo).abs() < 1e-6);
        let down = -n[2];
        if on_floor || down <= 1e-9 || down <= sin_limit + 1e-12 {
            continue;
        }
        let centre = [0, 1, 2].map(|axis| (c[0][axis] + c[1][axis] + c[2][axis]) / 3.);
        let top = centre[2] - s.gap;
        if top - bed < SUPPORT_MIN_HEIGHT {
            continue;
        }
        let key = [
            (centre[0] / s.spacing).floor() as i64,
            (centre[1] / s.spacing).floor() as i64,
            (top / s.spacing).floor() as i64,
        ];
        anchors.entry(key).or_insert([centre[0], centre[1], top]);
    }
    if anchors.len() > SUPPORT_MAX_CANDIDATES {
        return Err(format!(
            "張り出しの候補が {SUPPORT_MAX_CANDIDATES} 個を超えました。柱の間隔を広げてください。"
        ));
    }
    let mut columns = Vec::new();
    for anchor in anchors.into_values() {
        cancelled(stop)?;
        if let Some(column) = support_column(mesh, anchor, bed, start_z, s, stop)? {
            columns.push(column);
        }
    }
    if columns.is_empty() {
        return Err("柱を置ける張り出し面がありません。張り出し角を確認してください。".into());
    }
    if columns.len() > s.max_columns {
        return Err(format!(
            "柱が上限の {} 本を超えました（候補 {} 本）。柱の間隔を広げるか、上限を増やしてください。",
            s.max_columns,
            columns.len()
        ));
    }
    Ok(column_mesh(&columns, s.radius))
}

/// Closed prisms, one per column `[x, y, foot, head]`.
fn column_mesh(columns: &[[f64; 4]], radius: f64) -> Mesh {
    let n = SUPPORT_SIDES;
    let mut vertices = Vec::with_capacity(columns.len() * (2 * n + 2));
    let mut triangles = Vec::with_capacity(columns.len() * 4 * n);
    let sides = n as u32;
    for &[x, y, foot, head] in columns {
        let v0 = vertices.len() as u32;
        let ring = move |z: f64| {
            (0..n).map(move |j| {
                let a = TAU * j as f64 / n as f64;
                [x + radius * a.cos(), y + radius * a.sin(), z]
            })
        };
        vertices.extend(ring(foot));
        vertices.extend(ring(head));
        vertices.push([x, y, foot]);
        vertices.push([x, y, head]);
        let (fc, hc) = (v0 + 2 * sides, v0 + 2 * sides + 1);
        for j in 0..sides {
            let k = (j + 1) % sides;
            let (f0, f1, h0, h1) = (v0 + j, v0 + k, v0 + sides + j, v0 + sides + k);
            triangles.push([f0, f1, h1]);
            triangles.push([f0, h1, h0]);
            triangles.push([fc, f1, f0]);
            triangles.push([hc, h0, h1]);
        }
    }
    Mesh {
        vertices,
        triangles,
    }
}

/// Directions used for the inside test (unnormalised, deliberately not axis-aligned).
const INSIDE_RAYS: [[f64; 3]; 3] = [
    [0.3714, 0.5571, 0.7428],
    [-0.6030, 0.3015, 0.7370],
    [0.2673, -0.8018, 0.5345],
];

/// Copies the listed triangles into a new mesh with only the vertices they use.
fn extract_faces(mesh: &Mesh, faces: &[[u32; 3]]) -> Result<Mesh, String> {
    let mut remap: HashMap<u32, u32> = HashMap::new();
    let mut vertices = Vec::new();
    let mut triangles = Vec::with_capacity(faces.len());
    for t in faces {
        let mut mapped = [0u32; 3];
        for (slot, &old) in mapped.iter_mut().zip(t.iter()) {
            *slot = match remap.get(&old) {
                Some(&new) => new,
                None => {
                    let new = u32::try_from(vertices.len())
                        .map_err(|_| "頂点が多すぎます。".to_string())?;
                    vertices.push(
                        mesh.vertices
                            .get(old as usize)
                            .copied()
                            .ok_or_else(|| "面が存在しない頂点を参照しています。".to_string())?,
                    );
                    remap.insert(old, new);
                    new
                }
            };
        }
        triangles.push(mapped);
    }
    Ok(Mesh {
        vertices,
        triangles,
    })
}

fn decimate(mesh: &Mesh, cell: f64, stop: &dyn Fn() -> bool) -> Result<Mesh, String> {
    within(
        cell,
        1e-6,
        BIG,
        "格子の大きさは 0.000001 以上にしてください。",
    )?;
    checked_mesh(mesh, MAX_TRIANGLES)?;
    let mut ids: HashMap<[i64; 3], usize> = HashMap::new();
    let mut sums: Vec<([f64; 3], f64)> = Vec::new();
    let mut cluster_of: Vec<usize> = Vec::with_capacity(mesh.vertices.len());
    for (index, p) in mesh.vertices.iter().enumerate() {
        if index.is_multiple_of(1024) {
            cancelled(stop)?;
        }
        let cells = p.map(|c| (c / cell).floor());
        if cells.iter().any(|v| !v.is_finite() || v.abs() > 1e15) {
            return Err("格子の大きさが小さすぎます。".into());
        }
        let key = cells.map(|v| v as i64);
        let slot = *ids.entry(key).or_insert_with(|| {
            sums.push(([0.; 3], 0.));
            sums.len() - 1
        });
        if let Some(entry) = sums.get_mut(slot) {
            entry.0 = add3(entry.0, *p);
            entry.1 += 1.;
        }
        cluster_of.push(slot);
    }
    let centers: Vec<[f64; 3]> = sums
        .iter()
        .map(|(sum, count)| scaled(*sum, 1. / count.max(1.)))
        .collect();
    let mut seen: HashSet<[usize; 3]> = HashSet::new();
    let mut faces: Vec<[usize; 3]> = Vec::new();
    for (index, t) in mesh.triangles.iter().enumerate() {
        if index.is_multiple_of(1024) {
            cancelled(stop)?;
        }
        let (Some(&x), Some(&y), Some(&z)) = (
            cluster_of.get(t[0] as usize),
            cluster_of.get(t[1] as usize),
            cluster_of.get(t[2] as usize),
        ) else {
            return Err("面が存在しない頂点を参照しています。".into());
        };
        if x == y || y == z || x == z {
            continue;
        }
        let (Some(&a), Some(&b), Some(&c)) = (centers.get(x), centers.get(y), centers.get(z))
        else {
            continue;
        };
        if dot(cross(sub(b, a), sub(c, a)), cross(sub(b, a), sub(c, a))).sqrt() < 1e-12 {
            continue;
        }
        let mut sorted = [x, y, z];
        sorted.sort_unstable();
        if seen.insert(sorted) {
            faces.push([x, y, z]);
        }
    }
    if faces.is_empty() {
        return Err("簡略化すると面が残りません。格子の大きさを小さくしてください。".into());
    }
    let mut remap: HashMap<usize, u32> = HashMap::new();
    let mut vertices = Vec::new();
    let mut triangles = Vec::with_capacity(faces.len());
    for f in faces {
        let mut mapped = [0u32; 3];
        for (slot, &old) in mapped.iter_mut().zip(f.iter()) {
            *slot = match remap.get(&old) {
                Some(&new) => new,
                None => {
                    let new = u32::try_from(vertices.len())
                        .map_err(|_| "頂点が多すぎます。".to_string())?;
                    vertices.push(
                        centers
                            .get(old)
                            .copied()
                            .ok_or_else(|| "内部エラー: 頂点がありません。".to_string())?,
                    );
                    remap.insert(old, new);
                    new
                }
            };
        }
        triangles.push(mapped);
    }
    Ok(Mesh {
        vertices,
        triangles,
    })
}

fn next_point(
    adj: &[Vec<usize>],
    segments: &[(usize, usize)],
    used: &mut [bool],
    at: usize,
) -> Option<usize> {
    let list = adj.get(at)?;
    for &s in list {
        if used.get(s).copied() == Some(false) {
            let &(x, y) = segments.get(s)?;
            if let Some(flag) = used.get_mut(s) {
                *flag = true;
            }
            return Some(if x == at { y } else { x });
        }
    }
    None
}

/// Slices the mesh with a plane and chains the cut segments into polylines.
fn plane_section(
    mesh: &Mesh,
    origin: [f64; 3],
    normal: [f64; 3],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    let n = unit(normal).ok_or("平面の法線が 0 です。")?;
    checked_mesh(mesh, MAX_FACES)?;
    let dist: Vec<f64> = mesh
        .vertices
        .iter()
        .map(|p| dot(sub(*p, origin), n))
        .collect();
    if dist.iter().any(|d| !d.is_finite()) {
        return Err("計算結果が大きすぎます。".into());
    }
    let mut point_of: HashMap<(u32, u32), usize> = HashMap::new();
    let mut points: Vec<[f64; 3]> = Vec::new();
    let mut segments: Vec<(usize, usize)> = Vec::new();
    let mut on_plane_edges = HashSet::new();
    for (index, t) in mesh.triangles.iter().enumerate() {
        if index.is_multiple_of(1024) {
            cancelled(stop)?;
        }
        let mut hits: Vec<usize> = Vec::with_capacity(2);
        let mut vertex_hits = 0;
        for (p, q) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let (Some(&dp), Some(&dq)) = (dist.get(p as usize), dist.get(q as usize)) else {
                return Err("面が存在しない頂点を参照しています。".into());
            };
            if (dp >= 0.) == (dq >= 0.) {
                continue;
            }
            // Different triangle edges meeting at an on-plane vertex must
            // share one contour slot, just as crossings of a shared edge do.
            let key = if dp == 0. {
                (p, p)
            } else if dq == 0. {
                (q, q)
            } else {
                (p.min(q), p.max(q))
            };
            if key.0 == key.1 {
                vertex_hits += 1;
            }
            let slot = match point_of.get(&key) {
                Some(&s) => s,
                None => {
                    let (lo, hi) = key;
                    let (Some(&a), Some(&b), Some(&da), Some(&db)) = (
                        mesh.vertices.get(lo as usize),
                        mesh.vertices.get(hi as usize),
                        dist.get(lo as usize),
                        dist.get(hi as usize),
                    ) else {
                        return Err("面が存在しない頂点を参照しています。".into());
                    };
                    let point = if lo == hi {
                        a
                    } else {
                        let s = da / (da - db);
                        std::array::from_fn(|k| a[k] + (b[k] - a[k]) * s)
                    };
                    points.push(point);
                    point_of.insert(key, points.len() - 1);
                    points.len() - 1
                }
            };
            hits.push(slot);
        }
        if let [x, y] = hits.as_slice()
            && x != y
            && (vertex_hits != 2 || on_plane_edges.insert(((*x).min(*y), (*x).max(*y))))
        {
            segments.push((*x, *y));
        }
    }
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); points.len()];
    for (s, &(x, y)) in segments.iter().enumerate() {
        if let Some(list) = adj.get_mut(x) {
            list.push(s);
        }
        if let Some(list) = adj.get_mut(y) {
            list.push(s);
        }
    }
    let mut used = vec![false; segments.len()];
    let mut out: Vec<Value> = Vec::new();
    for first in 0..segments.len() {
        if first.is_multiple_of(1024) {
            cancelled(stop)?;
        }
        if used.get(first).copied() != Some(false) {
            continue;
        }
        let Some(&(x0, y0)) = segments.get(first) else {
            continue;
        };
        if let Some(flag) = used.get_mut(first) {
            *flag = true;
        }
        let mut chain: VecDeque<usize> = VecDeque::from([x0, y0]);
        let mut tail = y0;
        while let Some(next) = next_point(&adj, &segments, &mut used, tail) {
            chain.push_back(next);
            tail = next;
            if next == x0 {
                break;
            }
        }
        let closed = chain.len() >= 4 && chain.front() == chain.back();
        if closed {
            chain.pop_back();
        } else {
            let mut head = x0;
            while let Some(next) = next_point(&adj, &segments, &mut used, head) {
                chain.push_front(next);
                head = next;
            }
        }
        let line: Vec<[f64; 3]> = chain
            .iter()
            .filter_map(|&k| points.get(k).copied())
            .collect();
        if line.len() >= 2 {
            if out.len() >= MAX_ITEMS {
                return Err("断面の線が多すぎます。".into());
            }
            out.push(plain_curve(line, closed)?);
        }
    }
    Ok(out)
}

/// Use the internal B–D diagonal only when a planar concavity makes the
/// old A–C diagonal produce opposite windings.
fn quad_triangles([a, b, c, d]: [[f64; 3]; 4]) -> [[u32; 3]; 2] {
    let (ab, ac, ad) = (sub(b, a), sub(c, a), sub(d, a));
    let abc = cross(ab, ac);
    let acd = cross(ac, ad);
    if dot(abc, acd) < 0. {
        let planar = dot(abc, ad).abs() <= EPS * dot(abc, abc).sqrt() * dot(ad, ad).sqrt();
        let abd = cross(ab, ad);
        let bcd = cross(sub(c, b), sub(d, b));
        if planar && dot(abd, bcd) > 0. {
            return [[0, 1, 3], [1, 2, 3]];
        }
    }
    [[0, 1, 2], [0, 2, 3]]
}

// ---------------------------------------------------------------- evaluation

pub fn run_item(kind: K, a: &[&Value], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    match kind {
        K::ParamInteger => {
            // GH Integer stores Int32, not an arbitrary integral f64. Keep
            // the existing NODES midpoint rule until a GH capture settles it.
            let rounded = within(
                num(a, 0)?.round(),
                f64::from(i32::MIN),
                f64::from(i32::MAX),
                "整数への変換結果が32ビット符号付き整数の範囲外です。",
            )?;
            // Range and integral value are checked before the cast; an integer
            // has no negative zero, unlike its legacy Number representation.
            number(f64::from(rounded as i32))
        }
        K::ParamToggle => number(if num(a, 0)? != 0. { 1. } else { 0. }),
        K::ParamRangeSlider => {
            let t = within(num(a, 0)?, 0., 1., "つまみの位置は 0 〜 1 にしてください。")?;
            let lo = within(num(a, 1)?, -BIG, BIG, "最小値が範囲外です。")?;
            let hi = within(num(a, 2)?, -BIG, BIG, "最大値が範囲外です。")?;
            let (lower, upper) = (lo.min(hi), lo.max(hi));
            // Preserve exact endpoints even when subtracting very different magnitudes.
            let value = if t == 0. {
                lo
            } else if t == 1. {
                hi
            } else if t <= 0.5 {
                (lo + (hi - lo) * t).clamp(lower, upper)
            } else {
                (hi + (lo - hi) * (1. - t)).clamp(lower, upper)
            };
            if num(a, 3)? != 0. {
                let (first, last) = (lower.ceil(), upper.floor());
                if first > last {
                    return Err("指定範囲に整数がありません。".into());
                }
                number(value.round().clamp(first, last))
            } else {
                number(value)
            }
        }
        K::ParamMdSlider => {
            let x = within(num(a, 0)?, 0., 1., "横の位置は 0 〜 1 にしてください。")?;
            let y = within(num(a, 1)?, 0., 1., "縦の位置は 0 〜 1 にしてください。")?;
            let width = within(num(a, 2)?, -BIG, BIG, "幅が範囲外です。")?;
            let height = within(num(a, 3)?, -BIG, BIG, "高さが範囲外です。")?;
            point([x * width, y * height, 0.])
        }
        K::ParamBoolean => number(if num(a, 0)? != 0. { 1. } else { 0. }),
        K::ManualTrigger => {
            let presses = within(
                num(a, 0)?.round(),
                0.,
                TRIGGER_MAX_PRESSES,
                "押した回数は 0 〜 1,000,000 にしてください。",
            )?;
            number(if num(a, 1)? != 0. { presses } else { 0. })
        }
        K::Timer => {
            let elapsed = within(
                num(a, 0)?,
                0.,
                TIMER_MAX_ELAPSED,
                "経過秒は 0 〜 1e9 にしてください。",
            )?;
            let interval = within(
                num(a, 1)?,
                TIMER_MIN_INTERVAL,
                TIMER_MAX_INTERVAL,
                "間隔は 0.1 秒以上にしてください。",
            )?;
            if num(a, 2)? == 0. {
                return number(0.);
            }
            number(f64::from(
                timer_tick_count(elapsed, interval)
                    .ok_or("経過秒と間隔を10進数として比較できません。")?,
            ))
        }
        K::ScrewHoleDiameter => {
            let size = num(a, 0)?;
            let row = SCREW_HOLES
                .iter()
                .find(|row| row.0 == size)
                .ok_or("呼び径は M2 〜 M6 の整数にしてください。")?;
            let kind = num(a, 1)?;
            if kind == 0. {
                number(row.1)
            } else if kind == 1. {
                number(row.2)
            } else {
                Err("種類は 0 (下穴) か 1 (ヘリサート) にしてください。".into())
            }
        }
        K::Invert => number(if num(a, 0)? != 0. { 0. } else { 1. }),
        K::ParamMesh => match a.first().copied() {
            Some(Value::Mesh(m)) => Ok(vec![Value::Mesh(m.clone())]),
            _ => Err("メッシュを接続してください。".into()),
        },
        K::ParamCurve => match a.first().copied() {
            Some(Value::Curve(c)) => Ok(vec![Value::Curve(c.clone())]),
            _ => Err("曲線を接続してください。".into()),
        },
        K::ParamPoint | K::ParamVector => point(pt(a, 0)?),
        K::ParamSurface => match a.first().copied() {
            Some(Value::Surface(s)) => Ok(vec![Value::Surface(s.clone())]),
            _ => Err("数学曲面を接続してください。".into()),
        },
        K::ParamBrep => match a.first().copied() {
            Some(Value::Brep(b)) => Ok(vec![Value::Brep(b.clone())]),
            _ => Err("厳密 B-rep を接続してください。".into()),
        },
        K::ParamSolid => match a.first().copied() {
            Some(Value::Solid(s)) => Ok(vec![Value::Solid(s.clone())]),
            _ => Err("B-rep 立体を接続してください。".into()),
        },
        K::ParamGeometry => match a.first().copied() {
            Some(Value::Point(p)) => point(*p),
            Some(v)
                if matches!(
                    v.kind(),
                    DataType::Curve
                        | DataType::Mesh
                        | DataType::Surface
                        | DataType::Solid
                        | DataType::Brep
                        | DataType::Cage
                ) =>
            {
                Ok(vec![v.clone()])
            }
            _ => Err("形状を接続してください。数値や G コードは扱えません。".into()),
        },
        K::ParamValueList => {
            let count = within(num(a, 0)?, 1., 8., "候補数は 1 〜 8 にしてください。")?;
            let index = within(num(a, 1)?, 0., count - 1., "番号が候補数の範囲外です。")?;
            if count.fract() != 0. || index.fract() != 0. {
                return Err("候補数と番号は整数にしてください。".into());
            }
            number(num(a, index as usize + 2)?)
        }
        K::ParamNumberPanel => {
            let count = within(num(a, 0)?.round(), 0., 8., "個数は 0 〜 8 にしてください。")?;
            let mut out = Vec::with_capacity(count as usize);
            for k in 0..count as usize {
                out.push(num(a, k + 1)?);
            }
            numbers_out(out)
        }
        K::DisplayDots => {
            let (p, size) = (pt(a, 0)?, num(a, 1)?);
            let half = within(size, 0.001, BIG, "印の大きさは 0.001 以上にしてください。")? / 2.;
            let mut out = Vec::with_capacity(3);
            for axis in 0..3 {
                let mut lo = p;
                let mut hi = p;
                if let Some(c) = lo.get_mut(axis) {
                    *c -= half;
                }
                if let Some(c) = hi.get_mut(axis) {
                    *c += half;
                }
                out.push(plain_curve(vec![lo, hi], false)?);
            }
            Ok(out)
        }
        K::DisplayPlaneFrame => {
            let (origin, normal, size) = (pt(a, 0)?, pt(a, 1)?, num(a, 2)?);
            let size = within(size, 0.001, BIG, "大きさは 0.001 以上にしてください。")?;
            let nrm = unit(normal).ok_or("法線が 0 です。向きを指定してください。")?;
            let helper = if nrm[2].abs() >= 0.9 {
                [1., 0., 0.]
            } else {
                [0., 0., 1.]
            };
            let u = unit(cross(helper, nrm)).ok_or("平面の向きを決められません。")?;
            let v = cross(nrm, u);
            let half = size / 2.;
            let corner =
                |s: f64, t: f64| add3(origin, add3(scaled(u, s * half), scaled(v, t * half)));
            let frame = vec![
                corner(-1., -1.),
                corner(1., -1.),
                corner(1., 1.),
                corner(-1., 1.),
            ];
            let tip = add3(origin, scaled(nrm, half));
            Ok(vec![
                plain_curve(frame, true)?,
                plain_curve(vec![origin, tip], false)?,
            ])
        }
        K::DisplayLinearDimension => {
            let (p, q, offset) = (pt(a, 0)?, pt(a, 1)?, num(a, 2)?);
            let offset = within(offset, -BIG, BIG, "ずらす距離が大きすぎます。")?;
            let span = dot(sub(q, p), sub(q, p)).sqrt();
            let dir = unit(sub(q, p)).ok_or("2 点が近すぎます。")?;
            let side = unit(cross(dir, [0., 0., 1.]))
                .or_else(|| unit(cross(dir, [1., 0., 0.])))
                .ok_or("寸法線の向きを決められません。")?;
            let p2 = add3(p, scaled(side, offset));
            let q2 = add3(q, scaled(side, offset));
            let tick = span * 0.05;
            let head = |at: [f64; 3], inward: [f64; 3]| {
                let base = add3(at, scaled(inward, tick));
                vec![
                    add3(base, scaled(side, tick * 0.4)),
                    at,
                    add3(base, scaled(side, -tick * 0.4)),
                ]
            };
            let mut out = Vec::with_capacity(5);
            if offset.abs() > EPS {
                out.push(plain_curve(vec![p, p2], false)?);
                out.push(plain_curve(vec![q, q2], false)?);
            }
            out.push(plain_curve(vec![p2, q2], false)?);
            out.push(plain_curve(head(p2, dir), false)?);
            out.push(plain_curve(head(q2, scaled(dir, -1.)), false)?);
            Ok(out)
        }
        K::DisplayAngleArc => {
            let (center, from, to, radius) = (pt(a, 0)?, pt(a, 1)?, pt(a, 2)?, num(a, 3)?);
            let radius = within(radius, 0.001, BIG, "半径は 0.001 以上にしてください。")?;
            let e1 = unit(sub(from, center)).ok_or("始点側の点が中心と重なっています。")?;
            let e2 = unit(sub(to, center)).ok_or("終点側の点が中心と重なっています。")?;
            let axis = unit(cross(e1, e2))
                .ok_or("2 つの方向が一直線上にあり、弧の面を決められません。")?;
            let angle = dot(e1, e2).clamp(-1., 1.).acos();
            let perp = cross(axis, e1);
            let steps = 32;
            let mut points = Vec::with_capacity(steps + 1);
            for k in 0..=steps {
                let phi = angle * k as f64 / steps as f64;
                let dir = add3(scaled(e1, phi.cos()), scaled(perp, phi.sin()));
                points.push(add3(center, scaled(dir, radius)));
            }
            Ok(vec![plain_curve(points, false)?])
        }
        K::DisplayMeshNormals => {
            let mesh = mesh_ref(a)?;
            let length = within(
                num(a, 1)?,
                0.001,
                BIG,
                "針の長さは 0.001 以上にしてください。",
            )?;
            if mesh.vertices.len() > MAX_ITEMS {
                return Err("頂点が多すぎます。16384 個までです。".into());
            }
            let normals = vertex_normals(mesh, stop)?;
            let mut out = Vec::new();
            for (p, nrm) in mesh.vertices.iter().zip(normals.iter()) {
                if *nrm != [0.; 3] {
                    out.push(plain_curve(
                        vec![*p, add3(*p, scaled(*nrm, length))],
                        false,
                    )?);
                }
            }
            Ok(out)
        }
        K::DisplayGrid => {
            let origin = [num(a, 0)?, num(a, 1)?, num(a, 2)?];
            let cx = within(
                num(a, 3)?.round(),
                1.,
                64.,
                "横のマス数は 1 〜 64 にしてください。",
            )? as usize;
            let cy = within(
                num(a, 4)?.round(),
                1.,
                64.,
                "縦のマス数は 1 〜 64 にしてください。",
            )? as usize;
            let step = within(num(a, 5)?, 0.001, BIG, "間隔は 0.001 以上にしてください。")?;
            let (width, depth) = (cx as f64 * step, cy as f64 * step);
            let at = |dx: f64, dy: f64| add3(origin, [dx, dy, 0.]);
            let mut out = Vec::with_capacity(cx + cy + 2);
            for ix in 0..=cx {
                let dx = ix as f64 * step;
                out.push(plain_curve(vec![at(dx, 0.), at(dx, depth)], false)?);
            }
            for iy in 0..=cy {
                let dy = iy as f64 * step;
                out.push(plain_curve(vec![at(0., dy), at(width, dy)], false)?);
            }
            Ok(out)
        }
        K::DisplaySwitch => {
            let value = shape(a)?;
            if num(a, 1)? != 0. {
                Ok(vec![value.clone()])
            } else {
                Ok(Vec::new())
            }
        }
        K::MeshVertexNormals => {
            let mesh = mesh_ref(a)?;
            if mesh.vertices.len() > MAX_ITEMS {
                return Err("頂点が多すぎます。16384 個までです。".into());
            }
            points_out(vertex_normals(mesh, stop)?)
        }
        K::MeshFaceBoundaries => {
            let mesh = mesh_ref(a)?;
            checked_mesh(mesh, MAX_ITEMS)?;
            let mut out = Vec::with_capacity(mesh.triangles.len());
            for (index, t) in mesh.triangles.iter().enumerate() {
                if index.is_multiple_of(1024) {
                    cancelled(stop)?;
                }
                out.push(plain_curve(corners(mesh, *t)?.to_vec(), true)?);
            }
            Ok(out)
        }
        K::MeshEdgeLengths => {
            let mesh = mesh_ref(a)?;
            let map = edge_map(mesh, stop)?;
            if map.len() > MAX_ITEMS {
                return Err("辺が多すぎます。16384 本までです。".into());
            }
            let mut out = Vec::with_capacity(map.len());
            for edge in map.keys() {
                let (p, q) = edge_ends(mesh, *edge)?;
                out.push(dot(sub(q, p), sub(q, p)).sqrt());
            }
            numbers_out(out)
        }
        K::MeshEdgeAngles => {
            let mesh = mesh_ref(a)?;
            let edges = interior_edges(mesh, stop)?;
            numbers_out(edges.into_iter().map(|(_, angle)| angle).collect())
        }
        K::MeshSharpEdges => {
            let mesh = mesh_ref(a)?;
            let limit = within(
                num(a, 1)?,
                0.,
                180.,
                "しきい値は 0 〜 180 度にしてください。",
            )?;
            let mut out = Vec::new();
            for (edge, angle) in interior_edges(mesh, stop)? {
                if angle > limit {
                    let (p, q) = edge_ends(mesh, edge)?;
                    if dot(sub(q, p), sub(q, p)).sqrt() > EPS {
                        if out.len() >= MAX_ITEMS {
                            return Err("辺が多すぎます。しきい値を上げてください。".into());
                        }
                        out.push(plain_curve(vec![p, q], false)?);
                    }
                }
            }
            Ok(out)
        }
        K::MeshVertexValence => {
            let mesh = mesh_ref(a)?;
            if mesh.vertices.len() > MAX_ITEMS {
                return Err("頂点が多すぎます。16384 個までです。".into());
            }
            let mut counts = vec![0.0f64; mesh.vertices.len()];
            for (lo, hi) in edge_map(mesh, stop)?.keys() {
                for v in [lo, hi] {
                    if let Some(slot) = counts.get_mut(*v as usize) {
                        *slot += 1.;
                    }
                }
            }
            numbers_out(counts)
        }
        K::MeshAngleDefect => {
            let mesh = mesh_ref(a)?;
            if mesh.vertices.len() > MAX_ITEMS {
                return Err("頂点が多すぎます。16384 個までです。".into());
            }
            checked_mesh(mesh, MAX_FACES)?;
            // A bow-tie vertex can have no edge with more than two faces.
            // Its disconnected fans don't have a single 180°/360° angle budget.
            let topology = crate::mesh_fabrication::audit_topology(
                mesh.vertices.len(),
                &mesh.triangles,
                stop,
            )?;
            if topology.non_manifold_vertices != 0
                || topology.non_manifold_edges != 0
                || topology.duplicate_faces != 0
            {
                return Err("角度不足には、重複面のない多様体メッシュが必要です。".into());
            }
            let map = edge_map(mesh, stop)?;
            let count = mesh.vertices.len();
            let mut sums = vec![0.0f64; count];
            let mut used = vec![false; count];
            let mut border = vec![false; count];
            for (index, t) in mesh.triangles.iter().enumerate() {
                if index.is_multiple_of(1024) {
                    cancelled(stop)?;
                }
                let c = corners(mesh, *t)?;
                for (k, &vertex) in t.iter().enumerate() {
                    let here = c[k];
                    let u = sub(c[(k + 1) % 3], here);
                    let w = sub(c[(k + 2) % 3], here);
                    let angle = dot(cross(u, w), cross(u, w)).sqrt().atan2(dot(u, w));
                    if let Some(slot) = sums.get_mut(vertex as usize) {
                        *slot += angle;
                    }
                    if let Some(flag) = used.get_mut(vertex as usize) {
                        *flag = true;
                    }
                }
            }
            for ((lo, hi), faces) in &map {
                if faces.len() == 1 {
                    for v in [lo, hi] {
                        if let Some(flag) = border.get_mut(*v as usize) {
                            *flag = true;
                        }
                    }
                }
            }
            let mut out = Vec::with_capacity(count);
            for k in 0..count {
                let is_used = used.get(k).copied().unwrap_or(false);
                let on_border = border.get(k).copied().unwrap_or(false);
                let sum = sums.get(k).copied().unwrap_or(0.);
                out.push(if is_used {
                    (if on_border { PI } else { TAU }) - sum
                } else {
                    0.
                });
            }
            numbers_out(out)
        }
        K::MeshVolumeCentroid => {
            let mesh = mesh_ref(a)?;
            checked_mesh(mesh, MAX_TRIANGLES)?;
            // The signed tetrahedron formula only defines a volume moment
            // for a closed, consistently oriented boundary.
            let topology = crate::mesh_fabrication::audit(mesh, stop)?;
            if mesh.triangles.is_empty() || !topology.closed_oriented() {
                return Err("体積の重心には閉じた一貫したメッシュが必要です。".into());
            }
            let base = mesh
                .vertices
                .first()
                .copied()
                .ok_or("メッシュに頂点がありません。")?;
            let mut volume = 0.0f64;
            let mut weighted = [0.0f64; 3];
            for (index, t) in mesh.triangles.iter().enumerate() {
                if index.is_multiple_of(4096) {
                    cancelled(stop)?;
                }
                let c = corners(mesh, *t)?;
                let (p, q, r) = (sub(c[0], base), sub(c[1], base), sub(c[2], base));
                let part = dot(p, cross(q, r)) / 6.;
                volume += part;
                let sum = add3(add3(p, q), r);
                weighted = add3(weighted, scaled(sum, part / 4.));
            }
            if !volume.is_finite() || volume.abs() < 1e-12 {
                return Err("体積がほぼ 0 です。閉じたメッシュを接続してください。".into());
            }
            point(add3(base, scaled(weighted, 1. / volume)))
        }
        K::MeshTriangleFrom3 => {
            let mesh = Mesh {
                vertices: vec![pt(a, 0)?, pt(a, 1)?, pt(a, 2)?],
                triangles: vec![[0, 1, 2]],
            };
            as_mesh(mesh, stop)
        }
        K::MeshQuadFrom4 => {
            let points = [pt(a, 0)?, pt(a, 1)?, pt(a, 2)?, pt(a, 3)?];
            let mesh = Mesh {
                vertices: points.to_vec(),
                triangles: quad_triangles(points).to_vec(),
            };
            as_mesh(mesh, stop)
        }
        K::MeshFacetDome => {
            let mesh = mesh_ref(a)?;
            let height = num(a, 1)?;
            checked_mesh(mesh, MAX_ITEMS)?;
            let mut vertices = mesh.vertices.clone();
            let mut triangles = Vec::with_capacity(mesh.triangles.len() * 3);
            for (index, t) in mesh.triangles.iter().enumerate() {
                if index.is_multiple_of(1024) {
                    cancelled(stop)?;
                }
                let c = corners(mesh, *t)?;
                let nrm = unit(cross(sub(c[1], c[0]), sub(c[2], c[0])))
                    .ok_or("面積が 0 の面があります。")?;
                let center = scaled(add3(add3(c[0], c[1]), c[2]), 1. / 3.);
                let apex = add3(center, scaled(nrm, height));
                let top =
                    u32::try_from(vertices.len()).map_err(|_| "頂点が多すぎます。".to_string())?;
                vertices.push(apex);
                triangles.push([t[0], t[1], top]);
                triangles.push([t[1], t[2], top]);
                triangles.push([t[2], t[0], top]);
            }
            as_mesh(
                Mesh {
                    vertices,
                    triangles,
                },
                stop,
            )
        }
        K::MeshFaceRange => {
            let mesh = mesh_ref(a)?;
            checked_mesh(mesh, MAX_TRIANGLES)?;
            let start = within(
                num(a, 1)?.round(),
                0.,
                1e6,
                "開始番号は 0 以上にしてください。",
            )? as usize;
            let count =
                within(num(a, 2)?.round(), 1., 1e6, "枚数は 1 以上にしてください。")? as usize;
            if start >= mesh.triangles.len() {
                return Err("開始番号がメッシュの面の数を超えています。".into());
            }
            let faces: Vec<[u32; 3]> = mesh
                .triangles
                .iter()
                .skip(start)
                .take(count)
                .copied()
                .collect();
            as_mesh(extract_faces(mesh, &faces)?, stop)
        }
        K::MeshDecimate => {
            let mesh = mesh_ref(a)?;
            let target = if a.len() > 2 { num(a, 2)? } else { 0. };
            let target = within(
                target,
                0.,
                MAX_TRIANGLES as f64,
                "目標面数は 0 以上、上限以下にしてください。",
            )?;
            if target.fract() != 0. {
                return Err("目標面数は整数にしてください。".into());
            }
            let error = if a.len() > 3 { num(a, 3)? } else { 0. };
            let error = within(error, 0., BIG, "許容誤差は 0 以上にしてください。")?;
            if target == 0. {
                if error > 0. {
                    return Err("許容誤差には正の目標面数が必要です。".into());
                }
                as_mesh(decimate(mesh, num(a, 1)?, stop)?, stop)
            } else {
                as_mesh(
                    decimation::reduce(mesh, target as usize, error, stop)?,
                    stop,
                )
            }
        }
        K::MeshRayHits | K::MeshRayFirst | K::MeshRayHit => {
            let mesh = mesh_ref(a)?;
            let origin = pt(a, 1)?;
            let direction = unit(pt(a, 2)?).ok_or("方向が 0 です。向きを指定してください。")?;
            if !finite_coords(origin) {
                return Err("光線の始点が無効です。".into());
            }
            for (index, p) in mesh.vertices.iter().enumerate() {
                if index.is_multiple_of(4096) {
                    cancelled(stop)?;
                }
                if !finite_coords(*p) {
                    return Err("メッシュに無効な頂点座標があります。".into());
                }
            }
            // Ray thresholds and shared-edge deduplication must use distances
            // in model units, independent of the supplied direction length.
            let hits = ray_hits(mesh, origin, direction, true, stop)?;
            match kind {
                K::MeshRayFirst => points_out(
                    hits.into_iter()
                        .take(1)
                        .map(|t| add3(origin, scaled(direction, t)))
                        .collect(),
                ),
                K::MeshRayHit => number(if hits.is_empty() { 0. } else { 1. }),
                _ => points_out(
                    hits.into_iter()
                        .map(|t| add3(origin, scaled(direction, t)))
                        .collect(),
                ),
            }
        }
        K::BrepPlaneSectionApprox => {
            let Some(Value::Brep(brep)) = a.first().copied() else {
                return Err("B-rep を接続してください。".into());
            };
            let origin = pt(a, 1)?;
            let normal = unit(pt(a, 2)?).ok_or("平面の法線が 0 です。")?;
            let mesh = brep.preview();
            checked_mesh(mesh, MAX_FACES)?;
            // The mesh section adapter returns curves only and cannot distinguish
            // a tangent point from a coplanar edge/face. Refuse those ambiguous
            // configurations rather than silently report an empty section.
            for (index, p) in mesh.vertices.iter().enumerate() {
                if index.is_multiple_of(1024) {
                    cancelled(stop)?;
                }
                let d = dot(sub(*p, origin), normal);
                if !d.is_finite() {
                    return Err("平面までの距離が無効です。".into());
                }
                if d.abs() <= crate::kernel_bridge::tol::ABS {
                    return Err("断面平面と表示頂点が許容差内で接触しています。接触点・重複を含む厳密断面は未対応です。".into());
                }
            }
            plane_section(mesh, origin, normal, stop)
        }
        K::MeshInclusion => {
            let mesh = mesh_ref(a)?;
            let origin = pt(a, 1)?;
            let mut inside = 0;
            for direction in INSIDE_RAYS {
                if ray_hits(mesh, origin, direction, false, stop)?.len() % 2 == 1 {
                    inside += 1;
                }
            }
            number(if inside >= 2 { 1. } else { 0. })
        }
        K::MeshPlaneSection => {
            let mesh = mesh_ref(a)?;
            plane_section(mesh, pt(a, 1)?, pt(a, 2)?, stop)
        }
        K::MeshEvalPoint => {
            let mesh = mesh_ref(a)?;
            checked_mesh(mesh, MAX_TRIANGLES)?;
            let face = within(
                num(a, 1)?.round(),
                0.,
                1e6,
                "面の番号は 0 以上にしてください。",
            )? as usize;
            let u = within(num(a, 2)?, 0., 1., "u は 0 〜 1 にしてください。")?;
            let v = within(num(a, 3)?, 0., 1., "v は 0 〜 1 にしてください。")?;
            if u + v > 1. + 1e-12 {
                return Err("u と v の合計は 1 以下にしてください。".into());
            }
            let t = mesh
                .triangles
                .get(face)
                .copied()
                .ok_or("面の番号がメッシュの面の数を超えています。")?;
            let c = corners(mesh, t)?;
            let at = add3(
                c[0],
                add3(scaled(sub(c[1], c[0]), u), scaled(sub(c[2], c[0]), v)),
            );
            point(at)
        }
        K::MeshSupportColumns => {
            let mesh = mesh_ref(a)?;
            let settings = SupportSettings {
                limit_deg: num(a, 1)?,
                gap: num(a, 2)?,
                radius: num(a, 3)?,
                spacing: num(a, 4)?,
                max_columns: within(
                    num(a, 5)?.round(),
                    1.,
                    SUPPORT_MAX_COLUMNS as f64,
                    "柱の本数の上限は 1 〜 300 にしてください。",
                )? as usize,
            };
            as_mesh(support_columns(mesh, &settings, stop)?, stop)
        }
        K::MeshFaceSlope => {
            let mesh = mesh_ref(a)?;
            checked_mesh(mesh, MAX_ITEMS)?;
            let normals = face_normals(mesh, stop)?;
            numbers_out(
                normals
                    .into_iter()
                    .map(|nrm| {
                        if nrm == [0.; 3] {
                            90. // Preserve the fallback for an undefined face normal.
                        } else {
                            // The lateral components retain shallow tilt even when
                            // the normalized Z rounds to exactly +1 or -1.
                            nrm[0].hypot(nrm[1]).atan2(nrm[2]).to_degrees()
                        }
                    })
                    .collect(),
            )
        }
        _ => Err("このノードは未対応です。".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(kind: K, values: &[Value]) -> Result<Vec<Value>, String> {
        let refs: Vec<&Value> = values.iter().collect();
        run_item(kind, &refs, &|| false)
    }
    fn nums(values: &[f64]) -> Vec<Value> {
        values.iter().map(|v| Value::Number(*v)).collect()
    }
    fn near(p: [f64; 3], q: [f64; 3]) -> bool {
        (0..3).all(|k| (p[k] - q[k]).abs() < 1e-9)
    }
    fn scalar(result: Result<Vec<Value>, String>) -> f64 {
        match result.as_deref() {
            Ok([Value::Number(v)]) => *v,
            _ => f64::NAN,
        }
    }
    fn values(result: Result<Vec<Value>, String>) -> Vec<f64> {
        match result {
            Ok(list) => list
                .iter()
                .map(|v| match v {
                    Value::Number(x) => *x,
                    _ => f64::NAN,
                })
                .collect(),
            Err(_) => vec![f64::NAN],
        }
    }
    fn only_point(result: Result<Vec<Value>, String>) -> [f64; 3] {
        match result.as_deref() {
            Ok([Value::Point(p)]) => *p,
            _ => [f64::NAN; 3],
        }
    }
    fn curve_of(v: &Value) -> Option<&Curve> {
        match v {
            Value::Curve(c) => Some(c),
            _ => None,
        }
    }
    fn cube() -> Value {
        Value::Mesh(Arc::new(Mesh {
            vertices: vec![
                [0., 0., 0.],
                [1., 0., 0.],
                [1., 1., 0.],
                [0., 1., 0.],
                [0., 0., 1.],
                [1., 0., 1.],
                [1., 1., 1.],
                [0., 1., 1.],
            ],
            triangles: vec![
                [0, 2, 1],
                [0, 3, 2],
                [4, 5, 6],
                [4, 6, 7],
                [0, 1, 5],
                [0, 5, 4],
                [3, 7, 6],
                [3, 6, 2],
                [0, 4, 7],
                [0, 7, 3],
                [1, 2, 6],
                [1, 6, 5],
            ],
        }))
    }
    fn mesh_of(result: Result<Vec<Value>, String>) -> Option<Arc<Mesh>> {
        match result.as_deref() {
            Ok([Value::Mesh(m)]) => Some(m.clone()),
            _ => None,
        }
    }
    fn pnt(p: [f64; 3]) -> Value {
        Value::Point(p)
    }

    #[test]
    fn every_kind_has_a_spec_and_nothing_else_does() {
        for kind in K::all() {
            assert_eq!(is_kind(*kind), spec(*kind).is_some(), "{kind:?}");
        }
        assert_eq!(KINDS.len(), 45);
        for kind in KINDS {
            assert!(K::all().contains(kind), "{kind:?} missing from all()");
        }
    }

    #[test]
    fn params_pass_values_on() {
        assert_eq!(scalar(run(K::ParamInteger, &nums(&[2.6]))), 3.);
        assert_eq!(scalar(run(K::ParamToggle, &nums(&[1.]))), 1.);
        assert_eq!(scalar(run(K::ParamBoolean, &nums(&[-4.]))), 1.);
        assert_eq!(scalar(run(K::ParamBoolean, &nums(&[0.]))), 0.);
        assert_eq!(
            scalar(run(K::ParamRangeSlider, &nums(&[0.5, 10., 20., 0.]))),
            15.
        );
        assert_eq!(
            scalar(run(K::ParamRangeSlider, &nums(&[0.26, 0., 10., 1.]))),
            3.
        );
        assert!(run(K::ParamRangeSlider, &nums(&[1.5, 0., 10., 0.])).is_err());
        let md = only_point(run(K::ParamMdSlider, &nums(&[0.5, 0.25, 10., 8.])));
        assert!(near(md, [5., 2., 0.]));
        let panel = run(
            K::ParamNumberPanel,
            &nums(&[2., 5., 6., 7., 0., 0., 0., 0., 0.]),
        );
        assert_eq!(values(panel), vec![5., 6.]);
        assert!(
            run(
                K::ParamNumberPanel,
                &nums(&[9., 0., 0., 0., 0., 0., 0., 0., 0.])
            )
            .is_err()
        );
        assert!(run(K::ParamMesh, &nums(&[1.])).is_err());
        assert!(matches!(
            run(K::ParamMesh, &[cube()]).as_deref(),
            Ok([Value::Mesh(_)])
        ));
        assert!(matches!(
            run(K::ParamPoint, &[pnt([1., 2., 3.])]).as_deref(),
            Ok([Value::Point(_)])
        ));
    }

    #[test]
    fn range_slider_keeps_exact_endpoints_and_integer_bounds() {
        let slider =
            |t, lo, hi, integer| scalar(run(K::ParamRangeSlider, &nums(&[t, lo, hi, integer])));
        assert_eq!(slider(0., -0.0, 5., 0.).to_bits(), (-0.0f64).to_bits());
        assert_eq!(slider(1., BIG, 0.00001, 0.), 0.00001);
        assert_eq!(slider(0., 0.2, 2.8, 1.), 1.);
        assert_eq!(slider(1., 0.2, 2.8, 1.), 2.);
        assert_eq!(slider(0., -2.8, -0.2, 1.), -2.);
        assert_eq!(slider(1., -2.8, -0.2, 1.), -1.);
        assert_eq!(slider(0.25, 10., 0., 0.), 7.5);
        assert_eq!(slider(0.5, 3., 3., 1.), 3.);
        for inputs in [
            [0.5, 0.1, 0.9, 1.],
            [0.5, 1.5, 1.5, 1.],
            [0.5, -BIG * 2., 1., 0.],
            [0.5, 0., f64::INFINITY, 0.],
            [f64::NAN, 0., 1., 0.],
        ] {
            assert!(run(K::ParamRangeSlider, &nums(&inputs)).is_err());
        }
        assert!(run(K::ParamRangeSlider, &nums(&[0.5, 0., 1.])).is_err());
        assert!(run(K::ParamMdSlider, &nums(&[0., 0., BIG * 2., 1.])).is_err());
    }

    #[test]
    fn params_numeric_selection_and_empty_panel_are_bounded() {
        let k = K::ParamValueList;
        assert_eq!(scalar(run(k, &nums(&[3., 0., -4., 2., 8.]))), -4.);
        assert_eq!(scalar(run(k, &nums(&[3., 2., -4., 2., 8.]))), 8.);
        assert_eq!(
            scalar(run(k, &nums(&[2., 1., 1., -0.0]))).to_bits(),
            (-0.0f64).to_bits()
        );
        for inputs in [
            vec![0., 0., 4.],
            vec![9., 0., 4.],
            vec![2.5, 0., 4.],
            vec![2., 0.5, 4.],
            vec![2., -1., 4.],
            vec![2., 2., 4.],
            vec![2., 1., 4.],
            vec![1., 0., f64::NAN],
        ] {
            assert!(run(k, &nums(&inputs)).is_err());
        }
        assert!(run(K::ParamNumberPanel, &nums(&[0.])).unwrap().is_empty());
        assert!(run(K::ParamNumberPanel, &nums(&[2., 1.])).is_err());
        assert!(run(K::ParamBoolean, &nums(&[f64::NAN])).is_err());
        assert!(run(K::ParamInteger, &nums(&[BIG * 2.])).is_err());
        assert_eq!(scalar(run(K::ParamInteger, &nums(&[-2.5]))), -3.);
        assert_eq!(scalar(run(K::ParamToggle, &nums(&[0.]))), 0.);
    }

    #[test]
    fn typed_params_reject_wrong_or_missing_values_and_preserve_payloads() {
        let mesh = cube();
        for k in [
            K::ParamMesh,
            K::ParamCurve,
            K::ParamPoint,
            K::ParamVector,
            K::ParamSurface,
            K::ParamSolid,
            K::ParamBrep,
            K::ParamGeometry,
        ] {
            assert!(run(k, &[]).is_err(), "{k:?}");
            assert!(run(k, &nums(&[1.])).is_err(), "{k:?}");
        }
        assert_eq!(only_point(run(K::ParamVector, &[pnt([0.; 3])])), [0.; 3]);
        assert!(run(K::ParamVector, &[pnt([0., f64::NAN, 0.])]).is_err());
        assert!(run(K::ParamGeometry, &[pnt([0., f64::INFINITY, 0.])]).is_err());
        assert!(run(K::ParamSurface, std::slice::from_ref(&mesh)).is_err());
        assert!(run(K::ParamBrep, std::slice::from_ref(&mesh)).is_err());
        let Value::Mesh(original) = &mesh else {
            unreachable!()
        };
        for k in [K::ParamMesh, K::ParamGeometry] {
            let out = run(k, std::slice::from_ref(&mesh)).unwrap();
            let [Value::Mesh(passed)] = out.as_slice() else {
                panic!("mesh type was not retained")
            };
            assert!(Arc::ptr_eq(original, passed));
        }
        let curve = plain_curve(vec![[0.; 3], [1., 0., 0.]], false).unwrap();
        let Value::Curve(original) = &curve else {
            unreachable!()
        };
        for k in [K::ParamCurve, K::ParamGeometry] {
            let out = run(k, std::slice::from_ref(&curve)).unwrap();
            let [Value::Curve(passed)] = out.as_slice() else {
                panic!("curve type was not retained")
            };
            assert!(Arc::ptr_eq(original, passed));
        }
        for (maker, holder, key) in [
            (K::PlaneSurface, K::ParamSurface, "surface"),
            (K::BrepBox, K::ParamSolid, "solid"),
            (K::ExactBox, K::ParamBrep, "brep"),
        ] {
            let mut graph = crate::model::Graph::default();
            let source = graph.add(maker, [0.; 2]).unwrap();
            let typed = graph.add(holder, [0.; 2]).unwrap();
            let generic = graph.add(K::ParamGeometry, [0.; 2]).unwrap();
            graph.connect(source, typed, key).unwrap();
            graph.connect(typed, generic, "geometry").unwrap();
            let result = crate::engine::Evaluator::default().evaluate(&graph, &|| false);
            let source = result.outputs[&source].as_ref().unwrap();
            let typed = result.outputs[&typed].as_ref().unwrap();
            let generic = result.outputs[&generic].as_ref().unwrap();
            assert_eq!(source, typed);
            assert_eq!(typed, generic);
        }
    }

    #[test]
    fn params_defaults_and_numeric_selection_survive_graph_round_trip() {
        let mut graph = crate::model::Graph::default();
        let selection = graph.add(K::ParamValueList, [0.; 2]).unwrap();
        let panel = graph.add(K::ParamNumberPanel, [0.; 2]).unwrap();
        graph
            .node_mut(selection)
            .unwrap()
            .params
            .insert("index".into(), 1.);
        graph
            .node_mut(selection)
            .unwrap()
            .params
            .insert("v2".into(), 47.);
        graph
            .node_mut(panel)
            .unwrap()
            .params
            .insert("count".into(), 0.);
        let json = serde_json::to_string(&graph).unwrap();
        let restored: crate::model::Graph = serde_json::from_str(&json).unwrap();
        restored.validate().unwrap();
        assert_eq!(graph, restored);
        let evaluation = crate::engine::Evaluator::default().evaluate(&restored, &|| false);
        let selected = evaluation.outputs[&selection].as_ref().unwrap();
        assert_eq!(
            selected.branches.values().flatten().collect::<Vec<_>>(),
            vec![&Value::Number(47.)]
        );
        assert_eq!(evaluation.outputs[&panel].as_ref().unwrap().item_count(), 0);
        for k in [
            K::ParamVector,
            K::ParamSurface,
            K::ParamSolid,
            K::ParamBrep,
            K::ParamGeometry,
            K::ParamValueList,
        ] {
            let encoded = serde_json::to_string(&k).unwrap();
            assert_eq!(serde_json::from_str::<K>(&encoded).unwrap(), k);
            assert!(K::all().contains(&k));
        }
    }

    #[test]
    fn connected_integer_cast_accepts_fraction_and_restores_local_default() {
        let mut graph = crate::model::Graph::default();
        let source = graph.add(K::Number, [0.; 2]).unwrap();
        let holder = graph.add(K::ParamInteger, [0.; 2]).unwrap();
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("value".into(), -2.5);
        graph
            .node_mut(holder)
            .unwrap()
            .params
            .insert("value".into(), 7.);
        graph.connect(source, holder, "value").unwrap();
        let mut evaluator = crate::engine::Evaluator::default();
        let wired = evaluator.evaluate(&graph, &|| false);
        assert_eq!(
            wired.outputs[&holder].as_ref().unwrap(),
            &crate::model::Tree::single(Value::Number(-3.))
        );
        graph.disconnect(holder, "value");
        let local = evaluator.evaluate(&graph, &|| false);
        assert_eq!(
            local.outputs[&holder].as_ref().unwrap(),
            &crate::model::Tree::single(Value::Number(7.))
        );
    }

    #[test]
    fn point_parameter_retains_baked_value_and_restores_wire() {
        let mut graph = crate::model::Graph::default();
        let source = graph.add(K::Point, [0.; 2]).unwrap();
        let holder = graph.add(K::ParamPoint, [0.; 2]).unwrap();
        let mut evaluator = crate::engine::Evaluator::default();
        assert!(evaluator.evaluate(&graph, &|| false).outputs[&holder].is_err());
        graph.connect(source, holder, "point").unwrap();
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("x".into(), 2.);
        let live = evaluator.evaluate(&graph, &|| false);
        let original = live.outputs[&holder].as_ref().unwrap().clone();
        graph.bake_node(holder, &original).unwrap();
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("x".into(), 9.);
        let json = serde_json::to_string(&graph).unwrap();
        let mut restored: crate::model::Graph = serde_json::from_str(&json).unwrap();
        restored.validate().unwrap();
        let frozen = evaluator.evaluate(&restored, &|| false);
        assert_eq!(frozen.outputs[&holder].as_ref().unwrap(), &original);
        restored.unbake_node(holder).unwrap();
        assert_eq!(restored.node(holder).unwrap().inputs["point"], source);
        let live = evaluator.evaluate(&restored, &|| false);
        assert_eq!(
            live.outputs[&holder].as_ref().unwrap(),
            &crate::model::Tree::single(pnt([9., 0., 0.]))
        );
    }

    #[test]
    fn display_helpers_draw_lines() {
        let dots = run(K::DisplayDots, &[pnt([1., 1., 1.]), Value::Number(2.)]);
        let dots = dots.unwrap_or_default();
        assert_eq!(dots.len(), 3);
        let first = dots.first().and_then(curve_of).map(|c| c.points.clone());
        assert_eq!(first, Some(vec![[0., 1., 1.], [2., 1., 1.]]));

        let grid = run(K::DisplayGrid, &nums(&[0., 0., 0., 2., 3., 1.]));
        assert_eq!(grid.map(|g| g.len()), Ok(7));

        let frame = run(
            K::DisplayPlaneFrame,
            &[pnt([0., 0., 0.]), pnt([0., 0., 1.]), Value::Number(2.)],
        )
        .unwrap_or_default();
        assert_eq!(frame.len(), 2);
        let square = frame.first().and_then(curve_of);
        assert!(square.is_some_and(|c| c.closed && c.points.len() == 4));
        assert!(
            square.is_some_and(|c| c.points.iter().all(|p| p[2].abs() < 1e-12
                && (p[0].abs() - 1.).abs() < 1e-9
                && (p[1].abs() - 1.).abs() < 1e-9))
        );
        assert!(
            run(
                K::DisplayPlaneFrame,
                &[pnt([0., 0., 0.]), pnt([0., 0., 0.]), Value::Number(2.)]
            )
            .is_err()
        );

        let dim = run(
            K::DisplayLinearDimension,
            &[pnt([0., 0., 0.]), pnt([4., 0., 0.]), Value::Number(1.)],
        )
        .unwrap_or_default();
        assert_eq!(dim.len(), 5);
        let main = dim.get(2).and_then(curve_of).map(|c| c.points.clone());
        assert_eq!(main, Some(vec![[0., -1., 0.], [4., -1., 0.]]));

        let arc = run(
            K::DisplayAngleArc,
            &[
                pnt([0., 0., 0.]),
                pnt([1., 0., 0.]),
                pnt([0., 1., 0.]),
                Value::Number(2.),
            ],
        )
        .unwrap_or_default();
        let arc = arc.first().and_then(curve_of);
        assert!(arc.is_some_and(|c| c.points.len() == 33));
        assert!(arc.is_some_and(|c| c.points.first().is_some_and(|p| near(*p, [2., 0., 0.]))));
        assert!(arc.is_some_and(|c| c.points.last().is_some_and(|p| near(*p, [0., 2., 0.]))));
        assert!(
            run(
                K::DisplayAngleArc,
                &[
                    pnt([0., 0., 0.]),
                    pnt([1., 0., 0.]),
                    pnt([2., 0., 0.]),
                    Value::Number(1.)
                ]
            )
            .is_err()
        );
    }

    #[test]
    fn display_switch_and_needles() {
        let on = run(K::DisplaySwitch, &[pnt([1., 2., 3.]), Value::Number(1.)]);
        assert_eq!(on.map(|v| v.len()), Ok(1));
        let off = run(K::DisplaySwitch, &[pnt([1., 2., 3.]), Value::Number(0.)]);
        assert_eq!(off.map(|v| v.len()), Ok(0));
        let needles = run(K::DisplayMeshNormals, &[cube(), Value::Number(0.5)]);
        assert_eq!(needles.map(|v| v.len()), Ok(8));
    }

    #[test]
    fn mesh_vertex_and_face_queries_on_a_cube() {
        let normals = run(K::MeshVertexNormals, &[cube()]).unwrap_or_default();
        assert_eq!(normals.len(), 8);
        for v in &normals {
            match v {
                Value::Point(p) => assert!((dot(*p, *p).sqrt() - 1.).abs() < 1e-9),
                _ => panic!("not a point"),
            }
        }
        let boundaries = run(K::MeshFaceBoundaries, &[cube()]).unwrap_or_default();
        assert_eq!(boundaries.len(), 12);
        assert!(
            boundaries
                .iter()
                .all(|c| curve_of(c).is_some_and(|c| c.closed && c.points.len() == 3))
        );
        let valence = values(run(K::MeshVertexValence, &[cube()]));
        assert_eq!(valence.len(), 8);
        assert_eq!(valence.iter().sum::<f64>(), 36.);
        let slope = values(run(K::MeshFaceSlope, &[cube()]));
        let count = |target: f64| slope.iter().filter(|s| (**s - target).abs() < 1e-6).count();
        assert_eq!((count(0.), count(90.), count(180.)), (2, 8, 2));
        let p = only_point(run(
            K::MeshEvalPoint,
            &[
                cube(),
                Value::Number(0.),
                Value::Number(0.5),
                Value::Number(0.25),
            ],
        ));
        assert!(near(p, [0.75, 0.5, 0.]));
        assert!(
            run(
                K::MeshEvalPoint,
                &[
                    cube(),
                    Value::Number(0.),
                    Value::Number(0.8),
                    Value::Number(0.8)
                ]
            )
            .is_err()
        );
    }

    #[test]
    fn mesh_edges_and_curvature_on_a_cube() {
        let lengths = values(run(K::MeshEdgeLengths, &[cube()]));
        assert_eq!(lengths.len(), 18);
        let angles = values(run(K::MeshEdgeAngles, &[cube()]));
        assert_eq!(angles.len(), 18);
        let at = |target: f64| {
            angles
                .iter()
                .filter(|s| (**s - target).abs() < 1e-6)
                .count()
        };
        assert_eq!((at(90.), at(0.)), (12, 6));
        let sharp = run(K::MeshSharpEdges, &[cube(), Value::Number(45.)]);
        assert_eq!(sharp.map(|v| v.len()), Ok(12));
        let defect = values(run(K::MeshAngleDefect, &[cube()]));
        assert_eq!(defect.len(), 8);
        assert!((defect.iter().sum::<f64>() - 2. * TAU).abs() < 1e-9);
        let centroid = only_point(run(K::MeshVolumeCentroid, &[cube()]));
        assert!(near(centroid, [0.5, 0.5, 0.5]));
    }

    #[test]
    fn mesh_building_and_editing() {
        let tri = mesh_of(run(
            K::MeshTriangleFrom3,
            &[pnt([0., 0., 0.]), pnt([1., 0., 0.]), pnt([0., 1., 0.])],
        ));
        assert_eq!(tri.map(|m| m.triangles.len()), Some(1));
        assert!(
            run(
                K::MeshTriangleFrom3,
                &[pnt([0., 0., 0.]), pnt([1., 0., 0.]), pnt([2., 0., 0.])]
            )
            .is_err()
        );
        let quad = mesh_of(run(
            K::MeshQuadFrom4,
            &[
                pnt([0., 0., 0.]),
                pnt([1., 0., 0.]),
                pnt([1., 1., 0.]),
                pnt([0., 1., 0.]),
            ],
        ));
        assert_eq!(
            quad.map(|m| (m.vertices.len(), m.triangles.len())),
            Some((4, 2))
        );
        let dome = mesh_of(run(K::MeshFacetDome, &[cube(), Value::Number(0.1)]));
        assert_eq!(
            dome.map(|m| (m.vertices.len(), m.triangles.len())),
            Some((20, 36))
        );
        let part = mesh_of(run(
            K::MeshFaceRange,
            &[cube(), Value::Number(0.), Value::Number(4.)],
        ));
        assert_eq!(part.clone().map(|m| m.triangles.len()), Some(4));
        assert!(part.is_some_and(|m| m.vertices.len() <= 8));
        assert!(
            run(
                K::MeshFaceRange,
                &[cube(), Value::Number(99.), Value::Number(1.)]
            )
            .is_err()
        );
        let same = mesh_of(run(K::MeshDecimate, &[cube(), Value::Number(0.6)]));
        assert_eq!(same.map(|m| m.triangles.len()), Some(12));
        assert!(run(K::MeshDecimate, &[cube(), Value::Number(10.)]).is_err());
    }

    /// A 40 x 40 x 10 mm block: eight vertices and twelve outward triangles.
    fn block() -> Mesh {
        Mesh {
            vertices: vec![
                [0., 0., 0.],
                [40., 0., 0.],
                [40., 40., 0.],
                [0., 40., 0.],
                [0., 0., 10.],
                [40., 0., 10.],
                [40., 40., 10.],
                [0., 40., 10.],
            ],
            triangles: vec![
                [0, 2, 1],
                [0, 3, 2],
                [4, 5, 6],
                [4, 6, 7],
                [0, 1, 5],
                [0, 5, 4],
                [1, 2, 6],
                [1, 6, 5],
                [2, 3, 7],
                [2, 7, 6],
                [3, 0, 4],
                [3, 4, 7],
            ],
        }
    }

    /// Adds a two-triangle board whose underside faces down. Its corner at (10, 10, z) runs
    /// by (dx, 0, dz) along x and by 10 mm along y, so its slope is atan(dz / dx) from horizontal.
    fn add_board(mut m: Mesh, z_at_10: f64, dx: f64, dz: f64) -> Mesh {
        let base = m.vertices.len() as u32;
        let a = [10., 10., z_at_10];
        let b = [a[0] + dx, 10., a[2] + dz];
        let c = [b[0], 20., b[2]];
        let d = [10., 20., z_at_10];
        m.vertices.extend([a, b, c, d]);
        m.triangles.push([base, base + 2, base + 1]);
        m.triangles.push([base, base + 3, base + 2]);
        m
    }

    fn support_run(mesh: Mesh, settings: [f64; 5]) -> Result<Mesh, String> {
        let mut values = vec![Value::Mesh(Arc::new(mesh))];
        values.extend(nums(&settings));
        match run(K::MeshSupportColumns, &values)?.as_slice() {
            [Value::Mesh(m)] => Ok((**m).clone()),
            _ => Err("no mesh".into()),
        }
    }

    #[test]
    fn support_columns_stand_under_a_steep_overhang_and_stop_at_the_floor() {
        // Board inclined 30 degrees from horizontal (5 mm rise per 8.66 mm): an overhang at 45.
        let board_z = |x: f64| 30. + (x - 10.) * 5. / 8.66;
        let centre_x = (10. + 18.66 + 18.66) / 3.;
        let head = board_z(centre_x - 1.) - 0.2;
        let settings = [45., 0.2, 1., 10., 100.];

        // On top of a block: the foot rests on the block top (z = 10).
        let on_block = support_run(add_board(block(), 30., 8.66, 5.), settings).unwrap();
        assert_eq!(
            on_block.vertices.len(),
            18,
            "one column, not one per triangle"
        );
        assert_eq!(on_block.triangles.len(), 32);
        let zs: Vec<f64> = on_block.vertices.iter().map(|p| p[2]).collect();
        let (lo, hi) = (
            zs.iter().copied().fold(f64::INFINITY, f64::min),
            zs.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        );
        assert!((lo - 10.).abs() < 1e-6, "foot at {lo}");
        assert!((hi - head).abs() < 1e-6, "head at {hi}, expected {head}");
        // Stays under the board: no head vertex rises into it.
        for p in on_block
            .vertices
            .iter()
            .filter(|p| (p[2] - hi).abs() < 1e-9)
        {
            assert!(
                board_z(p[0]) - p[2] >= 0.2 - 1e-6,
                "column meets board at {p:?}"
            );
        }
        assert!(
            on_block
                .vertices
                .iter()
                .all(|p| (9.0..=20.).contains(&p[0]) && (9.0..=21.).contains(&p[1]))
        );

        // Floating board with nothing below: the foot reaches the bed (z = 0).
        let floating = support_run(
            add_board(
                Mesh {
                    vertices: vec![],
                    triangles: vec![],
                },
                30.,
                8.66,
                5.,
            ),
            settings,
        )
        .unwrap();
        let low = floating
            .vertices
            .iter()
            .map(|p| p[2])
            .fold(f64::INFINITY, f64::min);
        assert!(low.abs() < 1e-6, "floating column foot at {low}");
    }

    #[test]
    fn support_columns_ignore_shallow_faces_and_reject_bad_settings() {
        // A board inclined 60 degrees from horizontal is not an overhang at 45 degrees.
        let shallow = add_board(block(), 30., 5., 8.66);
        assert!(support_run(shallow, [45., 0.2, 1., 10., 100.]).is_err());
        let steep = add_board(block(), 30., 8.66, 5.);
        assert!(
            support_run(steep.clone(), [45., 0.2, 1., 1., 100.]).is_err(),
            "spacing below diameter"
        );
        assert!(
            support_run(steep.clone(), [45., 0.2, 1., 10., 0.]).is_err(),
            "column cap"
        );
        assert!(
            support_run(steep, [45., -0.5, 1., 10., 100.]).is_err(),
            "negative gap"
        );
    }

    #[test]
    fn rays_inclusion_and_sections() {
        let hits = run(
            K::MeshRayHits,
            &[cube(), pnt([0.25, 0.1, -1.]), pnt([0., 0., 1.])],
        )
        .unwrap_or_default();
        assert_eq!(hits.len(), 2);
        let zs: Vec<f64> = hits
            .iter()
            .map(|v| match v {
                Value::Point(p) => p[2],
                _ => f64::NAN,
            })
            .collect();
        assert!((zs[0] - 0.).abs() < 1e-9 && (zs[1] - 1.).abs() < 1e-9);
        assert!(
            run(
                K::MeshRayHits,
                &[cube(), pnt([0., 0., 0.]), pnt([0., 0., 0.])]
            )
            .is_err()
        );
        assert_eq!(
            scalar(run(K::MeshInclusion, &[cube(), pnt([0.5, 0.5, 0.5])])),
            1.
        );
        assert_eq!(
            scalar(run(K::MeshInclusion, &[cube(), pnt([2., 2., 2.])])),
            0.
        );
        let section = run(
            K::MeshPlaneSection,
            &[cube(), pnt([0., 0., 0.5]), pnt([0., 0., 1.])],
        )
        .unwrap_or_default();
        assert_eq!(section.len(), 1);
        let ring = section.first().and_then(curve_of);
        assert!(ring.is_some_and(|c| c.closed && c.points.len() == 8));
        assert!(ring.is_some_and(|c| c.points.iter().all(|p| (p[2] - 0.5).abs() < 1e-9)));
        let none = run(
            K::MeshPlaneSection,
            &[cube(), pnt([0., 0., 5.]), pnt([0., 0., 1.])],
        );
        assert_eq!(none.map(|v| v.len()), Ok(0));
    }

    #[test]
    fn mesh_ray_hits_do_not_depend_on_direction_length() {
        let mut mesh = cube();
        let Value::Mesh(inner) = &mut mesh else {
            panic!("box mesh expected")
        };
        for p in &mut Arc::make_mut(inner).vertices {
            p[2] *= 0.125;
        }
        for value in [1e-9, 1., 100_000., 1e9] {
            for origin in [-2., -0.00005] {
                let hits = run(
                    K::MeshRayHits,
                    &[
                        mesh.clone(),
                        pnt([0.25, 0.125, origin]),
                        pnt([0., 0., value]),
                    ],
                )
                .unwrap();
                assert!(
                    matches!(
                        hits.as_slice(),
                        [Value::Point(a), Value::Point(b)] if near(*a,[0.25,0.125,0.]) && near(*b,[0.25,0.125,0.125])
                    ),
                    "direction {value}, origin {origin}: {hits:?}"
                );
            }
            // Both faces are triangulated across this diagonal. Hit each face
            // once, in ray order, even when travelling in the reverse direction.
            let hits = run(
                K::MeshRayHits,
                &[mesh.clone(), pnt([0.25, 0.25, 1.]), pnt([0., 0., -value])],
            )
            .unwrap();
            assert!(
                matches!(
                    hits.as_slice(),
                    [Value::Point(a), Value::Point(b)] if near(*a,[0.25,0.25,0.125]) && near(*b,[0.25,0.25,0.])
                ),
                "direction {}: {hits:?}",
                -value
            );
            let miss = run(
                K::MeshRayHits,
                &[mesh.clone(), pnt([0.25, 0.125, -2.]), pnt([0., 0., -value])],
            )
            .unwrap();
            assert!(miss.is_empty());
        }
    }

    #[test]
    fn manual_trigger_counts_presses_and_the_pass_gate_stops_it() {
        let t = |press: f64, pass: f64| scalar(run(K::ManualTrigger, &nums(&[press, pass])));
        assert_eq!(t(0., 1.), 0.);
        assert_eq!(t(3., 1.), 3.);
        assert_eq!(t(3., 0.), 0.);
        assert_eq!(t(2.6, 1.), 3.);
        assert!(run(K::ManualTrigger, &nums(&[-1., 1.])).is_err());
        assert!(run(K::ManualTrigger, &nums(&[TRIGGER_MAX_PRESSES + 1., 1.])).is_err());
    }

    #[test]
    fn timer_counts_whole_intervals_and_stops_at_its_limits() {
        let t = |e: f64, i: f64, run_flag: f64| scalar(run(K::Timer, &nums(&[e, i, run_flag])));
        assert_eq!(t(0., 1., 1.), 0.);
        assert_eq!(t(2.9, 1., 1.), 2.);
        assert_eq!(t(2.9, 1., 0.), 0.);
        assert_eq!(t(1., 0.5, 1.), 2.);
        assert_eq!(t(0.3, 0.1, 1.), 3.);
        assert_eq!(t(8.12, 0.28, 1.), 29.);
        assert_eq!(t(8.11, 0.28, 1.), 28.);
        assert_eq!(t(0.999_999_999_999_999_9, 1., 1.), 0.);
        assert_eq!(t(1.0, 1., 1.), 1.);
        assert_eq!(t(999.999_999_999_999_9, 0.1, 1.), 9_999.);
        assert_eq!(t(1e9, 0.1, 1.), TIMER_MAX_TICKS);
        assert!(run(K::Timer, &nums(&[1., 0.05, 1.])).is_err());
        assert!(run(K::Timer, &nums(&[-1., 1., 1.])).is_err());
        assert!(run(K::Timer, &nums(&[f64::NAN, 1., 1.])).is_err());
    }

    #[test]
    fn invert_maps_zero_to_one_and_anything_else_to_zero() {
        assert_eq!(scalar(run(K::Invert, &nums(&[0.]))), 1.);
        assert_eq!(scalar(run(K::Invert, &nums(&[1.]))), 0.);
        assert_eq!(scalar(run(K::Invert, &nums(&[-4.]))), 0.);
    }

    #[test]
    fn screw_hole_diameter_reads_the_table_and_refuses_other_sizes() {
        let d = |size: f64, kind: f64| scalar(run(K::ScrewHoleDiameter, &nums(&[size, kind])));
        assert_eq!(d(3., 0.), 2.5);
        assert_eq!(d(3., 1.), 4.0);
        assert_eq!(d(2., 0.), 1.6);
        assert_eq!(d(6., 1.), 8.0);
        assert!(run(K::ScrewHoleDiameter, &nums(&[2.5, 0.])).is_err());
        assert!(run(K::ScrewHoleDiameter, &nums(&[1., 0.])).is_err());
        assert!(run(K::ScrewHoleDiameter, &nums(&[7., 0.])).is_err());
        assert!(run(K::ScrewHoleDiameter, &nums(&[3., 2.])).is_err());
    }

    #[test]
    fn new_kinds_keep_their_snake_case_names_for_saved_files() {
        assert_eq!(
            serde_json::to_string(&K::ManualTrigger).unwrap(),
            "\"manual_trigger\""
        );
        assert_eq!(serde_json::to_string(&K::Timer).unwrap(), "\"timer\"");
        assert_eq!(serde_json::to_string(&K::Invert).unwrap(), "\"invert\"");
        assert!(K::all().contains(&K::ManualTrigger));
        assert!(K::all().contains(&K::Timer));
        assert!(K::all().contains(&K::Invert));
        assert!(K::all().contains(&K::ScrewHoleDiameter));
        assert_eq!(
            serde_json::to_string(&K::ScrewHoleDiameter).unwrap(),
            "\"screw_hole_diameter\""
        );
    }
}
