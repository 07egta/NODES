//! Native curve nodes. Single-output adapters for NODES's existing graph and data trees.
//! The geometry module is independent of the renderer. Only explicitly marked preview operations
//! use sampled polylines. Node labels and semantics are original, not GH file compatibility.
use crate::curve_geometry::{
    self as cg, CurveGeometry, InterpolationParameterization, KnotSide, NurbsCurve, Point3,
};
use crate::engine::{cancelled, num};
use crate::model::*;
use std::{f64::consts::TAU, sync::Arc};
pub mod line_plane_event;

/// Identical motion ports and validation on curves and surfaces.
pub(crate) mod soft_move {
    use crate::curve_geometry::control_edit::SoftMove;
    use crate::engine::num;
    use crate::model::{InputSpec, Value, i, n};

    pub const RADIUS: InputSpec = n("radius", "影響半径 (mm)", 40., 1e-6, 1e9, 1.);
    pub const DX: InputSpec = n("dx", "移動 X (mm)", 0., -1e9, 1e9, 0.1);
    pub const DY: InputSpec = n("dy", "移動 Y (mm)", 0., -1e9, 1e9, 0.1);
    pub const DZ: InputSpec = n("dz", "移動 Z (mm)", 5., -1e9, 1e9, 0.1);
    pub const LOCK: InputSpec = i("lock", "境界の固定層 (0〜3)", 1., 0., 3.);

    pub fn motion(a: &[&Value], start: usize) -> Result<SoftMove, String> {
        let layers = num(a, start + 4)?;
        if !(0.0..=3.0).contains(&layers) || layers.fract() != 0. {
            return Err("境界の固定層は 0〜3 の整数を指定してください。".into());
        }
        Ok(SoftMove {
            radius: num(a, start)?,
            delta: [num(a, start + 1)?, num(a, start + 2)?, num(a, start + 3)?],
            locked_layers: layers as usize,
        })
    }
}

type R<T> = Result<T, String>;
const C: InputSpec = g("curve", "曲線", DataType::Curve);
const P: InputSpec = g("points", "点のリスト", DataType::Point);
const A: InputSpec = g("a", "始点 A", DataType::Point);
const B: InputSpec = g("b", "終点 B", DataType::Point);
const D: InputSpec = g("direction", "方向 (XYZ)", DataType::Point);
const T: InputSpec = n("t", "パラメータ (0–1)", 0.5, 0., 1., 0.01);
const T_NATIVE: InputSpec = n("t", "t (正規化/元の区間)", 0.5, -1e9, 1e9, 0.01);
const NATIVE: InputSpec = i("native_domain", "元の区間 t (0:正規化 1:元)", 0., 0., 1.);
const FRAME_MODE: InputSpec = i("frame_mode", "軸 (0:局所 1:Frenet)", 0., 0., 1.);
const DEG: InputSpec = i("degree", "次数", 3., 1., 12.);
const SEG: InputSpec = i("segments", "表示分割", 96., 4., 1024.);
const RAD: InputSpec = n("radius", "半径", 30., 0.000001, 1000000., 0.5);
const LEN: InputSpec = n("length", "長さ", 10., 0., 1000000000., 0.1);
const TOL: InputSpec = n("tolerance", "許容距離", 0.000001, 0.000000001, 1., 0.0001);
macro_rules! spec {
    ($label:literal,$keys:literal,$desc:literal,$out:ident,[$($input:expr),* $(,)?]) => {{
        static S:NodeSpec=NodeSpec {label:$label,category:"曲線",keywords:$keys,description:$desc,
            inputs:&[$($input),*],output:DataType::$out};
        &S
    }}
}
mod primitive_generation;

