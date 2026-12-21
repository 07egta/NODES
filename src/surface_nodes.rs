//! Node adapters for the mathematical surface kernel. One output per node
//! because the current graph schema has one output per node.
use crate::curve_geometry::{self as cg, CurveGeometry, NurbsCurve, cross, norm, unit};
use crate::curve_nodes::soft_move;
use crate::engine::{as_mesh, cancelled, num, shape};
use crate::model::{DataType as D, NodeKind as K, NodeSpec, Value, g, i, n};
use crate::surface_kernel::{ClosedSolid, ExactSurface, NurbsSurface, Surface, SurfaceValue};
use std::sync::Arc;

pub mod brep_edges;
pub mod divide_surface;

pub const KINDS: &[K] = &[
    K::PlaneSurface,
    K::NurbsPanel,
    K::SurfaceSoftMove,
    K::BilinearSurface,
    K::CylinderSurface,
    K::FrustumSurface,
    K::SphereSurface,
    K::TorusSurface,
    K::EvaluateSurface,
    K::SurfaceDirection,
    K::SurfaceNormalLine,
    K::SurfaceArea,
    K::SurfaceClosestPoint,
    K::SurfaceIsoCurve,
    K::DivideSurface,
    K::SurfaceMesh,
    K::BrepBox,
    K::BrepVolume,
    K::BrepArea,
    K::BrepIntersection,
    K::BrepMove,
    K::BrepFaces,
    K::BrepEdges,
    K::BrepVertices,
    K::BrepMesh,
    K::NurbsVase,
    K::RuledSurface,
    K::SurfaceExtrude,
    K::BrepUnion,
    K::BrepDifference,
    K::BrepOffset,
    K::SurfaceGaussianCurvature,
    K::SurfaceMeanCurvature,
    K::SurfacePrincipalCurvatures,
    K::SurfacePrincipalLines,
    K::SurfaceCurvatureDirections,
    K::SurfacePrincipalTrace,
    K::SurfaceNormalCurvature,
    K::SurfaceGeodesic,
    K::SurfaceUvCondition,
    K::SurfaceInsertKnot,
    K::SurfaceTranspose,
    K::SurfaceDomain,
    K::SurfaceDomainV,
    K::SurfaceFrameAt,
    K::SurfaceClosestDistance,
    K::SurfaceDomainBounds,
    K::SurfacePrincipalDirection,
    K::SurfaceReverseUv,
    K::SurfaceReparameterize,
];
const S: crate::model::InputSpec = g("surface", "曲面", D::Surface);
const B: crate::model::InputSpec = g("solid", "閉じた立体", D::Solid);
const U: crate::model::InputSpec = n("u", "U", 0.5, 0., 1., 0.01);
const V: crate::model::InputSpec = n("v", "V", 0.5, 0., 1., 0.01);
const W: crate::model::InputSpec = n("width", "幅", 40., 0.001, 1e6, 1.);
const DEP: crate::model::InputSpec = n("depth", "奥行", 40., 0.001, 1e6, 1.);
const H: crate::model::InputSpec = n("height", "高さ", 60., 0.001, 1e6, 1.);
const R: crate::model::InputSpec = n("radius", "半径", 20., 0.001, 1e6, 0.5);
macro_rules! spec {
    ($label:literal,$description:literal,$keywords:literal,$out:ident,[$($input:expr),* $(,)?]) => {{
        static SPEC:NodeSpec=NodeSpec{label:$label,category:"精密曲面",description:$description,
            keywords:$keywords,inputs:&[$($input),*],output:D::$out};
        &SPEC
    }};
}
pub fn spec(kind: K) -> &'static NodeSpec {
    match kind {
        K::PlaneSurface => spec!(
            "平面曲面",
            "数学的な長方形の平面。メッシュではありません。",
            "plane surface planar srf 平面",
            Surface,
            [W, DEP]
        ),
        K::NurbsPanel => spec!(
            "NURBS パネル",
            "二次×二次の制御格子。中央制御点の高さで膨らみを調整します。",
            "nurbs bezier surface patch panel 曲面",
            Surface,
            [W, DEP, n("rise", "中央制御点高さ", 20., -1e6, 1e6, 1.)]
        ),
        K::SurfaceSoftMove => spec!(
            "曲面のソフト移動",
            "NURBS または平面上の正規化 UV の点を指定量だけ移動。平面は8×8の制御格子に変換。格子に沿って減衰します。固定層は 0 で自由、1 で外周、2 で接平面、3 で曲率まで保持。閉じた U 継ぎ目は保護します。",
            "soft move edit surface falloff nurbs ソフト変形 制御点 固定",
            Surface,
            [
                S,
                U,
                V,
                soft_move::RADIUS,
                soft_move::DX,
                soft_move::DY,
                soft_move::DZ,
                soft_move::LOCK
            ]
        ),
        K::BilinearSurface => spec!(
            "4点から曲面",
            "4点の制御格子から双一次NURBSを作成。特異な表示面はエラーになります。",
            "four point bilinear nurbs ruled surface 4点",
            Surface,
            [
                g("p00", "P00", D::Point),
                g("p01", "P01", D::Point),
                g("p10", "P10", D::Point),
                g("p11", "P11", D::Point)
            ]
        ),
        K::CylinderSurface => spec!(
            "円筒曲面",
            "解析的な円筒の側面。上下の蓋はありません。",
            "cylinder surface pipe 円筒",
            Surface,
            [R, H]
        ),
        K::FrustumSurface => spec!(
            "円錐台曲面",
            "2つの正の半径と高さを指定する解析側面。蓋なし。",
            "frustum conical surface taper 花器 円錐台",
            Surface,
            [R, n("top", "上半径", 30., 0.001, 1e6, 0.5), H]
        ),
        K::SphereSurface => spec!(
            "球曲面",
            "球の数学的な曲面。閉曲面ですがB-rep立体ではありません。",
            "sphere analytic surface 球",
            Surface,
            [R]
        ),
        K::TorusSurface => spec!(
            "トーラス曲面",
            "大半径が小半径より大きい解析トーラス。",
            "torus analytic surface 円環",
            Surface,
            [
                n("major", "大半径", 35., 0.001, 1e6, 0.5),
                n("minor", "小半径", 8., 0.001, 1e6, 0.5)
            ]
        ),
        K::EvaluateSurface => spec!(
            "曲面上の点",
            "曲面上の点を評価します。UVモード0は正規化0〜1、1は非周期NURBSの元の節点領域。表現できない変換はエラー。解析曲面は両モードとも0〜1。",
            "evaluate surface uv point evalsrf native domain",
            Point,
            [
                S,
                n("u", "U", 0.5, -1e9, 1e9, 0.01),
                n("v", "V", 0.5, -1e9, 1e9, 0.01),
                i("uv_mode", "UV領域 (0:正規化 1:元の節点)", 0., 0., 1.)
            ]
        ),
        K::SurfaceDomain => spec!(
            "曲面のU区間",
            "曲面の元のU区間を始点・終点の2数値で返します。複数出力版ではV区間も別ポートから取得できます。解析曲面は0〜1です。",
            "surface domains surface domain Du native U interval 曲面 U 区間",
            Number,
            [S]
        ),
        K::SurfaceDomainV => spec!(
            "曲面のV区間",
            "曲面の元のV区間を始点・終点の2数値で返します。通常版の単一出力ノード。解析曲面は0〜1です。",
            "surface domain Dv native V interval 曲面 V 区間",
            Number,
            [S]
        ),
        K::SurfaceFrameAt => spec!(
            "曲面の局所座標系",
            "UV点のX/Yで評価し、0:位置、1:単位法線、2:単位U接線、3:単位V接線、4:直交フレームY軸を選択。正規化UV。方向は点型で返します。極などの特異点では位置・定義可能な法線のみ。",
            "surface frame at evaluate surface uv plane normal tangent 局所座標系",
            Point,
            [
                S,
                g("uv", "UV点", D::Point),
                i("output", "出力", 0., 0., 4.)
            ]
        ),
        K::SurfaceDirection => spec!(
            "曲面方向成分",
            "方向 (0:法線 1:U接線 2:V接線) のXYZを点型で返します。接線は正規化UVに対する微分。",
            "surface normal tangent derivative vector",
            Point,
            [S, U, V, i("axis", "方向", 0., 0., 2.)]
        ),
        K::SurfaceNormalLine => spec!(
            "曲面法線の表示",
            "曲面上の点から単位法線方向に線を描きます。",
            "surface normal line 法線",
            Curve,
            [S, U, V, n("length", "表示長", 10., 0.001, 1e6, 0.5)]
        ),
        K::SurfaceGaussianCurvature => spec!(
            "ガウス曲率",
            "正確な二階微分からガウス曲率Kを求めます。特異点・非C2内部ノットはエラー。",
            "surface gaussian curvature K 曲率",
            Number,
            [S, U, V]
        ),
        K::SurfaceMeanCurvature => spec!(
            "平均曲率",
            "法線Su×Svと第二基本形式から平均曲率Hを求めます。外向き球はH=-1/r。",
            "surface mean curvature H 曲率",
            Number,
            [S, U, V]
        ),
        K::SurfacePrincipalCurvatures => spec!(
            "主曲率",
            "符号付き主曲率2値。順序0は従来の符号付き昇順、1は絶対値の大きい順。法線Su×Sv、外向き球は-1/r。",
            "surface principal curvature k1 k2 曲率",
            Number,
            [
                S,
                U,
                V,
                i("order", "順序 (0:符号付き昇順 1:絶対値降順)", 0., 0., 1.)
            ]
        ),
        K::SurfacePrincipalDirection => spec!(
            "主曲率の単位方向",
            "主曲率に対応する2つの単位方向を点型で返します。順序0は符号付き昇順、1は絶対値降順。主曲率が等しい点では方向を定義できません。",
            "principal curvature directions vectors eigenvectors 主曲率方向",
            Point,
            [
                S,
                U,
                V,
                i("order", "順序 (0:符号付き昇順 1:絶対値降順)", 0., 0., 1.)
            ]
        ),
        K::SurfacePrincipalLines => spec!(
            "主曲率方向の表示",
            "最小・最大の主曲率方向を順に2本の線で表示。主曲率が等しい点では方向が定まりません。",
            "surface principal directions curvature lines 主曲率 方向",
            Curve,
            [S, U, V, n("length", "表示の半長", 5., 0.001, 1e6, 0.5)]
        ),
        K::SurfaceCurvatureDirections => spec!(
            "法曲率から方向を求める",
            "目標法曲率になる接線を0〜2本表示。0を指定すると漸近方向。全方向が解になる点では方向を特定できません。",
            "inverse normal curvature asymptotic directions euler 法曲率 漸近方向 接線",
            Curve,
            [
                S,
                U,
                V,
                n("target", "目標法曲率 (1/mm)", 0., -1e9, 1e9, 0.01),
                n("length", "表示の半長", 5., 0.001, 1e6, 0.5)
            ]
        ),
        K::SurfacePrincipalTrace => spec!(
            "主曲率線をたどる",
            "曲面上で符号付き主曲率の小さい側か大きい側を追跡し、折れ線を返します。負の長さで逆向き。許容差は各区間での目安。等曲率点や非C2ノットでは停止します。",
            "principal curvature trace line streamline 曲率線 主曲率 追跡 方向場",
            Curve,
            [
                S,
                U,
                V,
                i("family", "主曲率 (0=小 1=大)", 0., 0., 1.),
                n("length", "追跡距離 (mm)", 30., -1e7, 1e7, 1.),
                n("tolerance", "局所許容差 (mm)", 0.01, 1e-9, 1e3, 0.001)
            ]
        ),
        K::SurfaceNormalCurvature => spec!(
            "法曲率",
            "U接線からの角度で指定した方向の符号付き法曲率。",
            "surface normal curvature Euler 法曲率",
            Number,
            [S, U, V, n("angle", "角度 °", 0., -360., 360., 1.)]
        ),
        K::SurfaceGeodesic => spec!(
            "曲面上の測地線",
            "始点とU接線からの角度で曲面上を直進します。境界までの折れ線を出力。許容差は各区間の目安です。2点間の最短経路探索は行いません。",
            "surface geodesic exponential map 曲面 測地線 平行移動 初期方向",
            Curve,
            [
                S,
                U,
                V,
                n("angle", "始点の角度 (°)", 30., -360., 360., 1.),
                n("length", "追跡距離 (mm)", 30., 1e-6, 1e7, 1.),
                n("tolerance", "局所許容差 (mm)", 0.01, 1e-9, 1e3, 0.001)
            ]
        ),
        K::SurfaceUvCondition => spec!(
            "UVの歪み",
            "正規化UVから曲面への局所的な伸び率の最大と最小の比。1は全方向に同じ伸び率。",
            "surface uv distortion condition number UV 歪み",
            Number,
            [S, U, V]
        ),
        K::SurfaceArea => spec!(
            "曲面積",
            "解析曲面は公式、NURBSはノット区間ごとの適応 Gauss 積分による近似値です。",
            "surface area integrate 面積",
            Number,
            [S, i("steps", "積分精度", 32., 4., 128.)]
        ),
        K::SurfaceClosestPoint => spec!(
            "曲面の最近点",
            "平面・解析曲面は直接計算。NURBSはノット区間ごとの数値探索による近似（大域最適保証なし）。",
            "surface closest point projection 最近点 投影",
            Point,
            [S, g("point", "点", D::Point)]
        ),
        K::SurfaceClosestDistance => spec!(
            "曲面までの最短距離",
            "有限な支持曲面上の最近点までの距離。NURBSは既存の数値探索による候補距離で、大域最適保証なし。トリム付きB-repは未対応。",
            "surface closest point distance projection 距離 最近点",
            Number,
            [S, g("point", "点", D::Point)]
        ),
        K::SurfaceDomainBounds => spec!(
            "曲面のUV領域",
            "U/Vの最小・最大を [Umin,Umax,Vmin,Vmax] で返します。0:評価用の正規化領域、1:非周期NURBSのネイティブノット領域（情報用）。",
            "surface domain uv bounds native knot interval 曲面 領域",
            Number,
            [S, i("mode", "領域 (0:正規化 1:ネイティブ)", 0., 0., 1.)]
        ),
        K::SurfaceInsertKnot => spec!(
            "曲面ノット挿入",
            "NURBSまたは平面に内部ノットを1個挿入。形状を保持し、制御点を増やします。",
            "nurbs surface insert knot refine boehm 節点 ノット",
            Surface,
            [
                S,
                i("axis", "方向 (0:U 1:V)", 0., 0., 1.),
                n("t", "ノット", 0.5, 0., 1., 0.01)
            ]
        ),
        K::SurfaceTranspose => spec!(
            "曲面 U と V の入れ替え",
            "非周期NURBSまたは平面の U と V を入れ替えます。新しい曲面の点は元の曲面の(v, u)に一致し、法線は反転します。回転体と閉じたNURBSは未対応。",
            "surface transpose swap uv 転置 入れ替え",
            Surface,
            [S]
        ),
        K::SurfaceReverseUv => spec!(
            "曲面 UV 反転",
            "平面・非周期NURBSのU/Vを個別に逆向きにします。片軸だけの反転は法線も反転します。回転体と閉じたNURBSは未対応で、近似せずエラーにします。",
            "reverse surface flip surface normal reverse u v uv 曲面 反転 法線",
            Surface,
            [
                S,
                i("reverse_u", "Uを反転 (0/1)", 1., 0., 1.),
                i("reverse_v", "Vを反転 (0/1)", 0., 0., 1.)
            ]
        ),
        K::SurfaceReparameterize => spec!(
            "曲面パラメータを正規化",
            "非周期NURBSのネイティブ節点範囲をU/Vとも0〜1に変換し、制御点・重みを保持します。平面・解析回転体は既に0〜1です。閉じたNURBSは未対応。",
            "reparameterize surface normalize domain uv knot 正規化 再パラメータ化",
            Surface,
            [S]
        ),
        K::SurfaceIsoCurve => spec!(
            "曲面の等値曲線",
            "UまたはVを固定した精密曲線。軸は0/1、表示分割は4〜512の整数。球の極で一点に縮退する曲線はエラー。解析曲面の円弧パラメータは角度と異なります。",
            "iso curve isocurve surface 等値曲線",
            Curve,
            [
                S,
                i("axis", "固定軸 (0:U 1:V)", 0., 0., 1.),
                n("t", "固定値", 0.5, 0., 1., 0.01),
                i("steps", "分割", 48., 4., 512.)
            ]
        ),
        K::DivideSurface => spec!(
            "曲面を点に分割",
            "UV格子をU優先・V内側の順で返します。分割モード0は従来の点数、1は区間数（両端を含む）。出力0:点、1:法線、2:UV、3:単位U軸、4:直交Y軸。Plane型や同時出力ではありません。",
            "divide surface surface frames grid uv normal 点格子",
            Point,
            [
                S,
                i("u_count", "U 数", 8., 1., 32.),
                i("v_count", "V 数", 8., 1., 32.),
                i("segments_mode", "数え方 (0:点 1:区間)", 0., 0., 1.),
                i("output_mode", "出力 (0:点 1:N 2:uv 3:X 4:Y)", 0., 0., 4.)
            ]
        ),
        K::SurfaceMesh => spec!(
            "曲面をメッシュ化",
            "曲面を三角形に近似変換。距離公差・法線角度が0なら従来の固定分割、正なら標本に基づく適応分割（最大偏差の保証ではありません）。",
            "surface mesh tessellation export",
            Mesh,
            [
                S,
                i("u_steps", "U分割", 32., 4., 128.),
                i("v_steps", "V分割", 24., 4., 128.),
                n("chord_tolerance", "距離公差 (0:無効)", 0., 0., 1e6, 0.01),
                n("normal_angle", "法線角度 (度・0:無効)", 0., 0., 90., 1.)
            ]
        ),
        K::BrepBox => spec!(
            "B-rep 箱",
            "8頂点、12稜線、6面の閉じた箱。メッシュとは別の立体です。",
            "brep box solid exact 箱 立体",
            Solid,
            [W, DEP, H]
        ),
        K::BrepVolume => spec!(
            "B-rep 体積",
            "対応する箱立体の体積を寸法から算出します。",
            "brep solid volume 体積",
            Number,
            [B]
        ),
        K::BrepArea => spec!(
            "B-rep 表面積",
            "対応する箱立体の表面積を算出します。",
            "brep solid area 表面積",
            Number,
            [B]
        ),
        K::BrepIntersection => spec!(
            "B-rep 共通部分（箱）",
            "軸平行な箱同士の正の体積を持つ共通部分。空・接触・微小寸法はエラー。",
            "solid intersection boolean brep intersect 積",
            Solid,
            [B, g("other", "もう一つの立体", D::Solid)]
        ),
        K::BrepMove => spec!(
            "B-rep 移動",
            "精密な箱立体を平行移動します。",
            "brep move solid translate 移動",
            Solid,
            [
                B,
                n("x", "X", 10., -1e6, 1e6, 1.),
                n("y", "Y", 0., -1e6, 1e6, 1.),
                n("z", "Z", 0., -1e6, 1e6, 1.)
            ]
        ),
        K::BrepFaces => spec!(
            "B-rep の面",
            "箱の6つの支持平面曲面を外向きの順序で取り出します。",
            "brep faces deconstruct 面",
            Surface,
            [B]
        ),
        K::BrepEdges => spec!(
            "B-rep の稜線",
            "箱の12本の共有稜線を取り出します。",
            "brep edges deconstruct wireframe 稜線",
            Curve,
            [B]
        ),
        K::BrepVertices => spec!(
            "B-rep の頂点",
            "箱の8つの共有頂点を取り出します。",
            "brep vertices deconstruct 頂点",
            Point,
            [B]
        ),
        K::NurbsVase => spec!(
            "NURBS 回転花器",
            "正確な有理円と二次ベジェ断面の回転曲面。中央半径は制御値。開いた側面です。",
            "nurbs vase revolve rational surface 花器 回転",
            Surface,
            [
                R,
                n("middle", "中央制御半径", 36., 0.001, 1e6, 0.5),
                n("top", "上半径", 24., 0.001, 1e6, 0.5),
                H
            ]
        ),
        K::RuledSurface => spec!(
            "線織曲面（2断面）",
            "対応するNURBS断面を正確に直線補間。次数・ノット・重みが一致する全区間に対応。表示点列は形状に影響しません。",
            "ruled surface linear loft 曲面 線織",
            Surface,
            [
                g("a", "断面A", D::Curve),
                g("b", "断面B", D::Curve),
                i("reverse", "Bの方向反転", 0., 0., 1.)
            ]
        ),
        K::SurfaceExtrude => spec!(
            "曲面を押し出す",
            "NURBSまたは点列曲線をZ方向に正確に押し出す線織側面。蓋なし、最大32制御点・次数8。周期・部分曲線は未対応。",
            "extrude surface ruled 押し出し",
            Surface,
            [g("curve", "曲線", D::Curve), H]
        ),
        K::BrepUnion => spec!(
            "B-rep 結合（箱）",
            "軸平行な箱の和が単一の直方体になる場合のみ実行します。",
            "solid union boolean brep 和",
            Solid,
            [B, g("other", "もう一つの立体", D::Solid)]
        ),
        K::BrepDifference => spec!(
            "B-rep 差（箱）",
            "軸平行な箱の差が単一の直方体になる場合のみ実行します。穴や分離はエラー。",
            "solid difference subtract brep 差",
            Solid,
            [B, g("other", "切り取る立体", D::Solid)]
        ),
        K::BrepOffset => spec!(
            "B-rep オフセット（箱）",
            "箱の6支持平面を外向きに移動。負は内側へ。消滅はエラー。",
            "offset brep box オフセット",
            Solid,
            [B, n("distance", "距離", 2., -1e6, 1e6, 0.5)]
        ),
        K::BrepMesh => spec!(
            "B-rep をメッシュ化",
            "閉じた箱の境界を三角形メッシュに変換して書き出せるようにします。",
            "brep mesh tessellate stl export",
            Mesh,
            [B]
        ),
        _ => unreachable!("non-surface node"),
    }
}
// Convert native knots to the existing normalized evaluation contract.
// A multi-span chart is evaluated through native knots by the current kernel.
// Refuse a lossy round trip instead of evaluating a different narrow knot cell.
fn native_evaluation_axis(t: f64, knots: &[f64], p: usize, n: usize) -> Result<f64, String> {
    let (lo, hi) = (knots[p], knots[n]);
    if !(lo..=hi).contains(&t) {
        return Err("U/V が元の節点領域の範囲外です。".into());
    }
    if t == lo {
        return Ok(0.);
    }
    if t == hi {
        return Ok(1.);
    }
    let span = hi - lo;
    let uv = (t - lo) / span;
    if uv > 0. && uv < 1. {
        // The kernel evaluates these full-span Bernstein charts directly
        // in normalized coordinates, without a native round trip.
        if matches!((n, p), (2, 1) | (3, 2)) {
            return Ok(uv);
        }
        // Division and multiplication can round in opposite directions.
        for candidate in [uv, uv.next_down(), uv.next_up()] {
            if candidate > 0. && candidate < 1. && lo + span * candidate == t {
                return Ok(candidate);
            }
        }
    }
    Err("元のUVを正規化領域で安全に表現できません。".into())
}