pub fn is_curve_kind(k: NodeKind) -> bool {
    use NodeKind::*;
    matches!(
        k,
        CurveOffset2d
            | CurveLine
            | CurveLineSdl
            | CurvePolyline
            | CurveCircleCnr
            | CurveCircleThree
            | CurveArc
            | CurveArcThree
            | CurveEllipse
            | CurveSpiral
            | CurveBezier
            | CurveNurbs
            | CurveWeightedNurbs
            | CurveInterpolate
            | CurveLength
            | CurveEvaluate
            | CurveEvaluateLength
            | CurveClosestParameter
            | CurveClosestPoint
            | CurveStart
            | CurveEnd
            | CurveMiddle
            | CurveTangent
            | CurveCurvature
            | CurveTorsion
            | CurveDomain
            | CurveClosed
            | CurveDivide
            | CurveDivideLength
            | CurveSubcurve
            | CurveShatter
            | CurveSoftMove
            | CurveReverse
            | CurveControls
            | CurveWeights
            | CurveKnots
            | CurveDegree
            | CurveInsertKnot
            | CurveReduceKnots
            | CurveOffsetPreview
            | CurveFrameX
            | CurveFrameY
            | CurveLineLine
            | CurveLinePlane
            | CurveExtremes
    ) || primitive_generation::is_kind(k)
}
pub fn is_list_kind(k: NodeKind) -> bool {
    use NodeKind::*;
    matches!(
        k,
        CurvePolyline
            | CurveBezier
            | CurveNurbs
            | CurveWeightedNurbs
            | CurveInterpolate
            | CurveShatter
    )
}
pub fn spec(k: NodeKind) -> &'static NodeSpec {
    use NodeKind::*;
    if primitive_generation::is_kind(k) {
        return primitive_generation::spec(k);
    }
    match k {
        CurveOffset2d => spec!(
            "2Dオフセット",
            "offset 2d planar polyline arc 平面 折れ線 円弧 距離 複数 自己交差",
            "XY平面内の曲線を距離だけオフセットします。正の距離は進行方向の左側（閉じた反時計回りでは内側）、負の距離は右側（外側）です。正確な円・円弧ジオメトリの入力は、半径を距離だけ変えた正確な有理円・円弧として出力します（開いた円弧で距離が半径を越えると、中心の反対側へ同じ向きに移動した半径の絶対値の円弧になります）。それ以外の曲線は折れ線として扱い、外側の角は丸い円弧状に結びますが1度以下の間隔の折れ線に近似します（角の円弧は正確な円弧ジオメトリではありません）。円・円弧以外の正確なNURBSジオメトリの入力は弦誤差が絶対1e-4と広がりの1e-9の大きい方以下になるよう折れ線化します。自己交差は除去します。枚数 n なら距離×1 から距離×n までを順に出力します。0 以外の距離は絶対値 1e-4 以上、入力の隣接間隔と円半径は 1e-5 以上が必要です。閉じた曲線が内側へ寄りすぎて消えた場合やオフセット後の円半径が数値的に0（元の半径の1e-8倍以下）になった場合は出力が空になり、それを超えて1e-5未満の円半径になる場合はエラーにします。",
            Curve,
            [
                C,
                n("distance", "距離（左が正）", 2., -10000., 10000., 0.1),
                i("count", "枚数", 1., 1., 64.)
            ]
        ),
        CurveLine => spec!(
            "直線",
            "line start end",
            "2点を結ぶ正確な直線。",
            Curve,
            [A, B]
        ),
        CurveLineSdl => spec!(
            "直線・方向・長さ",
            "line sdl",
            "始点、方向（点のXYZをベクトルとして扱う）、長さから直線を作る。",
            Curve,
            [A, D, LEN]
        ),
        CurvePolyline => spec!(
            "ポリライン",
            "polyline",
            "枝内の点を順に結ぶ。閉じる場合は1。",
            Curve,
            [P, i("closed", "閉じる", 0., 0., 1.)]
        ),
        CurveCircleCnr => spec!(
            "円・中心・法線",
            "circle cnr",
            "中心、法線（XYZ）、半径で正確な有理円を作る。",
            Curve,
            [
                g("center", "中心", DataType::Point),
                g("normal", "法線 (XYZ)", DataType::Point),
                RAD,
                SEG
            ]
        ),
        CurveCircleThree => spec!(
            "3点円",
            "circle 3pt",
            "3点を通る円。ほぼ一直線の点は拒否。",
            Curve,
            [A, B, g("c", "点 C", DataType::Point), SEG]
        ),
        CurveArc => spec!(
            "円弧 XY",
            "arc",
            "XY平面、中心、開始角と掃引角（度）。正確な有理円弧。",
            Curve,
            [
                g("center", "中心", DataType::Point),
                RAD,
                n("start", "開始角 (度)", 0., -360., 360., 1.),
                n("sweep", "掃引角 (度)", 90., -360., 360., 1.),
                SEG
            ]
        ),
        CurveArcThree => spec!(
            "3点円弧",
            "arc 3pt",
            "AからBを経由してCへ向かう円弧。",
            Curve,
            [A, B, g("c", "終点 C", DataType::Point), SEG]
        ),
        CurveEllipse => spec!(
            "楕円 XY",
            "ellipse",
            "XY平面の正確な有理楕円。",
            Curve,
            [
                g("center", "中心", DataType::Point),
                n("rx", "X 半径", 30., 0.000001, 1000000., 0.5),
                n("ry", "Y 半径", 15., 0.000001, 1000000., 0.5),
                SEG
            ]
        ),
        CurveSpiral => spec!(
            "平面スパイラル",
            "spiral archimedean",
            "半径が線形に変わる解析的らせん（XY）。",
            Curve,
            [
                g("center", "中心", DataType::Point),
                RAD,
                n("change", "半径変化率", 2., -1., 100., 0.1),
                n("turns", "巻数", 3., -30., 30., 0.1),
                SEG
            ]
        ),
        CurveBezier => spec!(
            "Bezier 曲線",
            "bezier control",
            "枝内の制御点からBezier曲線（次数1〜12）。",
            Curve,
            [P, SEG]
        ),
        CurveNurbs => spec!(
            "NURBS 曲線",
            "nurbs b-spline bspline periodic",
            "枝内の制御点、次数。重み1、開いた一様ノットまたは周期一様ノット。",
            Curve,
            [P, DEG, i("periodic", "周期", 0., 0., 1.), SEG]
        ),
        CurveWeightedNurbs => spec!(
            "有理 NURBS",
            "rational nurbs weighted knots",
            "制御点、正の重み、完全ノット列を枝ごとに入力。ノット数=点数+次数+1。",
            Curve,
            [
                P,
                g("weights", "重み", DataType::Number),
                g("knots", "完全ノット列", DataType::Number),
                DEG,
                SEG
            ]
        ),
        CurveInterpolate => spec!(
            "補間曲線",
            "interpolate curve uniform chord centripetal",
            "枝内の点を通過する非周期B-spline（最大128点）。0=一様、1=弦長、2=弦長平方根。",
            Curve,
            [P, DEG, SEG, i("knot_style", "ノット間隔", 1., 0., 2.)]
        ),
        CurveLength => spec!(
            "曲線長",
            "curve length arc length",
            "導関数の数値積分。折れ線入力は線分長の合計。",
            Number,
            [C]
        ),
        CurveEvaluate => spec!(
            "曲線を評価",
            "evaluate curve point on curve",
            "通常は正規化 t=0〜1 の点。元の区間を1にすると、数値入力 t を元の向き付き区間で解釈します。弧長の割合ではありません。",
            Point,
            [C, T_NATIVE, NATIVE]
        ),
        CurveEvaluateLength => spec!(
            "弧長で評価",
            "evaluate length",
            "始点からの弧長 L で点を求めます。N=0 は実寸、N=1 は全長に対する割合0〜1。接線やパラメータは別ノードで取得してください。",
            Point,
            [C, LEN, i("normalized", "N 正規化", 0., 0., 1.)]
        ),
        CurveClosestParameter => spec!(
            "曲線の最近接パラメータ",
            "curve closest parameter",
            "サンプリングと局所最小化による近似値。",
            Number,
            [C, g("point", "検索点", DataType::Point)]
        ),
        CurveClosestPoint => spec!(
            "曲線の最近接点",
            "curve closest point",
            "サンプリングと局所最小化による近似点。",
            Point,
            [C, g("point", "検索点", DataType::Point)]
        ),
        CurveStart => spec!(
            "曲線の始点",
            "start point end points",
            "曲線の始点。",
            Point,
            [C]
        ),
        CurveEnd => spec!("曲線の終点", "end point", "曲線の終点。", Point, [C]),
        CurveMiddle => spec!(
            "曲線の中央・弧長",
            "curve middle midpoint",
            "弧長の半分にある点。",
            Point,
            [C]
        ),
        CurveTangent => spec!(
            "曲線の単位接線",
            "curve tangent",
            "指定 t の単位接線をXYZで返します。元の区間モードでは元のパラメータ t を数値入力します。",
            Point,
            [C, T_NATIVE, NATIVE]
        ),
        CurveCurvature => spec!(
            "曲率",
            "curve curvature",
            "解析導関数から曲率の大きさを求めます。角は片側微分。元の区間モードでは元のパラメータ t を数値入力します。",
            Number,
            [C, T_NATIVE, NATIVE]
        ),
        CurveTorsion => spec!(
            "ねじれ",
            "curve torsion frenet ねじれ 捩れ",
            "曲線のねじれ T を解析的な3階導関数から求めます。滑らかな平面曲線は0。曲率0や非連続な内部ノットはエラー。元の区間モードでは元の t を使います。点 P は曲線を評価ノードで取得します。",
            Number,
            [C, T_NATIVE, NATIVE]
        ),
        CurveDomain => spec!(
            "曲線の元の区間",
            "curve domain",
            "基底の向き付きパラメータ区間の2端を返す。評価ノードは正規化0〜1または元の区間を選択できます。",
            Number,
            [C]
        ),
        CurveClosed => spec!(
            "閉曲線判定",
            "closed curve",
            "両端が一致するか、曲線の接線スケールに対する相対許容差1e-12以内なら1。",
            Number,
            [C]
        ),
        CurveDivide => spec!(
            "曲線を等弧長分割",
            "divide curve",
            "弧長で等分し点を返す。閉曲線の終端は重複させない。",
            Point,
            [C, i("count", "分割数", 10., 1., 512.)]
        ),
        CurveDivideLength => spec!(
            "曲線を長さで分割",
            "divide length",
            "指定弧長ごとの点と開曲線の終点。最大512区間。",
            Point,
            [C, n("step", "間隔", 10., 0.000001, 1000000000., 0.1)]
        ),
        CurveSubcurve => spec!(
            "部分曲線",
            "sub curve trim split",
            "正規化区間を切り出す。基底形状を保持する。",
            Curve,
            [
                C,
                n("start", "開始", 0., 0., 1., 0.01),
                n("end", "終了", 0.5, 0., 1., 0.01),
                SEG
            ]
        ),
        CurveShatter => spec!(
            "曲線を分割",
            "shatter split curve",
            "枝内の正規化パラメータで精密曲線を分割。重複・端点は除き、内部の分割点がなければ元の曲線を保持します。",
            Curve,
            [
                C,
                g("parameters", "分割パラメータ 0–1", DataType::Number),
                SEG
            ]
        ),
        CurveSoftMove => spec!(
            "曲線のソフト移動",
            "soft move edit curve falloff nurbs ソフト変形 制御点 固定",
            "正規化 t の点を指定量だけ移動。制御多角形に沿って減衰します。固定層は 0 で自由、1 で端点、2 で接線、3 で曲率まで保持。完全な周期曲線は端の固定なし。",
            Curve,
            [
                C,
                T,
                soft_move::RADIUS,
                soft_move::DX,
                soft_move::DY,
                soft_move::DZ,
                soft_move::LOCK,
                SEG
            ]
        ),
        CurveReverse => spec!(
            "曲線の向きを反転",
            "reverse curve",
            "精密曲線の向きを反転。表示の順序も反転する。",
            Curve,
            [C]
        ),
        CurveControls => spec!(
            "曲線の制御点",
            "control points",
            "NURBSの元の制御点列（切り出し前の基底）。",
            Point,
            [C]
        ),
        CurveWeights => spec!(
            "曲線の重み",
            "nurbs weights",
            "基底の正規化された有理重み。",
            Number,
            [C]
        ),
        CurveKnots => spec!(
            "曲線のノット",
            "knot vector",
            "基底の完全ノット列。",
            Number,
            [C]
        ),
        CurveDegree => spec!(
            "曲線の次数",
            "degree",
            "NURBSの次数。解析らせんは対象外。",
            Number,
            [C]
        ),
        CurveInsertKnot => spec!(
            "ノット挿入",
            "insert knot",
            "形状を変えずに内部ノットを挿入。周期/切り出し済み基底は非対応。",
            Curve,
            [C, T, SEG]
        ),
        CurveReduceKnots => spec!(
            "公差で曲線を単純化",
            "adaptive rebuild reduce simplify remove knots nurbs ノット削除 制御点削減 再構築 許容差",
            "1〜7 次の両端クランプ NURBS の制御点を削減します。全区間で位置のずれを許容差内に抑え、次数と向きを保ちます。",
            Curve,
            [C, n("tolerance", "許容差 (mm)", 0.01, 0., 1e6, 0.001), SEG]
        ),
        CurveOffsetPreview => spec!(
            "XY 折れ線オフセット（近似）",
            "offset curve preview polyline",
            "距離0では元の曲線を保持する。それ以外は表示点列からXY平面でマイター結合を作る近似。自己交差未検査。",
            Curve,
            [C, n("distance", "左向き距離", 2., -10000., 10000., 0.1)]
        ),
        CurveFrameX => spec!(
            "垂直断面 X 軸",
            "perpendicular frame x frenet normal curvature frame",
            "モード0は従来の局所単位X軸、1は解析微分によるFrenet法線 N。曲率方向が不定の点は1でエラー。元の区間も選択可。平面型やゼロねじれ輸送ではありません。",
            Point,
            [C, T_NATIVE, FRAME_MODE, NATIVE]
        ),
        CurveFrameY => spec!(
            "垂直断面 Y 軸",
            "perpendicular frame y frenet binormal curvature frame",
            "モード0は従来の局所単位Y軸、1はFrenet従法線 B。曲率方向が不定の点は1でエラー。元の区間も選択可。Planeの同時出力ではありません。",
            Point,
            [C, T_NATIVE, FRAME_MODE, NATIVE]
        ),
        CurveLineLine => spec!(
            "線分・線分交点",
            "line line intersection",
            "2本の有限直線の交点。平行・重複は明示エラー。",
            Point,
            [
                g("a", "線分 A", DataType::Curve),
                g("b", "線分 B", DataType::Curve),
                TOL
            ]
        ),
        CurveLinePlane => spec!(
            "線分・平面交点",
            "line plane intersection",
            "有限直線と原点・法線で定義した平面。重複は明示エラー。",
            Point,
            [
                C,
                g("origin", "平面上の点", DataType::Point),
                g("normal", "平面法線 XYZ", DataType::Point),
                TOL
            ]
        ),
        CurveExtremes => spec!(
            "曲線の最高点・最低点",
            "curve extremes highest lowest x-tremez plane normal",
            "Grasshopper 1 Extremes互換: 平面法線方向の最高点(H)と最低点(L)。mode=0/1で選択。mode=2/3はNODES拡張の正規化曲線パラメータ。基準平面は原点と法線で指定。複数同値極値は最小パラメータを採用、全区間平坦時は始点を採用。解析保証は折れ線と低次数非有理NURBSに限り、それ以外は明示エラー。",
            Any,
            [
                C,
                g("origin", "基準平面の原点", DataType::Point),
                g("normal", "基準平面の法線", DataType::Point),
                i("mode", "0:最高点 1:最低点 2:最高t 3:最低t", 0., 0., 3.)
            ]
        ),
        _ => unreachable!("curve node dispatch"),
    }
}
/// Search exact stationary values of the plane-normal height on an admissible
/// piecewise polynomial curve. GH1 only has H/L point outputs; t modes are
/// NODES-specific adapters until the engine exposes two typed output trees.
/// This intentionally does not invoke the bounding-box or general analysis APIs.
fn curve_extremes(
    c: &Curve,
    normal: Point3,
    mode: usize,
    cancel: &dyn Fn() -> bool,
) -> R<Vec<Value>> {
    let normal = cg::unit(normal)?;
    let g = geometry(c)?;
    let nurbs = g
        .as_nurbs()
        .ok_or("Extremes: 非NURBS解析曲線は未対応です。")?;
    let weights = nurbs.weights();
    if weights
        .iter()
        .any(|w| (w - weights[0]).abs() > 1e-12 * weights[0].abs().max(1.))
    {
        return Err("Extremes: 有理NURBSは未対応です（円を含む）。".into());
    }
    if nurbs.degree() > 2 {
        return Err("Extremes: 3次以上の曲線は未対応です。".into());
    }
    if mode > 3 {
        return Err("Extremes: modeは0〜3です。".into());
    }
    // Split at internal knots in the oriented normalized parameter interval.
    // Zero-length spans are discarded; endpoint knots are already in cuts.
    let domain = g.domain();
    let span = domain[1] - domain[0];
    if !span.is_finite() || span == 0. {
        return Err("Extremes: 曲線パラメータ区間が無効です。".into());
    }
    let mut cuts = vec![0., 1.];
    for &k in nurbs.knots() {
        let t = (k - domain[0]) / span;
        if t.is_finite() && t > 0. && t < 1. {
            cuts.push(t);
        }
    }
    cuts.sort_by(f64::total_cmp);
    cuts.dedup();
    let mut candidates = cuts.clone();
    // For degree one the projection is linear per span: extrema only occur
    // at knots. For degree two, the projected derivative is affine per span.
    if nurbs.degree() == 2 {
        for window in cuts.windows(2) {
            cancelled(cancel)?;
            let (a, b) = (window[0], window[1]);
            let width = b - a;
            if width <= 0. {
                continue;
            }
            let t1 = a + width * 0.25;
            let t2 = a + width * 0.75;
            let d1 = cg::dot(g.derivatives(t1)?[1], normal);
            let d2 = cg::dot(g.derivatives(t2)?[1], normal);
            if !d1.is_finite() || !d2.is_finite() {
                return Err("Extremes: 導関数が有限ではありません。".into());
            }
            let slope = (d2 - d1) / (t2 - t1);
            if slope != 0. && slope.is_finite() {
                let zero = t1 - d1 / slope;
                if zero.is_finite() && zero > a && zero < b {
                    candidates.push(zero);
                }
            }
        }
    }
    candidates.sort_by(f64::total_cmp);
    candidates.dedup();
    let mut lo: Option<(f64, f64, Point3)> = None;
    let mut hi: Option<(f64, f64, Point3)> = None;
    for t in candidates {
        cancelled(cancel)?;
        let point = g.point(t)?;
        let height = cg::dot(point, normal);
        if !height.is_finite() {
            return Err("Extremes: 高さが有限ではありません。".into());
        }
        // Earlier t wins ties (including a perfectly flat interval).
        if lo
            .as_ref()
            .is_none_or(|(h, _, _)| height < *h - 1e-12 * h.abs().max(1.))
        {
            lo = Some((height, t, point));
        }
        if hi
            .as_ref()
            .is_none_or(|(h, _, _)| height > *h + 1e-12 * h.abs().max(1.))
        {
            hi = Some((height, t, point));
        }
    }
    let (_, t, p) = if mode == 1 || mode == 3 {
        lo.ok_or("Extremes: 候補点がありません。")?
    } else {
        hi.ok_or("Extremes: 候補点がありません。")?
    };
    Ok(vec![if mode >= 2 {
        Value::Number(t)
    } else {
        Value::Point(p)
    }])
}
fn point(v: &Value) -> R<Point3> {
    match v {
        Value::Point(p) => Ok(*p),
        _ => Err("点を接続してください。".into()),
    }
}
fn arg(a: &[&Value], k: usize) -> R<Point3> {
    point(a.get(k).copied().ok_or("点の入力がありません。")?)
}
fn cv(v: &Value) -> R<&Curve> {
    match v {
        Value::Curve(c) => Ok(c.as_ref()),
        _ => Err("曲線を接続してください。".into()),
    }
}
/// Legacy, mesh-derived, or nonlinearly transformed curves evaluate as piecewise linear curves,
/// never as a recovered smooth NURBS. Use this API for future surface nodes.
pub fn geometry(c: &Curve) -> R<CurveGeometry> {
    match &c.geometry {
        Some(g) => Ok(g.clone()),
        None => Ok(CurveGeometry::nurbs(NurbsCurve::polyline(
            c.points.clone(),
            c.closed,
        )?)),
    }
}
fn curve<'a>(a: &[&'a Value], k: usize) -> R<&'a Curve> {
    cv(a.get(k).copied().ok_or("曲線の入力がありません。")?)
}
fn preview(g: CurveGeometry, seg: usize, cancel: &dyn Fn() -> bool) -> R<Value> {
    let closed = g.closed()?;
    let points = g.preview(seg, cancel)?;
    if points.len() < 2 {
        return Err("曲線の表示点が不足しています。".into());
    }
    Ok(Value::Curve(Arc::new(Curve {
        points,
        closed,
        geometry: Some(g),
    })))
}
fn polyline(points: Vec<Point3>, closed: bool) -> R<Value> {
    if points.len() < 2 || points.windows(2).any(|p| p[0] == p[1]) {
        return Err("曲線には異なる隣接点が必要です。".into());
    }
    let geom = CurveGeometry::nurbs(NurbsCurve::polyline(points.clone(), closed)?);
    let mut points = points;
    if closed && points.first() == points.last() {
        points.pop();
    }
    if points.len() < 2 || closed && points.len() < 3 {
        return Err("閉じたポリラインには3点以上、開いたものには2点以上必要です。".into());
    }
    Ok(Value::Curve(Arc::new(Curve {
        points,
        closed,
        geometry: Some(geom),
    })))
}
fn setting(l: &[&[Value]], k: usize) -> R<f64> {
    l.get(k)
        .and_then(|l| l.first())
        .ok_or("設定がありません。")?
        .number()
}
fn edit_preview_segments(value: f64) -> R<usize> {
    if value.fract() != 0. || !(1. ..=cg::MAX_PREVIEW as f64).contains(&value) {
        return Err("表示分割数は範囲内の整数にしてください。".into());
    }
    Ok(value as usize)
}