fn evaluate_point_uv(s: &Surface, u: f64, v: f64, mode: f64) -> Result<[f64; 3], String> {
    let (u, v) = match mode {
        0. => (u, v),
        1. => match s.exact_form()? {
            crate::surface_kernel::ExactSurface::Nurbs {
                nu,
                nv,
                pu,
                pv,
                ku,
                kv,
                ..
            } => (
                native_evaluation_axis(u, &ku, pu, nu)?,
                native_evaluation_axis(v, &kv, pv, nv)?,
            ),
            _ => (u, v),
        },
        _ => return Err("UV領域モードは0または1にしてください。".into()),
    };
    Ok(s.evaluate(u, v)?.point)
}

fn surface<'a>(a: &[&'a Value]) -> Result<&'a Surface, String> {
    match shape(a)? {
        Value::Surface(s) => Ok(s.geometry()),
        _ => Err("曲面を接続してください。".into()),
    }
}
fn solid<'a>(a: &[&'a Value], at: usize) -> Result<&'a ClosedSolid, String> {
    match a.get(at).copied() {
        Some(Value::Solid(s)) => Ok(s.as_ref()),
        _ => Err("B-rep の閉じた立体を接続してください。".into()),
    }
}
fn curve<'a>(a: &[&'a Value], at: usize) -> Result<&'a crate::model::Curve, String> {
    match a.get(at).copied() {
        Some(Value::Curve(c)) => Ok(c.as_ref()),
        _ => Err("曲線を接続してください。".into()),
    }
}
fn point(a: &[&Value], at: usize) -> Result<[f64; 3], String> {
    match a.get(at).copied() {
        Some(Value::Point(p)) => Ok(*p),
        _ => Err("点を接続してください。".into()),
    }
}
fn made(s: Surface, stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    Ok(vec![Value::Surface(Arc::new(SurfaceValue::new(s, stop)?))])
}
fn body(s: ClosedSolid) -> Vec<Value> {
    vec![Value::Solid(Arc::new(s))]
}
// Keep projection validation in the node adapter, not the geometry kernel.
pub(crate) fn checked_closest_point(
    s: &Surface,
    target: [f64; 3],
    stop: &dyn Fn() -> bool,
) -> Result<[f64; 3], String> {
    let p = s.closest_point_cancellable(target, stop)?;
    if p.iter().any(|x| !x.is_finite()) {
        return Err("最近点が有限の座標になりません。".into());
    }
    Ok(p)
}

fn principal_order(a: &[&Value]) -> Result<bool, String> {
    match if a.len() > 3 { num(a, 3)? } else { 0. } {
        0. => Ok(false),
        1. => Ok(true),
        _ => Err("主曲率の順序は0または1にしてください。".into()),
    }
}

// The same permutation is used for signed curvature values and directions.
// Equal absolute values retain signed ascending order deterministically.
fn reverse_principal(order_by_magnitude: bool, principal: [f64; 2]) -> bool {
    order_by_magnitude && principal[1].abs() > principal[0].abs()
}

fn domain_bounds(s: &Surface, mode: f64) -> Result<[[f64; 2]; 2], String> {
    match mode {
        0. => Ok(s.domain()),
        1. => match s.exact_form()? {
            ExactSurface::Nurbs {
                nu,
                nv,
                pu,
                pv,
                ku,
                kv,
                ..
            } => Ok([[ku[pu], ku[nu]], [kv[pv], kv[nv]]]),
            _ => Ok(s.domain()),
        },
        _ => Err("領域モードは0または1にしてください。".into()),
    }
}

fn frame_component(s: &Surface, uv: [f64; 3], mode: f64) -> Result<[f64; 3], String> {
    let (u, v) = (uv[0], uv[1]);
    match mode {
        0. => Ok(s.evaluate(u, v)?.point),
        // A sphere's pole has a well-defined normal even though its UV frame
        // is singular. Preserve that distinction in the independent output.
        1. => s.normal(u, v),
        2. | 3. | 4. => {
            let sample = s.evaluate(u, v)?;
            // Do not invent a tangent frame at a collapsed parameter direction.
            sample.normal()?;
            let x = unit(sample.du)?;
            match mode {
                2. => Ok(x),
                3. => unit(sample.dv),
                _ => unit(cross(s.normal(u, v)?, x)),
            }
        }
        _ => Err("局所座標系の出力は0〜4の整数にしてください。".into()),
    }
}