fn numbers(l: &[Value]) -> R<Vec<f64>> {
    l.iter().map(Value::number).collect()
}
fn pts(l: &[Value]) -> R<Vec<Point3>> {
    l.iter().map(point).collect()
}
fn guard(out: &[Value]) -> R<()> {
    if out.len() > MAX_ITEMS
        || out
            .iter()
            .map(Value::weight)
            .fold(0usize, usize::saturating_add)
            > MAX_TOTAL_WEIGHT / 2
    {
        Err("曲線の結果が大きすぎます。分割数を減らしてください。".into())
    } else {
        Ok(())
    }
}
pub fn run_list(k: NodeKind, l: &[&[Value]], cancel: &dyn Fn() -> bool) -> R<Vec<Value>> {
    use NodeKind::*;
    cancelled(cancel)?;
    let first = l.first().copied().ok_or("リスト入力がありません。")?;
    // Empty point branches are valid tree data, not failed curve constructions.
    if first.is_empty()
        && matches!(
            k,
            CurvePolyline | CurveBezier | CurveNurbs | CurveWeightedNurbs | CurveInterpolate
        )
    {
        return Ok(Vec::new());
    }
    let out = match k {
        CurvePolyline => {
            let points = pts(first)?;
            let closed = setting(l, 1)? != 0.;
            vec![polyline(points, closed)?]
        }
        CurveBezier => vec![preview(
            CurveGeometry::nurbs(NurbsCurve::bezier(pts(first)?)?),
            setting(l, 1)? as usize,
            cancel,
        )?],
        CurveNurbs => vec![preview(
            CurveGeometry::nurbs(NurbsCurve::uniform(
                pts(first)?,
                setting(l, 1)? as usize,
                setting(l, 2)? != 0.,
            )?),
            setting(l, 3)? as usize,
            cancel,
        )?],
        CurveWeightedNurbs => vec![preview(
            CurveGeometry::nurbs(NurbsCurve::new(
                setting(l, 3)? as usize,
                pts(first)?,
                numbers(l.get(1).ok_or("重みのリストがありません。")?)?,
                numbers(l.get(2).ok_or("ノットのリストがありません。")?)?,
            )?),
            setting(l, 4)? as usize,
            cancel,
        )?],
        CurveInterpolate => {
            // The former three-input adapter used chord length unconditionally.
            let parameterization = if l.len() == 3 {
                InterpolationParameterization::ChordLength
            } else {
                match setting(l, 3)? {
                    0. => InterpolationParameterization::Uniform,
                    1. => InterpolationParameterization::ChordLength,
                    2. => InterpolationParameterization::Centripetal,
                    _ => return Err("ノット間隔は0、1、2から選んでください。".into()),
                }
            };
            vec![preview(
                CurveGeometry::nurbs(NurbsCurve::interpolate_with_parameterization(
                    &pts(first)?,
                    setting(l, 1)? as usize,
                    parameterization,
                    cancel,
                )?),
                setting(l, 2)? as usize,
                cancel,
            )?]
        }
        CurveShatter => {
            if first.is_empty() {
                return Ok(Vec::new());
            }
            let params = l.get(1).ok_or("分割パラメータの入力がありません。")?;
            let mut t = numbers(params)?;
            if t.iter().any(|v| *v < 0. || *v > 1.) {
                return Err("分割パラメータは0〜1にしてください。".into());
            }
            t.extend([0., 1.]);
            t.sort_by(f64::total_cmp);
            t.dedup();
            if t.len() > 513 || first.len().saturating_mul(t.len() - 1) > MAX_ITEMS {
                return Err("分割結果が多すぎます。".into());
            }
            let segments = setting(l, 2)?;
            if segments.fract() != 0. || !(1. ..=cg::MAX_PREVIEW as f64).contains(&segments) {
                return Err(format!(
                    "表示分割数は1〜{}の整数にしてください。",
                    cg::MAX_PREVIEW
                ));
            }
            let seg = segments as usize;
            let mut out = Vec::new();
            let mut weight = 0usize;
            for (index, v) in first.iter().enumerate() {
                cancelled(cancel)?;
                let g = geometry(cv(v)?)?;
                if t.len() == 2 {
                    weight = weight.saturating_add(v.weight());
                    if weight > MAX_TOTAL_WEIGHT / 2 {
                        return Err("分割結果が大きすぎます。".into());
                    }
                    out.push(v.clone());
                    continue;
                }
                for w in t.windows(2) {
                    cancelled(cancel)?;
                    let piece = g.subcurve(w[0], w[1]).map_err(|err| {
                        format!("曲線 {} の分割区間 {}〜{}: {err}", index + 1, w[0], w[1])
                    })?;
                    let result = preview(piece, seg, cancel)?;
                    weight = weight.saturating_add(result.weight());
                    if weight > MAX_TOTAL_WEIGHT / 2 {
                        return Err("分割結果が大きすぎます。".into());
                    }
                    out.push(result);
                }
            }
            out
        }
        _ => return Err("曲線リストノードが無効です。".into()),
    };
    guard(&out)?;
    Ok(out)
}
fn straight(c: &Curve) -> R<(Point3, Point3)> {
    if c.closed {
        return Err("閉曲線は線分ではありません。".into());
    }
    let g = geometry(c)?;
    let n = g.as_nurbs().ok_or("直線だけに対応しています。")?;
    if n.degree() != 1 || n.control_points().len() != 2 {
        return Err("直線だけに対応しています。".into());
    }
    let a = g.point(0.)?;
    let b = g.point(1.)?;
    if cg::norm(cg::sub(b, a)) == 0. {
        return Err("長さゼロの直線です。".into());
    }
    Ok((a, b))
}
fn line_line(a: &Curve, b: &Curve, tol: f64) -> R<Vec<Value>> {
    if !tol.is_finite() || tol < 0. {
        return Err("許容距離は有限の非負値にしてください。".into());
    }
    let (p, p1) = straight(a)?;
    let (q, q1) = straight(b)?;
    let u = cg::sub(p1, p);
    let v = cg::sub(q1, q);
    let w = cg::sub(q, p);
    let lu = cg::norm(u);
    let lv = cg::norm(v);
    let u = cg::unit(u)?;
    let v = cg::unit(v)?;
    let n = cg::cross(u, v);
    let sin = cg::norm(n);
    if sin == 0. {
        return Err("線分は平行または重複しています。単一交点を返せません。".into());
    }
    // Divide by the sine once, not its square: shallow crossings can
    // have a well-defined finite intersection even when sin^2 underflows.
    let normal = n.map(|x| x / sin);
    let s = cg::dot(cg::cross(w, v), normal) / sin;
    let t = cg::dot(cg::cross(w, u), normal) / sin;
    if !s.is_finite() || !t.is_finite() {
        return Err("線分の交差計算が有限ではありません。".into());
    }
    if s < -tol || s > lu + tol || t < -tol || t > lv + tol {
        return Ok(vec![]);
    }
    let x = cg::add(p, cg::scale(u, s.clamp(0., lu)));
    let y = cg::add(q, cg::scale(v, t.clamp(0., lv)));
    let delta = cg::sub(y, x);
    let residual = cg::norm(delta);
    if !residual.is_finite() {
        return Err("線分の交差残差が有限ではありません。".into());
    }
    if residual > tol {
        return Ok(vec![]);
    }
    // Avoid overflowing x+y when both points are far from the origin.
    let hit = cg::add(x, cg::scale(delta, 0.5));
    Ok(vec![Value::Point(hit)])
}
fn line_plane(c: &Curve, origin: Point3, normal: Point3, tol: f64) -> R<Vec<Value>> {
    if !tol.is_finite() || tol < 0. {
        return Err("許容距離は有限の非負値にしてください。".into());
    }
    let (a, b) = straight(c)?;
    let delta = cg::sub(b, a);
    let u = cg::unit(delta)?;
    let n = cg::unit(normal)?;
    let distance = |p| cg::dot(n, cg::sub(p, origin));
    let da = distance(a);
    let db = distance(b);
    if !da.is_finite() || !db.is_finite() {
        return Err("平面との符号付き距離が有限ではありません。".into());
    }
    let hit = if da == 0. && db == 0. {
        return Err("線分が平面に重複しています。".into());
    } else if da == 0. {
        a
    } else if db == 0. {
        b
    } else if da.is_sign_positive() != db.is_sign_positive() {
        // Opposite endpoint signs establish a crossing even for a nearly
        // parallel segment. Scale the distances before summing and evaluate
        // from the closer endpoint to avoid subtracting nearly equal values.
        let scale = da.abs().max(db.abs());
        let wa = da.abs() / scale;
        let wb = db.abs() / scale;
        if wa <= wb {
            cg::add(a, cg::scale(delta, wa / (wa + wb)))
        } else {
            cg::sub(b, cg::scale(delta, wb / (wa + wb)))
        }
    } else {
        // Preserve the existing finite-segment endpoint tolerance, without
        // interpreting an arbitrary small nonzero angle as parallel.
        let den = cg::dot(n, u).abs();
        if den == 0. {
            return if da.abs() <= tol && db.abs() <= tol {
                Err("線分が平面に重複しています。".into())
            } else {
                Ok(vec![])
            };
        }
        let (end, d) = if da.abs() <= db.abs() {
            (a, da)
        } else {
            (b, db)
        };
        if d.abs() / den > tol {
            return Ok(vec![]);
        }
        end
    };
    let residual = distance(hit).abs();
    if !residual.is_finite() || residual > tol {
        return Err("交点の平面残差が許容距離を超えています。".into());
    }
    Ok(vec![Value::Point(hit)])
}
// Local to the XY preview offset; not an intersection-kernel API. Near-zero
// orientation is conservatively classified as contact, since a single output
// polyline cannot represent the topology of a trimmed/split offset.
fn offset_turn(a: Point3, b: Point3, c: Point3) -> i8 {
    let u = cg::sub(b, a);
    let v = cg::sub(c, a);
    let su = u[0].abs().max(u[1].abs());
    let sv = v[0].abs().max(v[1].abs());
    if su == 0. || sv == 0. || !su.is_finite() || !sv.is_finite() {
        return 0;
    }
    let left = (u[0] / su) * (v[1] / sv);
    let right = (u[1] / su) * (v[0] / sv);
    let determinant = left - right;
    // Relative roundoff guard, not a new absolute modelling tolerance.
    let error = 8. * f64::EPSILON * (left.abs() + right.abs());
    if determinant > error {
        1
    } else if determinant < -error {
        -1
    } else {
        0
    }
}