// The public exact-form boundary only exposes open, clamped NURBS. Do
// not silently convert unsupported periodic or trimmed shapes to a grid.
fn uv_flag(value: f64) -> Result<bool, String> {
    match value {
        0. => Ok(false),
        1. => Ok(true),
        _ => Err("反転の指定は0または1です。".into()),
    }
}

// Preserve every positive knot span and every repeated knot. Refuse mappings
// whose binary64 rounding would change a span materially (or collapse it).
fn check_mapped_spans(
    original: impl Iterator<Item = f64>,
    mapped: &[f64],
    scale: f64,
) -> Result<(), String> {
    for (old, pair) in original.zip(mapped.windows(2)) {
        let expected = old * scale;
        let actual = pair[1] - pair[0];
        if !actual.is_finite()
            || (old == 0. && actual != 0.)
            || (old > 0.
                && (expected <= 0. || actual <= 0. || (actual / expected - 1.).abs() > 1e-10))
        {
            return Err("節点区間を数値精度で保持できません。曲面を変更していません。".into());
        }
    }
    Ok(())
}

fn reverse_knots(knots: &[f64]) -> Result<Vec<f64>, String> {
    let a = *knots.first().ok_or("節点がありません。")?;
    let b = *knots.last().ok_or("節点がありません。")?;
    let result: Vec<_> = knots
        .iter()
        .rev()
        .map(|&k| {
            if k == a {
                b
            } else if k == b {
                a
            } else if k - a <= b - k {
                b - (k - a)
            } else {
                a + (b - k)
            }
        })
        .collect();
    check_mapped_spans(knots.windows(2).rev().map(|w| w[1] - w[0]), &result, 1.)?;
    Ok(result)
}