struct OffsetEdgeBounds {
    index: usize,
    low: [f64; 2],
    high: [f64; 2],
}

fn validate_offset_preview(
    source: &[Point3],
    out: &[Point3],
    closed: bool,
    cancel: &dyn Fn() -> bool,
) -> R<()> {
    let n = out.len();
    let edge_count = if closed { n } else { n - 1 };
    let mut edges = Vec::with_capacity(edge_count);
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    let mut widths = [0.; 2];
    for i in 0..edge_count {
        cancelled(cancel)?;
        let j = (i + 1) % n;
        let u = cg::sub(source[j], source[i]);
        let v = cg::sub(out[j], out[i]);
        let direction = cg::unit([u[0], u[1], 0.])?;
        // A mitered edge belongs to its source supporting line and must
        // traverse it forward. A zero or negative projection means it was
        // consumed by neighboring miters, even if the loop still looks simple.
        let advance = cg::dot(direction, v);
        if !advance.is_finite() || advance <= 0. {
            return Err("オフセットで辺が消滅または反転しました。".into());
        }
        let edge = OffsetEdgeBounds {
            index: i,
            low: std::array::from_fn(|k| out[i][k].min(out[j][k])),
            high: std::array::from_fn(|k| out[i][k].max(out[j][k])),
        };
        for k in 0..2 {
            low[k] = low[k].min(edge.low[k]);
            high[k] = high[k].max(edge.high[k]);
            widths[k] += edge.high[k] - edge.low[k];
        }
        edges.push(edge);
    }

    // Adjacent segments may share their joint, but may not retrace each other.
    for i in if closed { 0..n } else { 1..n - 1 } {
        cancelled(cancel)?;
        let a = out[(i + n - 1) % n];
        let b = out[i];
        let c = out[(i + 1) % n];
        if offset_turn(a, b, c) == 0 {
            let u = cg::sub(b, a);
            let v = cg::sub(c, b);
            let u = cg::unit([u[0], u[1], 0.])?;
            let v = cg::unit([v[0], v[1], 0.])?;
            if cg::dot(u, v) < 0. {
                return Err("オフセットで隣接辺が重なりました。".into());
            }
        }
    }

    // Sweep along the axis with lower estimated interval overlap; vertical
    // and horizontal chains both avoid a quadratic all-pairs scan.
    let score = |k: usize| {
        let span = high[k] - low[k];
        if span > 0. {
            widths[k] / span
        } else {
            f64::INFINITY
        }
    };
    let axis = usize::from(score(1) < score(0));
    let other = 1 - axis;
    cancelled(cancel)?;
    edges.sort_unstable_by(|a, b| a.low[axis].total_cmp(&b.low[axis]));
    for (i, a) in edges.iter().enumerate() {
        cancelled(cancel)?;
        for (k, b) in edges[i + 1..].iter().enumerate() {
            if b.low[axis] > a.high[axis] {
                break;
            }
            if k & 255 == 0 {
                cancelled(cancel)?;
            }
            let gap = a.index.abs_diff(b.index);
            if gap == 1 || (closed && gap == edge_count - 1) {
                continue;
            }
            if b.low[other] > a.high[other] || a.low[other] > b.high[other] {
                continue;
            }
            let (p, q) = (out[a.index], out[(a.index + 1) % n]);
            let (r, s) = (out[b.index], out[(b.index + 1) % n]);
            // Inclusive: reject proper crossings, non-adjacent endpoint
            // contacts and collinear overlaps, not the ordinary shared joints.
            if offset_turn(p, q, r) * offset_turn(p, q, s) <= 0
                && offset_turn(r, s, p) * offset_turn(r, s, q) <= 0
            {
                return Err("オフセットで自己交差または自己接触が発生しました。".into());
            }
        }
    }
    Ok(())
}