fn normalize_knots(knots: &[f64]) -> Result<Vec<f64>, String> {
    let a = *knots.first().ok_or("節点がありません。")?;
    let b = *knots.last().ok_or("節点がありません。")?;
    let width = b - a;
    if !width.is_finite() || width <= 0. {
        return Err("節点の範囲が無効です。".into());
    }
    let result: Vec<_> = knots
        .iter()
        .map(|&k| {
            if k == a {
                0.
            } else if k == b {
                1.
            } else {
                (k - a) / width
            }
        })
        .collect();
    check_mapped_spans(knots.windows(2).map(|w| w[1] - w[0]), &result, 1. / width)?;
    Ok(result)
}

fn reverse_uv(
    surface: &Surface,
    reverse_u: bool,
    reverse_v: bool,
    stop: &dyn Fn() -> bool,
) -> Result<Surface, String> {
    cancelled(stop)?;
    if !reverse_u && !reverse_v {
        return Ok(surface.clone());
    }
    let mut form = surface
        .exact_form()
        .map_err(|_| "閉じたNURBSのUV反転は未対応です。近似曲面には変換しません。".to_string())?;
    match &mut form {
        ExactSurface::Plane { origin, u, v } => {
            if reverse_u {
                for (o, d) in origin.iter_mut().zip(u.iter_mut()) {
                    *o += *d;
                    *d = -*d;
                }
            }
            if reverse_v {
                for (o, d) in origin.iter_mut().zip(v.iter_mut()) {
                    *o += *d;
                    *d = -*d;
                }
            }
        }
        ExactSurface::Nurbs {
            nu,
            nv,
            ku,
            kv,
            points,
            weights,
            ..
        } => {
            let (nu, nv) = (*nu, *nv);
            if reverse_u {
                *ku = reverse_knots(ku)?;
                for i in 0..nu / 2 {
                    cancelled(stop)?;
                    for j in 0..nv {
                        let a = i * nv + j;
                        let b = (nu - 1 - i) * nv + j;
                        points.swap(a, b);
                        weights.swap(a, b);
                    }
                }
            }
            if reverse_v {
                *kv = reverse_knots(kv)?;
                for i in 0..nu {
                    cancelled(stop)?;
                    for j in 0..nv / 2 {
                        let a = i * nv + j;
                        let b = i * nv + nv - 1 - j;
                        points.swap(a, b);
                        weights.swap(a, b);
                    }
                }
            }
        }
        _ => return Err("この解析曲面のUV反転は未対応です。近似曲面には変換しません。".into()),
    }
    Surface::from_exact_form(form)
}