fn offset(c: &Curve, d: f64, cancel: &dyn Fn() -> bool) -> R<Value> {
    let p = &c.points;
    if !d.is_finite() || p.iter().flatten().any(|x| !x.is_finite()) {
        return Err("オフセットの入力が有限ではありません。".into());
    }
    if p.len() < 2 || c.closed && p.len() < 3 || p.iter().any(|q| (q[2] - p[0][2]).abs() > 1e-8) {
        return Err("XYに平行な平面内の折れ線だけに対応しています。".into());
    }
    let normal = |a: Point3, b: Point3| -> R<Point3> {
        let u = cg::unit(cg::sub(b, a))?;
        Ok([-u[1], u[0], 0.])
    };
    let n = p.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        cancelled(cancel)?;
        let shift = if !c.closed && i == 0 {
            cg::scale(normal(p[0], p[1])?, d)
        } else if !c.closed && i + 1 == n {
            cg::scale(normal(p[n - 2], p[n - 1])?, d)
        } else {
            let a = normal(p[(i + n - 1) % n], p[i])?;
            let b = normal(p[i], p[(i + 1) % n])?;
            let den = 1. + cg::dot(a, b);
            if den < 0.02 {
                return Err("折り返し角でオフセットできません。".into());
            }
            cg::scale(cg::add(a, b), d / den)
        };
        let point = cg::add(p[i], shift);
        if point.iter().any(|x| !x.is_finite()) {
            return Err("オフセットの結果が有限ではありません。".into());
        }
        out.push(point);
    }
    // Leave the zero-distance dispatch/identity contract to #988/#993.
    if d != 0. {
        validate_offset_preview(p, &out, c.closed, cancel)?;
    }
    // Intentionally no smooth geometry: the result is the offset of the sampled polyline,
    // not an exact offset of its source NURBS. The viewer marks the result as a polyline.
    Ok(Value::Curve(Arc::new(Curve {
        points: out,
        closed: c.closed,
        geometry: None,
    })))
}

const MAX_CURVE_DIVISIONS: usize = 512;

fn fixed_length_interval_count(length: f64, step: f64) -> usize {
    if step <= 0. {
        return 0;
    }
    // A positive curve shorter than the requested interval still has one
    // (partial) segment. Compare before division so a tiny ratio cannot
    // underflow to zero and lose both endpoints of an open curve.
    if step >= length {
        return 1;
    }
    let count = (length / step).ceil() as usize;
    if (2..=MAX_CURVE_DIVISIONS + 1).contains(&count) {
        // A quotient that rounds just above an integer can produce an extra
        // end mark. Use the fused length residual to distinguish arithmetic
        // rounding from a real final segment; do not apply a modelling tolerance.
        let remainder = (-(count as f64 - 1.)).mul_add(step, length);
        if remainder.abs() <= f64::EPSILON * length {
            return count - 1;
        }
    }
    count
}

// The legacy point lane and the grouped lanes share the same ordered inverse
// arc-length queries. Do not infer a parameter by projecting a division point
// back onto the curve: self-intersections can have multiple parameters.
fn map_division_samples<T>(
    g: &CurveGeometry,
    k: NodeKind,
    v: f64,
    cancel: &dyn Fn() -> bool,
    mut emit: impl FnMut(f64) -> R<T>,
) -> R<Vec<T>> {
    let tab = g.length_table(cancel)?;
    let len = tab.total();
    let mut cursor = tab.cursor(g);
    if len <= 0. {
        return Err("長さゼロの曲線を分割できません。".into());
    }
    let count = if k == NodeKind::CurveDivide {
        v as usize
    } else {
        fixed_length_interval_count(len, v)
    };
    if count == 0 || count > MAX_CURVE_DIVISIONS {
        return Err("分割数を1〜512にしてください。".into());
    }
    let closed = g.closed()?;
    let mut out = Vec::with_capacity(count + 1);
    for i in 0..=count {
        cancelled(cancel)?;
        if closed && i == count {
            break;
        }
        let s = if i == count {
            len
        } else if k == NodeKind::CurveDivide {
            len * i as f64 / count as f64
        } else {
            (v * i as f64).min(len)
        };
        out.push(emit(cursor.parameter(s, cancel)?)?);
    }
    Ok(out)
}