fn normalized_uv(surface: &Surface, stop: &dyn Fn() -> bool) -> Result<Surface, String> {
    cancelled(stop)?;
    let mut form = surface
        .exact_form()
        .map_err(|_| "閉じたNURBSのネイティブ節点の正規化は未対応です。".to_string())?;
    if let ExactSurface::Nurbs { ku, kv, .. } = &mut form {
        *ku = normalize_knots(ku)?;
        *kv = normalize_knots(kv)?;
        Surface::from_exact_form(form)
    } else {
        // Analytic primitives already have the normalized external domain.
        Ok(surface.clone())
    }
}

// Identity edits keep the existing preview and exact geometry, including
// periodic primitives whose external domain was already normalized.
fn made_uv_edit(
    a: &[&Value],
    edited: Surface,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    if let Value::Surface(original) = shape(a)?
        && original.geometry() == &edited
    {
        return Ok(vec![Value::Surface(original.clone())]);
    }
    made(edited, stop)
}

pub fn run(kind: K, a: &[&Value], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    match kind {
        K::PlaneSurface => made(Surface::plane(num(a, 0)?, num(a, 1)?)?, stop),
        K::NurbsPanel => made(
            Surface::nurbs(NurbsSurface::panel(num(a, 0)?, num(a, 1)?, num(a, 2)?)?),
            stop,
        ),
        K::SurfaceSoftMove => made(
            surface(a)?.soft_move(num(a, 1)?, num(a, 2)?, soft_move::motion(a, 3)?, stop)?,
            stop,
        ),
        K::BilinearSurface => made(
            Surface::nurbs(NurbsSurface::bilinear(
                point(a, 0)?,
                point(a, 1)?,
                point(a, 2)?,
                point(a, 3)?,
            )?),
            stop,
        ),
        K::CylinderSurface => made(Surface::frustum(num(a, 0)?, num(a, 0)?, num(a, 1)?)?, stop),
        K::FrustumSurface => made(Surface::frustum(num(a, 0)?, num(a, 1)?, num(a, 2)?)?, stop),
        K::SphereSurface => made(Surface::sphere(num(a, 0)?)?, stop),
        K::TorusSurface => made(Surface::torus(num(a, 0)?, num(a, 1)?)?, stop),
        K::EvaluateSurface => Ok(vec![Value::Point(evaluate_point_uv(
            surface(a)?,
            num(a, 1)?,
            num(a, 2)?,
            if a.len() > 3 { num(a, 3)? } else { 0. },
        )?)]),
        K::SurfaceDomain | K::SurfaceDomainV => {
            let [u, v] = surface(a)?.native_domain();
            let interval = if kind == K::SurfaceDomain { u } else { v };
            Ok(interval.into_iter().map(Value::Number).collect())
        }
        K::SurfaceFrameAt => Ok(vec![Value::Point(frame_component(
            surface(a)?,
            point(a, 1)?,
            num(a, 2)?,
        )?)]),
        K::SurfaceDirection => {
            let s = surface(a)?;
            let u = num(a, 1)?;
            let v = num(a, 2)?;
            let p = match num(a, 3)? {
                0. => s.normal(u, v)?,
                1. => s.evaluate(u, v)?.du,
                2. => s.evaluate(u, v)?.dv,
                _ => return Err("曲面方向は0、1、2のいずれかにしてください。".into()),
            };
            Ok(vec![Value::Point(p)])
        }
        K::SurfaceNormalLine => {
            let s = surface(a)?;
            let u = num(a, 1)?;
            let v = num(a, 2)?;
            let l = num(a, 3)?;
            let p = s.evaluate(u, v)?.point;
            let n = s.normal(u, v)?;
            let q = std::array::from_fn(|i| p[i] + l * n[i]);
            Ok(vec![Value::Curve(Arc::new(crate::model::Curve {
                points: vec![p, q],
                closed: false,
                geometry: None,
            }))])
        }
        K::SurfaceGaussianCurvature | K::SurfaceMeanCurvature | K::SurfacePrincipalCurvatures => {
            let result = surface(a)?.curvature(num(a, 1)?, num(a, 2)?, stop)?;
            let values = match kind {
                K::SurfaceGaussianCurvature => vec![result.gaussian],
                K::SurfaceMeanCurvature => vec![result.mean],
                _ => {
                    let mut principal = result.principal;
                    if reverse_principal(principal_order(a)?, principal) {
                        principal.reverse();
                    }
                    principal.to_vec()
                }
            };
            Ok(values.into_iter().map(Value::Number).collect())
        }
        K::SurfacePrincipalDirection => {
            let order = principal_order(a)?;
            let jet = surface(a)?.derivatives2(num(a, 1)?, num(a, 2)?, stop)?;
            let mut directions = jet.principal_directions()?;
            if order && reverse_principal(true, jet.curvature()?.principal) {
                directions.reverse();
            }
            Ok(directions.into_iter().map(Value::Point).collect())
        }
        K::SurfacePrincipalTrace => {
            let family = match num(a, 3)? {
                0. => 0,
                1. => 1,
                _ => return Err("主曲率の選択は 0 または 1 にしてください。".into()),
            };
            Ok(vec![Value::Curve(Arc::new(surface(a)?.trace_principal(
                [num(a, 1)?, num(a, 2)?],
                family,
                num(a, 4)?,
                num(a, 5)?,
                stop,
            )?))])
        }
        K::SurfacePrincipalLines | K::SurfaceCurvatureDirections => {
            let jet = surface(a)?.derivatives2(num(a, 1)?, num(a, 2)?, stop)?;
            let inverse = kind == K::SurfaceCurvatureDirections;
            let length = num(a, if inverse { 4 } else { 3 })?;
            if !(0.001..=1e6).contains(&length) {
                return Err("表示の半長は0.001〜1000000 mmにしてください。".into());
            }
            let p = jet.first.point;
            let directions = if inverse {
                jet.curvature_directions(num(a, 3)?)?
            } else {
                jet.principal_directions()?.to_vec()
            };
            directions
                .into_iter()
                .map(|d| {
                    let lo = std::array::from_fn(|i| (-length).mul_add(d[i], p[i]));
                    let hi = std::array::from_fn(|i| length.mul_add(d[i], p[i]));
                    if lo == hi {
                        return Err("この座標では表示の半長が短すぎます。".into());
                    }
                    let points = vec![lo, hi];
                    let geometry =
                        CurveGeometry::nurbs(NurbsCurve::polyline(points.clone(), false)?);
                    Ok(Value::Curve(Arc::new(crate::model::Curve {
                        points,
                        closed: false,
                        geometry: Some(geometry),
                    })))
                })
                .collect()
        }
        K::SurfaceNormalCurvature => Ok(vec![Value::Number(
            surface(a)?
                .derivatives2(num(a, 1)?, num(a, 2)?, stop)?
                .normal_curvature(num(a, 3)?)?,
        )]),
        K::SurfaceGeodesic => Ok(vec![Value::Curve(Arc::new(surface(a)?.geodesic(
            [num(a, 1)?, num(a, 2)?],
            num(a, 3)?,
            num(a, 4)?,
            num(a, 5)?,
            stop,
        )?))]),
        K::SurfaceUvCondition => Ok(vec![Value::Number(
            surface(a)?.uv_condition(num(a, 1)?, num(a, 2)?)?,
        )]),
        K::SurfaceArea => Ok(vec![Value::Number(
            surface(a)?.area(num(a, 1)? as usize, stop)?,
        )]),
        K::SurfaceClosestPoint => Ok(vec![Value::Point(checked_closest_point(
            surface(a)?,
            point(a, 1)?,
            stop,
        )?)]),
        K::SurfaceClosestDistance => {
            let target = point(a, 1)?;
            let closest = checked_closest_point(surface(a)?, target, stop)?;
            let distance = norm(std::array::from_fn(|i| target[i] - closest[i]));
            if !distance.is_finite() {
                return Err("最近点までの距離が有限値になりません。".into());
            }
            Ok(vec![Value::Number(distance)])
        }
        K::SurfaceDomainBounds => Ok(domain_bounds(surface(a)?, num(a, 1)?)?
            .into_iter()
            .flatten()
            .map(Value::Number)
            .collect()),
        K::SurfaceInsertKnot => made(
            surface(a)?.insert_nurbs_knot(num(a, 1)? == 0., num(a, 2)?, stop)?,
            stop,
        ),
        K::SurfaceTranspose => made(surface(a)?.transposed()?, stop),
        K::SurfaceReverseUv => made_uv_edit(
            a,
            reverse_uv(
                surface(a)?,
                uv_flag(num(a, 1)?)?,
                uv_flag(num(a, 2)?)?,
                stop,
            )?,
            stop,
        ),
        K::SurfaceReparameterize => made_uv_edit(a, normalized_uv(surface(a)?, stop)?, stop),
        K::SurfaceIsoCurve => {
            let constant_u = match num(a, 1)? {
                0. => true,
                1. => false,
                _ => return Err("固定軸は0 (U) または1 (V) にしてください。".into()),
            };
            let steps = num(a, 3)?;
            if !(4. ..=512.).contains(&steps) || steps.fract() != 0. {
                return Err("等値曲線の表示分割数は4〜512の整数にしてください。".into());
            }
            Ok(vec![Value::Curve(Arc::new(surface(a)?.iso_curve(
                constant_u,
                num(a, 2)?,
                steps as usize,
                stop,
            )?))])
        }
        K::DivideSurface => {
            let s = surface(a)?;
            let segments = match if a.len() > 3 { num(a, 3)? } else { 0. } {
                0. => false,
                1. => true,
                _ => return Err("数え方は0または1にしてください。".into()),
            };
            let mode = if a.len() > 4 { num(a, 4)? } else { 0. };
            if !matches!(mode, 0. | 1. | 2. | 3. | 4.) {
                return Err("出力モードは0〜4の整数にしてください。".into());
            }
            let grid_count = |value: f64| -> Result<usize, String> {
                let min = if segments { 1. } else { 2. };
                if !(min..=32.).contains(&value) || value.fract() != 0. {
                    return Err("格子の数を許容範囲内の整数にしてください。".into());
                }
                Ok(value as usize + usize::from(segments))
            };
            let (nu, nv) = (grid_count(num(a, 1)?)?, grid_count(num(a, 2)?)?);
            let mut out = Vec::with_capacity(nu * nv);
            for u in 0..nu {
                for v in 0..nv {
                    cancelled(stop)?;
                    let (uu, vv) = (u as f64 / (nu - 1) as f64, v as f64 / (nv - 1) as f64);
                    let point = match mode {
                        0. => s.evaluate(uu, vv)?.point,
                        1. => s.normal(uu, vv)?,
                        2. => [uu, vv, 0.],
                        3. | 4. => {
                            let z = s.normal(uu, vv)?;
                            let x = cg::unit(s.evaluate(uu, vv)?.du)?;
                            if mode == 3. {
                                x
                            } else {
                                cg::unit(cg::cross(z, x))?
                            }
                        }
                        _ => unreachable!("validated grid output mode"),
                    };
                    out.push(Value::Point(point));
                }
            }
            Ok(out)
        }
        K::SurfaceMesh => {
            let s = surface(a)?;
            let (nu, nv) = (num(a, 1)? as usize, num(a, 2)? as usize);
            let chord = if a.len() > 3 { num(a, 3)? } else { 0. };
            let angle = if a.len() > 4 { num(a, 4)? } else { 0. };
            let mesh = if chord == 0. && angle == 0. {
                s.tessellate(nu, nv, stop)?
            } else {
                s.tessellate_adaptive(nu, nv, chord, angle, stop)?.mesh
            };
            as_mesh(mesh, stop)
        }
        K::BrepBox => Ok(body(ClosedSolid::centered_box(
            num(a, 0)?,
            num(a, 1)?,
            num(a, 2)?,
        )?)),
        K::BrepVolume => Ok(vec![Value::Number(solid(a, 0)?.volume())]),
        K::BrepArea => Ok(vec![Value::Number(solid(a, 0)?.area())]),
        K::BrepIntersection => Ok(body(solid(a, 0)?.intersection(solid(a, 1)?)?)),
        K::BrepMove => Ok(body(solid(a, 0)?.translated([
            num(a, 1)?,
            num(a, 2)?,
            num(a, 3)?,
        ])?)),
        K::BrepFaces => {
            let mut out = Vec::new();
            for f in solid(a, 0)?.brep().shell().faces() {
                out.extend(made(Surface::from_plane(f.surface.support.clone()), stop)?);
            }
            Ok(out)
        }
        K::BrepEdges => {
            let b = solid(a, 0)?.brep();
            Ok(b.edges()
                .iter()
                .map(|e| {
                    Value::Curve(Arc::new(crate::model::Curve {
                        points: e
                            .vertices
                            .iter()
                            .map(|&i| b.vertices()[i].position)
                            .collect(),
                        closed: false,
                        geometry: None,
                    }))
                })
                .collect())
        }
        K::BrepVertices => Ok(solid(a, 0)?
            .brep()
            .vertices()
            .iter()
            .map(|v| Value::Point(v.position))
            .collect()),
        K::NurbsVase => made(
            Surface::nurbs(NurbsSurface::vase(
                num(a, 0)?,
                num(a, 1)?,
                num(a, 2)?,
                num(a, 3)?,
            )?),
            stop,
        ),
        K::RuledSurface => made(
            Surface::nurbs(NurbsSurface::ruled(
                curve(a, 0)?,
                curve(a, 1)?,
                num(a, 2)? != 0.,
            )?),
            stop,
        ),
        K::SurfaceExtrude => {
            let a_curve = curve(a, 0)?;
            let h = num(a, 1)?;
            let mut b = a_curve.clone();
            for p in &mut b.points {
                p[2] += h;
            }
            b.geometry = a_curve
                .geometry
                .as_ref()
                .map(|g| {
                    g.affine(|mut p| {
                        p[2] += h;
                        p
                    })
                })
                .transpose()?;
            made(
                Surface::nurbs(NurbsSurface::ruled(a_curve, &b, false)?),
                stop,
            )
        }
        K::BrepUnion => Ok(body(solid(a, 0)?.union_box(solid(a, 1)?)?)),
        K::BrepDifference => Ok(body(solid(a, 0)?.difference_box(solid(a, 1)?)?)),
        K::BrepOffset => Ok(body(solid(a, 0)?.offset_box(num(a, 1)?)?)),
        K::BrepMesh => Ok(vec![Value::Mesh(solid(a, 0)?.preview().clone())]),
        _ => Err("未対応の曲面ノードです。".into()),
    }
}

#[cfg(test)]
mod uv_edit_precision_tests {
    use super::{normalize_knots, reverse_knots};

    #[test]
    fn native_knot_edits_preserve_multiplicity_and_nonunit_bounds() {
        let original = [-4., -4., -4., -2., -2., 4., 4., 4.];
        let reversed = reverse_knots(&original).unwrap();
        assert_eq!(reversed, vec![-4., -4., -4., 2., 2., 4., 4., 4.]);
        assert_eq!(reverse_knots(&reversed).unwrap(), original);
        assert_eq!(
            normalize_knots(&original).unwrap(),
            vec![0., 0., 0., 0.25, 0.25, 1., 1., 1.]
        );
    }

    #[test]
    fn reject_rounded_away_nonzero_knot_spans() {
        let tiny = 2_f64.powi(-54);
        let near_one = f64::from_bits(1_f64.to_bits() - 1);
        assert!(reverse_knots(&[0., 0., 0., tiny, 1., 1., 1.]).is_err());
        assert!(normalize_knots(&[-1., -1., -1., near_one, 1., 1., 1.]).is_err());
    }
}