/// Node-local named output descriptors for grouped curve adapters.
/// IDs 0–3 stay reserved for legacy/XYZ lanes. These are not graph declarations.
pub fn grouped_curve_ports(k: NodeKind) -> Vec<crate::multi_port::OutputPort> {
    use crate::multi_port::{OutputPort, PortId};
    use DataType::{Number, Point};
    let spec: &[(PortId, &'static str, DataType)] = match k {
        NodeKind::CurveDivide | NodeKind::CurveDivideLength => &[
            (4, "Points", Point),
            (5, "Tangents", Point),
            (6, "Parameters", Number),
        ],
        NodeKind::CurveTorsion => &[(4, "Point", Point), (5, "Torsion", Number)],
        _ => &[],
    };
    spec.iter()
        .map(|&(id, label, kind)| OutputPort { id, label, kind })
        .collect()
}

/// Compute the named lanes for a single matched curve/number pair, in descriptor order.
/// Division parameters are native coordinates on the active (possibly reversed) domain.
/// Torsion input remains the existing normalized 0–1 parameter. Vectors use Point values.
/// No partial lanes escape if evaluation or cancellation fails. Kinks/Plane/Data Tree
/// routing are not introduced here; the grouped evaluator must consume these adapters.
pub fn run_grouped_curve_item(
    k: NodeKind,
    a: &[&Value],
    cancel: &dyn Fn() -> bool,
) -> R<Vec<Vec<Value>>> {
    cancelled(cancel)?;
    if a.len() != 2 || grouped_curve_ports(k).is_empty() {
        return Err("未対応の曲線ノード、または入力数が一致しません。".into());
    }
    let g = geometry(curve(a, 0)?)?;
    let v = num(a, 1)?;
    if k == NodeKind::CurveTorsion {
        let point = g.point(v)?;
        let torsion = g.torsion(v)?;
        cancelled(cancel)?;
        return Ok(vec![
            vec![Value::Point(point)],
            vec![Value::Number(torsion)],
        ]);
    }
    if k == NodeKind::CurveDivide && v.fract() != 0. {
        return Err("分割数には整数を指定してください。".into());
    }
    let [lo, hi] = g.domain();
    let samples = map_division_samples(&g, k, v, cancel, |t| {
        let native = if t == 0. {
            lo
        } else if t == 1. {
            hi
        } else {
            (1. - t) * lo + t * hi
        };
        if !native.is_finite() {
            return Err("曲線パラメータが有限値ではありません。".into());
        }
        Ok((g.point(t)?, g.tangent(t)?, native))
    })?;
    let mut points = Vec::with_capacity(samples.len());
    let mut tangents = Vec::with_capacity(samples.len());
    let mut parameters = Vec::with_capacity(samples.len());
    for (p, t, u) in samples {
        points.push(Value::Point(p));
        tangents.push(Value::Point(t));
        parameters.push(Value::Number(u));
    }
    cancelled(cancel)?;
    Ok(vec![points, tangents, parameters])
}
// Optional switches are appended to existing input lists; old calls and saved
// graphs retain their original default behavior.
fn optional_switch(a: &[&Value], at: usize) -> R<bool> {
    if a.len() <= at {
        return Ok(false);
    }
    match num(a, at)? {
        0. => Ok(false),
        1. => Ok(true),
        _ => Err("モードは0または1にしてください。".into()),
    }
}

fn evaluation_parameter(g: &CurveGeometry, a: &[&Value], mode_at: usize) -> R<f64> {
    let t = num(a, 1)?;
    if !optional_switch(a, mode_at)? {
        return Ok(t);
    }
    let [start, end] = g.domain();
    if !t.is_finite() || t < start.min(end) || t > start.max(end) {
        return Err("曲線パラメータが元の区間外です。".into());
    }
    let span = end - start;
    if !span.is_finite() || span == 0. {
        return Err("曲線の元の区間が無効です。".into());
    }
    Ok(((t - start) / span).clamp(0., 1.))
}

// A Frenet frame is defined only at a regular point with nonzero curvature.
// Scale both derivatives before taking the cross product; do not invent a
// normal when the acceleration is indistinguishable from the tangent.
fn frenet_axes(g: &CurveGeometry, t: f64) -> R<[Point3; 2]> {
    let jet = g.derivative_jet(t, 2, KnotSide::Right)?;
    let tangent = cg::unit(jet[1])?;
    let acceleration = cg::unit(jet[2])?;
    let cross = cg::cross(tangent, acceleration);
    if cg::norm(cross) <= 64. * f64::EPSILON {
        return Err("曲率方向が不定のためFrenet軸を計算できません。".into());
    }
    let binormal = cg::unit(cross)?;
    let normal = cg::unit(cg::cross(binormal, tangent))?;
    Ok([normal, binormal])
}

pub fn run_item(k: NodeKind, a: &[&Value], cancel: &dyn Fn() -> bool) -> R<Vec<Value>> {
    use NodeKind::*;
    cancelled(cancel)?;
    if primitive_generation::is_kind(k) {
        return primitive_generation::run(k, a, cancel);
    }
    if k == CurveOffset2d {
        let c = curve(a, 0)?;
        return crate::curve_offset2d::offset_planar(c, num(a, 1)?, num(a, 2)?, cancel);
    }
    let one = match k {
        CurveLine => polyline(vec![arg(a, 0)?, arg(a, 1)?], false)?,
        CurveLineSdl => {
            let p = arg(a, 0)?;
            let q = cg::add(p, cg::scale(cg::unit(arg(a, 1)?)?, num(a, 2)?));
            polyline(vec![p, q], false)?
        }
        CurveCircleCnr => preview(
            CurveGeometry::circle(arg(a, 0)?, arg(a, 1)?, num(a, 2)?)?,
            num(a, 3)? as usize,
            cancel,
        )?,
        CurveCircleThree | CurveArcThree => preview(
            CurveGeometry::through_three(
                arg(a, 0)?,
                arg(a, 1)?,
                arg(a, 2)?,
                k == CurveCircleThree,
            )?,
            num(a, 3)? as usize,
            cancel,
        )?,
        CurveArc => {
            let r = num(a, 1)?;
            if r <= 0. {
                return Err("半径は正の値にしてください。".into());
            }
            preview(
                CurveGeometry::arc(
                    arg(a, 0)?,
                    [r, 0., 0.],
                    [0., r, 0.],
                    num(a, 2)?.to_radians(),
                    num(a, 3)?.to_radians(),
                )?,
                num(a, 4)? as usize,
                cancel,
            )?
        }
        CurveEllipse => preview(
            CurveGeometry::arc(
                arg(a, 0)?,
                [num(a, 1)?, 0., 0.],
                [0., num(a, 2)?, 0.],
                0.,
                TAU,
            )?,
            num(a, 3)? as usize,
            cancel,
        )?,
        CurveSpiral => {
            let r = num(a, 1)?;
            preview(
                CurveGeometry::helix(
                    arg(a, 0)?,
                    [r, 0., 0.],
                    [0., r, 0.],
                    [0.; 3],
                    num(a, 3)?,
                    num(a, 2)?,
                )?,
                num(a, 4)? as usize,
                cancel,
            )?
        }
        CurveLineLine => return line_line(curve(a, 0)?, curve(a, 1)?, num(a, 2)?),
        CurveLinePlane => return line_plane(curve(a, 0)?, arg(a, 1)?, arg(a, 2)?, num(a, 3)?),
        CurveExtremes => {
            let raw_mode = num(a, 3)?;
            if !raw_mode.is_finite() || raw_mode.fract() != 0. || !(0.0..=3.0).contains(&raw_mode) {
                return Err("Extremes: modeは0〜3の整数です。".into());
            }
            // Origin shifts all projected heights equally; it cannot change the extrema.
            let _origin = arg(a, 1)?;
            return curve_extremes(curve(a, 0)?, arg(a, 2)?, raw_mode as usize, cancel);
        }
        CurveOffsetPreview => {
            let c = curve(a, 0)?;
            let distance = num(a, 1)?;
            if distance == 0. {
                Value::clone(a[0])
            } else {
                offset(c, distance, cancel)?
            }
        }
        CurveSoftMove => {
            let g = curve(a, 0)?
                .geometry
                .as_ref()
                .ok_or("NURBS の形状を持つ曲線を接続してください。")?;
            preview(
                g.soft_move(num(a, 1)?, soft_move::motion(a, 2)?, cancel)?,
                num(a, 7)? as usize,
                cancel,
            )?
        }
        CurveReverse => {
            let c = curve(a, 0)?;
            let mut pts = c.points.clone();
            if c.closed && pts.len() > 1 {
                pts[1..].reverse();
            } else {
                pts.reverse();
            }
            Value::Curve(Arc::new(Curve {
                points: pts,
                closed: c.closed,
                geometry: c.geometry.as_ref().map(CurveGeometry::reversed),
            }))
        }
        _ => {
            let c = curve(a, 0)?;
            let g = geometry(c)?;
            match k {
                CurveReduceKnots => {
                    let (reduced, _) = g.reduce_knots(num(a, 1)?, cancel)?;
                    preview(reduced, num(a, 2)? as usize, cancel)?
                }
                CurveLength => Value::Number(g.length_value(cancel)?),
                CurveEvaluate => Value::Point(g.point(evaluation_parameter(&g, a, 2)?)?),
                CurveEvaluateLength | CurveMiddle => {
                    let tab = g.length_table(cancel)?;
                    let len = if k == CurveMiddle {
                        tab.total() / 2.
                    } else {
                        let length = num(a, 1)?;
                        if optional_switch(a, 2)? {
                            if !(0. ..=1.).contains(&length) {
                                return Err("正規化弧長 L は0〜1にしてください。".into());
                            }
                            length * tab.total()
                        } else {
                            length
                        }
                    };
                    Value::Point(g.point(tab.parameter(&g, len, cancel)?)?)
                }
                CurveClosestParameter | CurveClosestPoint => {
                    let t = g.closest_parameter(arg(a, 1)?, cancel)?;
                    if k == CurveClosestParameter {
                        Value::Number(t)
                    } else {
                        Value::Point(g.point(t)?)
                    }
                }
                CurveStart => Value::Point(g.point(0.)?),
                CurveEnd => Value::Point(g.point(1.)?),
                CurveTangent => Value::Point(g.tangent(evaluation_parameter(&g, a, 2)?)?),
                CurveCurvature => Value::Number(g.curvature(evaluation_parameter(&g, a, 2)?)?),
                CurveTorsion => Value::Number(g.torsion(evaluation_parameter(&g, a, 2)?)?),
                CurveDomain => return Ok(g.domain().into_iter().map(Value::Number).collect()),
                CurveClosed => Value::Number(if g.closed()? { 1. } else { 0. }),
                CurveDivide | CurveDivideLength => {
                    return map_division_samples(&g, k, num(a, 1)?, cancel, |t| {
                        Ok(Value::Point(g.point(t)?))
                    });
                }
                CurveSubcurve => preview(
                    g.subcurve(num(a, 1)?, num(a, 2)?)?,
                    edit_preview_segments(num(a, 3)?)?,
                    cancel,
                )?,
                CurveControls | CurveWeights | CurveKnots | CurveDegree | CurveInsertKnot => {
                    let n = g
                        .as_nurbs()
                        .ok_or("NURBS基底を持つ曲線だけに対応しています。")?;
                    match k {
                        CurveControls => {
                            return Ok(n.control_points().into_iter().map(Value::Point).collect());
                        }
                        CurveWeights => {
                            return Ok(n.weights().into_iter().map(Value::Number).collect());
                        }
                        CurveKnots => {
                            return Ok(n.knots().iter().copied().map(Value::Number).collect());
                        }
                        CurveDegree => Value::Number(n.degree() as f64),
                        _ => {
                            if g.domain() != n.domain() {
                                return Err(
                                    "部分曲線または反転曲線へのノット挿入は未対応です。".into()
                                );
                            }
                            let [lo, hi] = n.domain();
                            let t = num(a, 1)?;
                            preview(
                                CurveGeometry::nurbs(n.insert_knot(lo + (hi - lo) * t)?),
                                num(a, 2)? as usize,
                                cancel,
                            )?
                        }
                    }
                }
                CurveFrameX | CurveFrameY => {
                    let t = evaluation_parameter(&g, a, 3)?;
                    if optional_switch(a, 2)? {
                        let [normal, binormal] = frenet_axes(&g, t)?;
                        Value::Point(if k == CurveFrameX { normal } else { binormal })
                    } else {
                        let z = g.tangent(t)?;
                        let helper = if z[2].abs() < 0.9 {
                            [0., 0., 1.]
                        } else {
                            [1., 0., 0.]
                        };
                        let x = cg::unit(cg::cross(helper, z))?;
                        Value::Point(if k == CurveFrameX { x } else { cg::cross(z, x) })
                    }
                }
                _ => return Err("リスト評価が必要な曲線ノードです。".into()),
            }
        }
    };
    Ok(vec![one])
}

#[cfg(test)]
mod analytic_intersection_regressions {
    use super::*;

    fn segment(a: Point3, b: Point3) -> Curve {
        Curve {
            points: vec![a, b],
            closed: false,
            geometry: None,
        }
    }

    #[test]
    fn shallow_line_and_plane_crossings_keep_the_interior_root() {
        let a = segment([0., 0., 0.], [1., 0., 0.]);
        for exponent in (1..=950).step_by(7) {
            let h = 2.0_f64.powi(-exponent);
            let b = segment([0., -h, 0.], [1., h, 0.]);
            let hits = line_line(&a, &b, 1e-12).unwrap();
            assert_eq!(hits.len(), 1);
            let Value::Point(p) = hits[0] else {
                panic!("expected a point");
            };
            assert!((p[0] - 0.5).abs() <= 1e-12);
            assert!(p[1].abs() <= h * 1e-12);
            assert_eq!(p[2], 0.);
            let hits = line_plane(&b, [0.; 3], [0., 1., 0.], 1e-12).unwrap();
            assert_eq!(hits, vec![Value::Point([0.5, 0., 0.])]);
        }
    }

    #[test]
    fn line_plane_endpoint_overlap_and_disjoint_controls() {
        let normal = [0., 0., 1.];
        let tol = 1e-9;
        let a = segment([0.; 3], [1., 0., 1.]);
        assert_eq!(
            line_plane(&a, [0.; 3], normal, tol).unwrap(),
            vec![Value::Point([0.; 3])]
        );
        let coplanar = segment([0.; 3], [1., 0., 0.]);
        assert!(line_plane(&coplanar, [0.; 3], normal, tol).is_err());
        let disjoint = segment([0., 0., 1.], [1., 0., 2.]);
        assert!(
            line_plane(&disjoint, [0.; 3], normal, tol)
                .unwrap()
                .is_empty()
        );
        let near = segment([0., 0., 1e-10], [0., 0., 1.]);
        assert_eq!(
            line_plane(&near, [0.; 3], normal, tol).unwrap(),
            vec![Value::Point([0., 0., 1e-10])]
        );
    }

    #[test]
    fn line_line_midpoint_does_not_overflow_at_large_coordinates() {
        let s = 1e308;
        let a = segment([s, -1., 0.], [s, 1., 0.]);
        let b = segment([s, 0., -1.], [s, 0., 1.]);
        assert_eq!(
            line_line(&a, &b, 1e-12).unwrap(),
            vec![Value::Point([s, 0., 0.])]
        );
        let parallel = segment([s, -1., 1.], [s, 1., 1.]);
        assert!(line_line(&a, &parallel, 1e-12).is_err());
    }
}
