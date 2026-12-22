//! Nodes for exact NURBS / B-rep / T-spline (SubD) modelling on the SolidCraft kernel
//! (through `kernel_bridge` and `subd`). Grasshopper/Rhino names are search keywords; labels
//! are Japanese. Inputs are few, with defaults that give a useful result straight away.
use crate::engine::{Evaluation, as_mesh, as_shared_mesh, cancelled, node_inputs, num};
use crate::kernel_bridge::{self as kb, Bool, BrepValue};
use crate::kernel_ops as ko;
use crate::model::{DataType as D, Node, NodeKind as K, NodeSpec, Tree, Value, g, i, n};
use crate::subd::Cage;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;

pub const KINDS: &[K] = &[
    K::ExactBox,
    K::ExactCylinder,
    K::ExactSphere,
    K::ExactExtrude,
    K::ExactRevolve,
    K::ExactLoft,
    K::ExactLoftSurface,
    K::ExactSweep1,
    K::ExactSweep2,
    K::ExactNetworkSurface,
    K::ExactRebuildCurve,
    K::ExactCurveCurve,
    K::ExactCurveCurveParamA,
    K::ExactCurveCurveParamB,
    K::ExactCurveCurveEventKind,
    K::ExactCurveBrep,
    K::ExactBrepBrep,
    K::ExactUnion,
    K::ExactDifference,
    K::ExactIntersection,
    K::ExactFillet,
    K::ExactChamfer,
    K::ExactShell,
    K::ExactCapHoles,
    K::ExactBrepMesh,
    K::ExactMove,
    K::ExactVolume,
    K::ExactStepExport,
    K::ExactStepImport,
    K::SubdBoxCage,
    K::SubdCylinderCage,
    K::SubdSubdivide,
    K::SubdCrease,
    K::SubdExtrudeFace,
    K::SubdToBrep,
    K::SubdToMesh,
    K::SubdCageEdit,
    K::SubdPlaneCage,
    K::SubdQuadballCage,
    K::ExactTrimPlane,
    K::ExactFilletVariable,
    K::ExactOffsetSurface,
    K::ExactDraft,
    K::ExactMirror,
    K::ExactLinearArray,
    K::ExactPolarArray,
    K::ExactPipe,
    K::ExactPatch,
    K::ExactBlendCurve,
    K::ExactMatchCurve,
    K::ExactContinuity,
    K::ExactCurvatureComb,
    K::ExactOffsetCurve,
    K::ExactTorus,
    K::ExactSketch,
    K::ExactZebra,
    K::ExactDraftAnalysis,
    K::ExactDiagnose,
    K::SubdTsplinePatch,
    K::ExactThicken,
    K::ExactBlendSurface,
    K::ExactMatchSurface,
    K::ExactTrimByPlane,
    K::ExactSeamReport,
    K::ExactSeamEdges,
    K::ExactSeamMarkers,
    K::ExactCurvatureMap,
    K::ExactFilletG2,
    K::ExactFilletChord,
    K::ExactFilletEach,
    K::ExactChamferAngle,
    K::ExactChamferUnequal,
    K::ExactOffsetSolid,
    K::ExactMoveFaceNormal,
    K::ExactDeleteFace,
    K::ExactExtendSurface,
    K::ExactStitch,
    K::ExactOffsetSelectedSurface,
    K::ExactBrepFaces,
    K::ExactBrepVertices,
    K::ExactBrepFaceEdges,
    K::ExactBrepFaceNeighbors,
    K::ExactBrepTopologyClosed,
    K::ExactRemoveFace,
    K::ExactHealFace,
    K::ExactUntrimFace,
    K::ExactReverseSheet,
    K::ExactArea,
    K::ExactCentroid,
    K::ExactHeal,
    K::ExactTrimByFace,
    K::ExactShellMulti,
    K::ExactMutualTrim,
    K::Exact3dmImport,
    K::ExactTrimRegions,
    K::ExactTrimByCurve,
    K::ExactHealReport,
];

pub fn is_kind(kind: K) -> bool {
    KINDS.contains(&kind)
}
/// Kinds whose first input (and for the network surface, the first two) is a whole list.
pub fn is_list_kind(kind: K) -> bool {
    matches!(
        kind,
        K::ExactLoft
            | K::ExactLoftSurface
            | K::ExactNetworkSurface
            | K::ExactFilletEach
            | K::ExactShellMulti
            | K::ExactTrimRegions
            | K::ExactTrimByCurve
    )
}
const B: crate::model::InputSpec = g("brep", "B-rep", D::Brep);
const B2: crate::model::InputSpec = g("other", "もう一方の B-rep", D::Brep);
const C: crate::model::InputSpec = g("curve", "曲線", D::Curve);
const CAGE: crate::model::InputSpec = g("cage", "ケージ", D::Cage);

const SEAM_EDGE: crate::model::InputSpec = i("edge", "稜線番号 (-1 で全体)", -1., -1., 100000.);
const SEAM_ONLY: crate::model::InputSpec =
    i("only", "指定次数だけの違反 (0=全て 1=限定)", 0., 0., 1.);
const SEAM_LEVEL: crate::model::InputSpec = i("grade", "要求する連続性 (G0〜G2)", 1., 0., 2.);
const SEAM_SAMPLES: crate::model::InputSpec = i("samples", "稜線の初期測定点", 17., 3., 257.);
const SEAM_GAP: crate::model::InputSpec = n("gap", "隙間の許容 mm", 0.001, 0., 1e3, 0.001);
const SEAM_ANGLE: crate::model::InputSpec = n("angle", "角度の許容 °", 0.5, 0., 180., 0.1);
const SEAM_CURVATURE: crate::model::InputSpec =
    n("curvature", "曲率の許容 1/mm", 0.01, 0., 1e3, 0.001);
macro_rules! spec {
    ($label:literal,$description:literal,$keywords:literal,$out:ident,[$($input:expr),* $(,)?]) => {{
        static SPEC:NodeSpec=NodeSpec{label:$label,category:"精密曲面",description:$description,
            keywords:$keywords,inputs:&[$($input),*],output:D::$out};
        &SPEC
    }};
}

pub fn spec(kind: K) -> &'static NodeSpec {
    match kind {
        K::ExactBox => spec!(
            "厳密直方体",
            "B-rep の直方体。フィレット・ブーリアン・STEP 書き出しの出発点になります。",
            "box brep solid cube 直方体 箱 厳密",
            Brep,
            [
                n("width", "幅", 40., 0.01, 1e5, 1.),
                n("depth", "奥行", 40., 0.01, 1e5, 1.),
                n("height", "高さ", 30., 0.01, 1e5, 1.)
            ]
        ),
        K::ExactCylinder => spec!(
            "厳密円柱",
            "Z 軸に立つ B-rep の円柱（側面は厳密な円）。",
            "cylinder brep solid 円柱 厳密",
            Brep,
            [
                n("radius", "半径", 15., 0.01, 1e5, 0.5),
                n("height", "高さ", 40., 0.01, 1e5, 1.)
            ]
        ),
        K::ExactSphere => spec!(
            "厳密球",
            "原点を中心とする B-rep の球。",
            "sphere brep solid 球 厳密",
            Brep,
            [n("radius", "半径", 20., 0.01, 1e5, 0.5)]
        ),
        K::ExactTorus => spec!(
            "厳密トーラス",
            "Z 軸まわりのリング状 B-rep。大半径は管の中心まで、小半径は管の半径（mm）。大半径 > 小半径。",
            "torus ring donut brep solid トーラス ドーナツ 厳密",
            Brep,
            [
                n("major", "大半径", 30., 0.01, 1e5, 1.),
                n("minor", "小半径", 8., 0.01, 1e5, 0.5)
            ]
        ),
        K::ExactExtrude => spec!(
            "押し出して立体",
            "閉じた平らな曲線を押し出して、閉じた B-rep 立体にします。円は厳密な円柱面になります。",
            "extrude extrusion solid brep 押し出し 立体化 cap",
            Brep,
            [C, n("height", "高さ", 20., -1e5, 1e5, 1.)]
        ),
        K::ExactRevolve => spec!(
            "回転して立体",
            "平らな輪郭曲線を Z 軸のまわりに回して B-rep にします。開いた輪郭は直線で閉じます。輪郭は XZ 平面などの軸を含む平面に描きます。",
            "revolve revolution rail revolve lathe 回転体 旋盤",
            Brep,
            [C, n("angle", "角度", 360., 0.01, 360., 1.)]
        ),
        K::ExactLoft => spec!(
            "ロフトして立体",
            "閉じた断面曲線のリストを滑らかにつなぎ、両端をふさいだ B-rep 立体にします（断面が 2 つなら直線的につなぎます）。",
            "loft skin solid brep ロフト 器 vase",
            Brep,
            [
                g("curves", "断面曲線（リスト）", D::Curve),
                i("smooth", "滑らか (1=はい)", 1., 0., 1.)
            ]
        ),
        K::ExactLoftSurface => spec!(
            "ロフト面",
            "断面曲線のリストを通る滑らかな B-spline 面（ふたなし）。開いた曲線も使えます。",
            "loft surface sheet ロフト 面",
            Brep,
            [g("curves", "断面曲線（リスト）", D::Curve)]
        ),
        K::ExactSweep1 => spec!(
            "スイープ（1 レール）",
            "閉じた断面をレール曲線に沿って動かし、B-rep 立体にします。断面はレールの始点に置きます。",
            "sweep1 sweep rail スイープ パイプ",
            Brep,
            [
                g("profile", "断面曲線", D::Curve),
                g("rail", "レール", D::Curve)
            ]
        ),
        K::ExactSweep2 => spec!(
            "スイープ（2 レール）",
            "断面を 1 本目のレールに沿って動かし、2 本目のレールまでの距離に合わせて形を変えます。",
            "sweep2 two rail sweep スイープ 2レール",
            Brep,
            [
                g("profile", "断面曲線", D::Curve),
                g("rail", "レール 1", D::Curve),
                g("rail2", "レール 2", D::Curve)
            ]
        ),
        K::ExactNetworkSurface => spec!(
            "ネットワーク曲面",
            "交差する 2 方向の曲線リストから滑らかな面を作ります（Coons / Gordon）。",
            "network surface networksrf gordon coons ネットワーク",
            Brep,
            [
                g("u_curves", "U 方向の曲線（リスト）", D::Curve),
                g("v_curves", "V 方向の曲線（リスト）", D::Curve)
            ]
        ),
        K::ExactRebuildCurve => spec!(
            "曲線を再構築",
            "指定した制御点数と次数で近似NURBSに作り直します。元の形状との最大偏差は保証されません。",
            "rebuild curve rebuild 再構築 単純化 nurbs",
            Curve,
            [
                C,
                i("count", "制御点数", 12., 2., 128.),
                i("degree", "次数", 3., 1., 11.)
            ]
        ),
        K::ExactCurveCurve => spec!(
            "曲線どうしの交点",
            "既存の交差カーネルが返す交点座標候補です。同一・逆向き曲線と検出可能な重複区間（直線・同じ円上の円弧・同一 NURBS 区間）はエラーです。同じ座標への複数訪問は点専用カーネルでは区別できません。",
            "curve curve intersection ccx 交点 交差",
            Point,
            [g("a", "曲線 A", D::Curve), g("b", "曲線 B", D::Curve)]
        ),
        K::ExactCurveCurveParamA => spec!(
            "曲線交差のパラメータ A",
            "交点候補と同じ順で曲線 A 上の正規化パラメータ (0〜1) を返します。直線区間で同一点に複数のパラメータが対応する場合は推測せずエラーにします。",
            "curve curve intersection ccx parameter ta 交差 曲線 パラメータ",
            Number,
            [g("a", "曲線 A", D::Curve), g("b", "曲線 B", D::Curve)]
        ),
        K::ExactCurveCurveParamB => spec!(
            "曲線交差のパラメータ B",
            "交点候補と同じ順で曲線 B 上の正規化パラメータ (0〜1) を返します。直線区間で同一点に複数のパラメータが対応する場合は推測せずエラーにします。",
            "curve curve intersection ccx parameter tb 交差 曲線 パラメータ",
            Number,
            [g("a", "曲線 A", D::Curve), g("b", "曲線 B", D::Curve)]
        ),
        K::ExactCurveCurveEventKind => spec!(
            "曲線交差の接線候補判定",
            "交点候補ごとに接線方向が非平行なら 0、平行なら 1 を返します。平行は接触候補であり、重複・厳密な接触分類ではありません。端点・角点は片側接線による判定です。",
            "curve curve intersection ccx tangent event contact 交差 接触 接線",
            Number,
            [g("a", "曲線 A", D::Curve), g("b", "曲線 B", D::Curve)]
        ),
        K::ExactCurveBrep => spec!(
            "曲線と面の交点",
            "曲線が B-rep の面を通る点候補（表示メッシュを用いる近似です）。接線接触・重複曲線・面の UV や曲線パラメータの全取得は未対応です。",
            "curve brep surface intersection cbx csx 交点",
            Point,
            [C, B]
        ),
        K::ExactBrepBrep => spec!(
            "面どうしの交線",
            "閉じた立体では検査された近似交線を返し、計算に失敗すればエラーを返します。開いた面は表示メッシュで近似します。同一 B-rep、孤立交点、面の重複領域は未対応です。空の結果は非接触の証明ではありません。",
            "brep brep surface surface intersection bbx ssx 交線",
            Curve,
            [B, B2]
        ),
        K::ExactUnion => spec!(
            "立体の和",
            "2 つの閉じた B-rep を 1 つにまとめます。",
            "solid union boolean brep 和 結合 ブーリアン",
            Brep,
            [B, B2]
        ),
        K::ExactDifference => spec!(
            "立体の差",
            "1 つ目の B-rep から 2 つ目を削り取ります。",
            "solid difference boolean brep 差 引く 穴",
            Brep,
            [B, B2]
        ),
        K::ExactIntersection => spec!(
            "立体の積",
            "2 つの B-rep が重なる部分だけを残します。",
            "solid intersection boolean brep 積 共通",
            Brep,
            [B, B2]
        ),
        K::ExactFillet => spec!(
            "フィレット",
            "稜線を丸めます。稜線番号 -1 ですべての稜線を丸めます。",
            "fillet filletedge round edge 角を丸める フィレット",
            Brep,
            [
                B,
                n("radius", "半径", 3., 0.01, 1e4, 0.5),
                i("edge", "稜線番号 (-1=すべて)", -1., -1., 1e5)
            ]
        ),
        K::ExactChamfer => spec!(
            "面取り",
            "稜線を平らに削ります。稜線番号 -1 ですべての稜線を面取りします。",
            "chamfer chamferedge bevel 面取り",
            Brep,
            [
                B,
                n("distance", "距離", 2., 0.01, 1e4, 0.5),
                i("edge", "稜線番号 (-1=すべて)", -1., -1., 1e5)
            ]
        ),
        K::ExactShell => spec!(
            "シェル（中空化）",
            "立体を指定の厚みの殻にします。正は内向き、負は外向き（開口必須）。開ける面: -1 = 一番上の面、-2 = 開けない、0 以上 = 面番号。外向きの角部は既存の厚み付け接合を使用します。",
            "shell hollow thickness シェル 中空 器",
            Brep,
            [
                B,
                n("thickness", "厚み（正=内・負=外）", 2., -1e4, 1e4, 0.2),
                i("open", "開ける面", -1., -2., 1e5)
            ]
        ),
        K::ExactCapHoles => spec!(
            "穴をふさぐ",
            "面の開いた縁をふさいで、閉じた立体にします。",
            "cap capholes close solid 穴をふさぐ キャップ",
            Brep,
            [B]
        ),
        K::ExactBrepMesh => spec!(
            "B-rep → メッシュ",
            "通常は表示用メッシュを使います。精細=1は閉じたB-rep専用で、通常表示と精細出力の両メッシュの外形対角が5 mm以下の場合に使えます。開いた面は閉じません。印刷可否は保証しません。",
            "brep mesh meshbrep tessellate stl メッシュ化",
            Mesh,
            [B, i("fine", "精細 (0=通常 / 1=小形状)", 0., 0., 1.)]
        ),
        K::ExactMove => spec!(
            "B-rep を移動",
            "B-rep を X・Y・Z 方向に動かします（厳密形状のまま）。",
            "move brep translate 移動",
            Brep,
            [
                B,
                n("x", "X", 0., -1e5, 1e5, 1.),
                n("y", "Y", 0., -1e5, 1e5, 1.),
                n("z", "Z", 0., -1e5, 1e5, 1.)
            ]
        ),
        K::ExactVolume => spec!(
            "B-rep の体積",
            "閉じた B-rep の体積（mm³）。",
            "volume brep 体積 mass",
            Number,
            [B]
        ),
        K::ExactStepExport => spec!(
            "STEP 書き出し",
            "入力の B-rep を STEP (AP242) に変換し、バイト数を出力します。保存先は「STEP を保存」から選べます。拡張子を .igs / .iges にすると IGES で保存します。",
            "step stp iges igs export 書き出し cad",
            Number,
            [g("breps", "B-rep（リスト）", D::Brep)]
        ),
        K::ExactStepImport => spec!(
            "STEP 読み込み",
            "選んだ .step / .stp / .iges / .igs ファイルの立体を B-rep として読み込みます。",
            "step stp iges igs import 読み込み cad",
            Brep,
            []
        ),
        K::Exact3dmImport => spec!(
            "3DM B-rep 読み込み",
            "選んだ .3dm ファイルの平面 B-rep（立体または開いたシート）を読み込みます。曲面・NURBS と複数シェルは未対応です。",
            "3dm rhino brep import 読み込み cad 平面 シート",
            Brep,
            []
        ),
        K::SubdBoxCage => spec!(
            "箱ケージ (SubD)",
            "8 点の箱の制御ケージ。細分すると丸みのある形になります。",
            "subd box cage tspline t-spline 箱 ケージ",
            Cage,
            [
                n("width", "幅", 40., 0.01, 1e5, 1.),
                n("depth", "奥行", 40., 0.01, 1e5, 1.),
                n("height", "高さ", 40., 0.01, 1e5, 1.)
            ]
        ),
        K::SubdCylinderCage => spec!(
            "円柱ケージ (T-spline)",
            "円柱状の格子ケージ。厳密な NURBS / B-rep に変換できます。膨らみで器の形を作れます。",
            "subd cylinder cage tspline t-spline 円柱 ケージ 器 vase",
            Cage,
            [
                n("radius", "半径", 25., 0.01, 1e5, 0.5),
                n("height", "高さ", 80., 0.01, 1e5, 1.),
                i("segments", "周の点数", 8., 4., 64.),
                i("rings", "段数", 6., 4., 32.),
                n("bulge", "膨らみ", 0.3, -0.9, 3., 0.05)
            ]
        ),
        K::SubdSubdivide => spec!(
            "細分 (SubD)",
            "ケージを細かくします。円柱ケージは形を変えずに点を増やし（T-spline の細分）、箱ケージは Catmull-Clark で丸めます。",
            "subdivide refine catmull clark tspline 細分",
            Cage,
            [CAGE, i("times", "回数", 1., 1., 3.)]
        ),
        K::SubdCrease => spec!(
            "折り目 (SubD)",
            "ケージの辺に鋭い折り目を付けます。",
            "crease sharp edge subd 折り目 シャープ",
            Cage,
            [CAGE, i("edge", "辺番号", 0., 0., 1e5)]
        ),
        K::SubdExtrudeFace => spec!(
            "面の押し出し (SubD)",
            "ケージの面を法線方向に押し出して、形を伸ばします。",
            "extrude face subd cage 面 押し出し",
            Cage,
            [
                CAGE,
                i("face", "面番号", 1., 0., 1e5),
                n("distance", "距離", 15., -1e5, 1e5, 1.)
            ]
        ),
        K::SubdToBrep => spec!(
            "T-spline → B-rep",
            "ケージの滑らかな面を厳密な NURBS 面の B-rep にします（円柱ケージは上下をふさいで立体に）。箱などのケージは星点（価数 3・5 の点）のまわりが近似なので、「星点まわりの細分」を 1〜2 にすると極限曲面に近づきます（面の数は 1 回で 4 倍）。",
            "tspline subd to brep nurbs convert 変換 星点",
            Brep,
            [
                CAGE,
                i("cap", "ふさぐ (1=はい)", 1., 0., 1.),
                i("refine", "星点まわりの細分 (0〜3)", 0., 0., 3.)
            ]
        ),
        K::SubdToMesh => spec!(
            "SubD → メッシュ",
            "ケージの滑らかな面を三角形メッシュにします。",
            "subd mesh tspline メッシュ",
            Mesh,
            [CAGE]
        ),
        K::SubdCageEdit => spec!(
            "ケージ編集 (SubD)",
            "ケージをビューポートで直接編集します。点・辺・面を選び、移動・押し出し・折り目・細分ができます（対称編集つき）。編集はノードに記録されます。",
            "cage edit subd tspline 編集 直接編集 gumball 移動 押し出し",
            Cage,
            [CAGE]
        ),
        K::SubdPlaneCage => spec!(
            "平面ケージ (SubD)",
            "四角形の格子でできた平らな制御ケージ。細分すると縁が少し内側に寄ります。",
            "subd plane cage flat quad 平面 ケージ 格子",
            Cage,
            [
                n("width", "幅", 80., 0.01, 1e5, 1.),
                n("depth", "奥行", 80., 0.01, 1e5, 1.),
                i("cols", "横の分割", 4., 1., 64.),
                i("rows", "縦の分割", 4., 1., 64.)
            ]
        ),
        K::SubdQuadballCage => spec!(
            "球ケージ (Quadball, SubD)",
            "立方体の 6 面を四角形に分割して球面に押し出したケージ。細分すると丸い球に近づきます。",
            "subd quadball sphere cage 球 ケージ 四角",
            Cage,
            [
                n("radius", "半径", 25., 0.01, 1e5, 0.5),
                i("segments", "面の分割", 4., 2., 32.)
            ]
        ),
        K::ExactTrimPlane => spec!(
            "平面で切る",
            "B-rep 立体を高さ z の水平面で切り、下（または上）を残します。切り口は厳密な平面です。",
            "trim split plane cut 切る トリム 分割",
            Brep,
            [
                B,
                n("height", "高さ z", 10., -1e5, 1e5, 1.),
                i("above", "上を残す (1=はい)", 0., 0., 1.)
            ]
        ),
        K::ExactFilletVariable => spec!(
            "可変フィレット",
            "1 本の稜線を、始点と終点で違う半径で丸めます。直線の稜線と、円弧などの曲線の稜線に対応します（曲線は計算できないことがあり、その場合は理由を表示します）。",
            "variable fillet filletedge 可変 フィレット",
            Brep,
            [
                B,
                i("edge", "稜線番号", 0., 0., 1e5),
                n("r0", "始点の半径", 2., 0.01, 1e4, 0.5),
                n("r1", "終点の半径", 6., 0.01, 1e4, 0.5)
            ]
        ),
        K::ExactOffsetSurface => spec!(
            "オフセット面",
            "すべての面を法線方向に指定の距離だけずらした面を作ります（負で内側）。",
            "offset surface offsetsrf オフセット 面",
            Brep,
            [B, n("distance", "距離", 2., -1e4, 1e4, 0.5)]
        ),
        K::ExactDraft => spec!(
            "ドラフト角",
            "垂直な側面を、床 (z = 0) を基準に内側へ傾けます。型抜きや印刷の抜け勾配に。",
            "draft angle taper 抜き勾配 ドラフト",
            Brep,
            [B, n("angle", "角度（度）", 3., -60., 60., 0.5)]
        ),
        K::ExactMirror => spec!(
            "B-rep ミラー",
            "B-rep を X・Y・Z の平面で反転します。元を残すと結合します。",
            "mirror brep ミラー 反転 対称",
            Brep,
            [
                B,
                i("axis", "軸 (0=X,1=Y,2=Z)", 0., 0., 2.),
                i("keep", "元を残す (1=はい)", 1., 0., 1.)
            ]
        ),
        K::ExactLinearArray => spec!(
            "B-rep 直線配列",
            "B-rep を X・Y・Z の間隔で個数分並べます。",
            "array linear brep 配列 並べる",
            Brep,
            [
                B,
                i("count", "個数", 3., 1., 500.),
                n("x", "X 間隔", 30., -1e5, 1e5, 1.),
                n("y", "Y 間隔", 0., -1e5, 1e5, 1.),
                n("z", "Z 間隔", 0., -1e5, 1e5, 1.)
            ]
        ),
        K::ExactPolarArray => spec!(
            "B-rep 円形配列",
            "B-rep を Z 軸のまわりに個数分並べます。",
            "array polar radial brep 円形配列",
            Brep,
            [
                B,
                i("count", "個数", 6., 1., 500.),
                n("angle", "角度", 360., -360., 360., 1.)
            ]
        ),
        K::ExactPipe => spec!(
            "パイプ（厳密）",
            "レール曲線に沿って厳密な円の断面を動かし、閉じた管の B-rep にします。",
            "pipe tube brep パイプ 管",
            Brep,
            [
                g("rail", "レール", D::Curve),
                n("radius", "半径", 3., 0.01, 1e4, 0.5)
            ]
        ),
        K::ExactPatch => spec!(
            "パッチ（平面）",
            "閉じた平らな曲線の内側を面でふさぎます。",
            "patch planarsrf 平面 面 ふさぐ",
            Brep,
            [C]
        ),
        K::ExactBlendCurve => spec!(
            "ブレンド曲線",
            "曲線 A の終点から曲線 B の始点へ、なめらかにつなぐ曲線を作ります（G1 または G2）。",
            "blend curve blendcrv ブレンド つなぐ g1 g2",
            Curve,
            [
                g("a", "曲線 A", D::Curve),
                g("b", "曲線 B", D::Curve),
                i("g2", "曲率まで合わせる (1=G2)", 1., 0., 1.),
                n("bulge", "ふくらみ", 1., 0.01, 10., 0.05)
            ]
        ),
        K::ExactMatchCurve => spec!(
            "曲線のマッチ",
            "曲線 A の終わりを動かして、曲線 B の始点に位置 (G0)・接線 (G1)・曲率 (G2) を合わせます。",
            "match curve matchcrv マッチ 合わせる 連続",
            Curve,
            [
                g("a", "曲線 A", D::Curve),
                g("b", "曲線 B", D::Curve),
                i("level", "連続性 (0〜2)", 2., 0., 2.)
            ]
        ),
        K::ExactContinuity => spec!(
            "連続性チェック",
            "曲線 A の終点と B の始点のつながりを調べ、[レベル (-1=離れている, 0〜4=G0〜G4), すき間 mm, 角度°, 曲率差] を出します。高階は弧長微分で判定し、必要な微分が求まらない場合はエラーになります。",
            "continuity gcon g0 g1 g2 g3 g4 連続性 解析",
            Number,
            [g("a", "曲線 A", D::Curve), g("b", "曲線 B", D::Curve)]
        ),
        K::ExactCurvatureComb => spec!(
            "曲率くし",
            "曲線の曲率を「くし」の線で表示します。くしの先をつなぐ線も出力します。",
            "curvature graph comb 曲率 くし 解析",
            Curve,
            [
                C,
                i("count", "本数", 60., 2., 1000.),
                n("scale", "倍率", 200., 0.001, 1e6, 10.)
            ]
        ),
        K::ExactOffsetCurve => spec!(
            "オフセット曲線（直線・円／一般近似）",
            "平面内の直線・円弧は解析的に移動します。一般の滑らかな曲線は標本誤差 0.01 mm を目標とする NURBS 近似で、連続区間全体の厳密保証はありません。折り返しや確認できない形状は拒否します。直線の方向は +Z（鉛直時は +Y）を基準にします。",
            "offset curve offsetcrv オフセット",
            Curve,
            [C, n("distance", "距離", 5., -1e5, 1e5, 0.5)]
        ),
        K::ExactSketch => spec!(
            "拘束スケッチ",
            "文章で書いた線・円・弧に拘束（水平・一致・接する…）と寸法を付けて解き、厳密な曲線にします。例: 「長方形 r 0 0 60 40」「円 c 30 20 8」「半径 c 10」。出力 0 = 閉じた領域の輪郭、1 = 各曲線。",
            "sketch constraint solver dimension 拘束 スケッチ 寸法 2d",
            Curve,
            [i("mode", "出力 (0=輪郭,1=各曲線)", 0., 0., 1.)]
        ),
        K::ExactZebra => spec!(
            "ゼブラ（連続性の表示）",
            "B-rep に縞模様（等照線）を重ねて表示します。縞が面の境目で折れたり切れたりすると、そこはなめらかにつながっていません。",
            "zebra isophote continuity analysis ゼブラ 縞 解析",
            Mesh,
            [
                B,
                n("stripes", "縞の本数", 12., 1., 200., 1.),
                i("axis", "向き (0=X,1=Y,2=Z)", 0., 0., 2.)
            ]
        ),
        K::ExactDraftAnalysis => spec!(
            "抜き勾配の解析",
            "上向き (+Z) に対して、指定角度より立っている面（抜き勾配が足りない面）をメッシュで示します。",
            "draft angle analysis 抜き勾配 解析 ドラフト",
            Mesh,
            [B, n("angle", "必要な角度（度）", 2., 0., 89., 0.5)]
        ),
        K::ExactDiagnose => spec!(
            "B-rep 診断（トレランス）",
            "B-rep の状態を数値で出します: [閉じている, 面数, 稜線数, シェル数, メッシュの開いた辺, メッシュ水密, 交差した面ループ, メッシュ化できなかった面, 体積, 表示の弦誤差 mm, 同一点の許容差 mm]。",
            "check diagnose tolerance validity brep 診断 トレランス 確認",
            Number,
            [B]
        ),
        K::SubdTsplinePatch => spec!(
            "T-spline パッチケージ",
            "四角い T-spline 面の制御ケージ。「ケージ編集」の局所細分で、選んだ面だけ点を増やせます（T 字の接合。形は変わりません）。",
            "tspline t-spline patch local refine t-junction パッチ 局所細分",
            Cage,
            [
                n("width", "幅", 80., 0.01, 1e5, 1.),
                n("depth", "奥行", 60., 0.01, 1e5, 1.),
                i("nu", "U の点数", 6., 4., 64.),
                i("nv", "V の点数", 5., 4., 64.),
                n("bulge", "膨らみ", 12., -1e5, 1e5, 1.)
            ]
        ),
        K::ExactThicken => spec!(
            "厚みをつける",
            "開いた面（シート）に厚みをつけて閉じた立体にします。負の値で裏側へ。両側にすると半分ずつ。",
            "thicken offset solid offsetsrf solid 厚み 立体化",
            Brep,
            [
                B,
                n("thickness", "厚み", 2., -1e4, 1e4, 0.2),
                i("both", "両側 (1=はい)", 0., 0., 1.)
            ]
        ),
        K::ExactBlendSurface => spec!(
            "ブレンド曲面",
            "2 つの B-rep の縁（稜線番号で指定）を、なめらかな面でつなぎます。0=位置だけ（G0）、1=接線まで（G1）、2=曲率まで（G2）。稜線番号は 0 から数えた番号です。",
            "blend surface blendsrf ブレンド 曲面 つなぐ g1 g2",
            Brep,
            [
                g("a", "B-rep A", D::Brep),
                i("edge_a", "A の稜線番号", 0., 0., 100000.),
                g("b", "B-rep B", D::Brep),
                i("edge_b", "B の稜線番号", 0., 0., 100000.),
                i("grade_a", "A 側の連続性 (0〜2)", 1., 0., 2.),
                i("grade_b", "B 側の連続性 (0〜2)", 1., 0., 2.),
                n("crown", "ふくらみ", 0., -0.9, 3., 0.1)
            ]
        ),
        K::ExactMatchSurface => spec!(
            "曲面のマッチ",
            "開いた面（シート）の縁を動かして、相手の B-rep の稜線に位置・接線・曲率を合わせます。0=G0、1=G1、2=G2。",
            "match surface matchsrf マッチ 曲面 合わせる 連続",
            Brep,
            [
                g("sheet", "合わせる面（シート）", D::Brep),
                i("face", "面番号", 0., 0., 100000.),
                g("target", "相手の B-rep", D::Brep),
                i("edge", "相手の稜線番号", 0., 0., 100000.),
                i("grade", "連続性 (0〜2)", 1., 0., 2.)
            ]
        ),
        K::ExactTrimByPlane => spec!(
            "任意の平面で切る",
            "B-rep を、点と法線で決めた平面で切り、法線側（または反対側）を残します。切り口は厳密な平面です。",
            "trim split plane cut 平面 切る 分割 トリム 任意",
            Brep,
            [
                B,
                n("ox", "平面の点 X", 0., -1e5, 1e5, 1.),
                n("oy", "平面の点 Y", 0., -1e5, 1e5, 1.),
                n("oz", "平面の点 Z", 0., -1e5, 1e5, 1.),
                n("nx", "法線 X", 0., -1., 1., 0.1),
                n("ny", "法線 Y", 0., -1., 1., 0.1),
                n("nz", "法線 Z", 1., -1., 1., 0.1),
                i("keep", "残す側 (1=法線側, 0=反対側)", 1., 0., 1.)
            ]
        ),
        K::ExactSeamReport => spec!(
            "連続性の解析（面どうし）",
            "面と面の継ぎ目を、稜線の上で測ります。[継ぎ目の数, なめらか, 曲率に段差, 折れ, 隙間, 最大の隙間 mm, 最大の法線の角度 °, 最大の曲率の差 1/mm, 対象外, 測れなかった]。",
            "continuity seam analysis g0 g1 g2 連続性 解析 継ぎ目 曲率",
            Number,
            [
                B,
                i("samples", "稜線ごとの測定点", 17., 3., 257.),
                n("gap", "隙間の許容 mm", 0.001, 0., 1e3, 0.001),
                n("angle", "角度の許容 °", 0.5, 0., 180., 0.1),
                n("curvature", "曲率の許容 1/mm", 0.01, 0., 1e3, 0.001)
            ]
        ),
        K::ExactSeamEdges => spec!(
            "連続性を満たさない稜線",
            "要求した次数まで検査し、許容を超えた稜線を番号順で出力。0=稜線番号、1=最初に違反した次数、2=最大隙間 mm、3=最大法線角 °、4=最大曲率差 1/mm、5=違反位置の稜線パラメータ比。追加測定による推定値。",
            "continuity edges seam g0 g1 g2 error 稜線番号 継ぎ目 段差 折れ 精度",
            Number,
            [
                B,
                SEAM_EDGE,
                SEAM_LEVEL,
                SEAM_SAMPLES,
                SEAM_GAP,
                SEAM_ANGLE,
                SEAM_CURVATURE,
                SEAM_ONLY,
                i("field", "出力 (0〜5)", 0., 0., 5.)
            ]
        ),
        K::ExactSeamMarkers => spec!(
            "継ぎ目の違反位置",
            "許容を超えた稜線ごとに1点を表示。隙間、法線角、法曲率差の順に調べ、最初に違反した項目が最も大きい測定位置を返します。稜線番号順。点間の最大値は保証しません。",
            "seam marker continuity point g0 g1 g2 連続性 稜線 違反点 継ぎ目",
            Point,
            [
                B,
                SEAM_EDGE,
                SEAM_LEVEL,
                SEAM_SAMPLES,
                SEAM_GAP,
                SEAM_ANGLE,
                SEAM_CURVATURE,
                SEAM_ONLY
            ]
        ),
        K::ExactCurvatureMap => spec!(
            "曲率の表示（ガウス曲率）",
            "表示メッシュの角の欠け（角度欠損）からガウス曲率を求め、等しい値の帯をメッシュで出します。帯の境目が曲率の変わり目です（凸・凹・鞍型を見分けられます）。",
            "curvature gaussian map analysis 曲率 ガウス 解析 表示",
            Mesh,
            [B, n("gain", "感度", 4., 0.01, 1e3, 0.1)]
        ),
        K::ExactFilletG2 => spec!(
            "G2 フィレット",
            "平面間の直線稜線に曲率連続のフィレットを作ります。-1 は全稜線。非対応の角はエラーになります。",
            "fillet g2 curvature continuity フィレット 曲率連続",
            Brep,
            [
                B,
                n("radius", "半径相当", 1., 0.01, 1e4, 0.1),
                i("edge", "稜線番号 (-1=すべて)", 0., -1., 1e5)
            ]
        ),
        K::ExactFilletChord => spec!(
            "弦長フィレット",
            "半径ではなくブレンドの弦長を指定します。-1 は全稜線。",
            "fillet chord width フィレット 弦長",
            Brep,
            [
                B,
                n("chord", "弦長", 1., 0.01, 1e4, 0.1),
                i("edge", "稜線番号 (-1=すべて)", 0., -1., 1e5)
            ]
        ),
        K::ExactFilletEach => spec!(
            "稜線別フィレット",
            "枝ごとに B-rep 1 個と、稜線番号・半径の同じ長さのリストを渡します。重複番号は不可。",
            "fillet multiple edges radius list per edge 複数 稜線 別半径",
            Brep,
            [
                B,
                i("edges", "稜線番号リスト", 0., 0., 1e5),
                n("radii", "半径リスト", 1., 0.01, 1e4, 0.1)
            ]
        ),
        K::ExactChamferAngle => spec!(
            "角度指定面取り",
            "片側の距離と角度（度）で面取りします。反転で基準面を交換します。",
            "chamfer distance angle 面取り 角度",
            Brep,
            [
                B,
                n("distance", "距離", 1., 0.01, 1e4, 0.1),
                n("angle", "角度（度）", 45., 0.1, 179.9, 0.5),
                i("edge", "稜線番号 (-1=すべて)", 0., -1., 1e5),
                i("flip", "基準面反転", 0., 0., 1.)
            ]
        ),
        K::ExactChamferUnequal => spec!(
            "二距離面取り",
            "両側の異なる距離で面取りします。反転で基準面を交換します。",
            "chamfer two distance unequal 面取り 二距離",
            Brep,
            [
                B,
                n("distance", "第一距離", 1., 0.01, 1e4, 0.1),
                n("other", "第二距離", 2., 0.01, 1e4, 0.1),
                i("edge", "稜線番号 (-1=すべて)", 0., -1., 1e5),
                i("flip", "基準面反転", 0., 0., 1.)
            ]
        ),
        K::ExactOffsetSolid => spec!(
            "ソリッドオフセット",
            "閉じた解析曲面の立体を法線方向に移動して再構築します。負は内側。非対応の自由曲面は拒否します。",
            "offset solid brep inflate deflate オフセット 立体",
            Brep,
            [B, n("distance", "距離", 1., -1e4, 1e4, 0.1)]
        ),
        K::ExactMoveFaceNormal => spec!(
            "面を法線方向に移動",
            "指定面を法線方向に移動し隣接面を再構築します。解析曲面の閉じた立体に対応します。",
            "move face direct editing offset face 面移動 直接編集",
            Brep,
            [
                B,
                i("face", "面番号", 0., 0., 1e5),
                n("distance", "距離", 1., -1e4, 1e4, 0.1)
            ]
        ),
        K::ExactDeleteFace => spec!(
            "面を削除して修復",
            "選択面を削除し、隣接する平面を延長して閉じます。修復できない場合は理由を返します。旧「B-rep 面削除・修復」も同じ処理です。",
            "delete face heal defeature direct editing 面削除 修復",
            Brep,
            [B, i("face", "面番号", 0., 0., 1e5)]
        ),
        K::ExactExtendSurface => spec!(
            "曲面延長",
            "開いた面の境界稜線を延長します。0=自然延長、1=接線、2=曲率連続。",
            "extend surface natural tangent curvature 曲面 延長",
            Brep,
            [
                B,
                i("edge", "境界稜線番号", 0., 0., 1e5),
                n("distance", "距離", 1., 0.01, 1e4, 0.1),
                i("mode", "延長方式", 0., 0., 2.)
            ]
        ),
        K::ExactStitch => spec!(
            "曲面の縫合",
            "開いた B-rep 2 個を許容差内で縫合します。境界が閉じれば立体になります。",
            "stitch sew join surfaces brep 縫合 曲面",
            Brep,
            [
                B,
                B2,
                n("tolerance", "許容差", 0.0001, 0.000001, 1., 0.0001)
            ]
        ),
        K::ExactOffsetSelectedSurface => spec!(
            "選択面オフセット",
            "指定面だけを法線方向にずらします。自由曲面は指定許容差で近似し、折り返しは拒否します。",
            "offset selected face surface 選択面 オフセット",
            Brep,
            [
                B,
                i("face", "面番号", 0., 0., 1e5),
                n("distance", "距離", 1., -1e4, 1e4, 0.1),
                n("tolerance", "許容差", 0.01, 0.00001, 1., 0.001)
            ]
        ),
        K::ExactBrepFaces => spec!(
            "B-rep 面の分解",
            "面番号（0始まり、-1で全て）を指定してトリム付きの元の面を抽出。Extract original trimmed faces; -1 selects all (max 64).",
            "brep faces deconstruct extract 面 分解 抽出",
            Brep,
            [B, i("face", "面番号 (-1=全て)", -1., -1., 19999.)]
        ),
        K::ExactBrepVertices => spec!(
            "B-rep 頂点（位相）",
            "位相IDで重複を除いた頂点を返します。Returns native topological vertices, not display mesh vertices.",
            "brep vertices deconstruct 頂点 位相",
            Point,
            [B]
        ),
        K::ExactBrepFaceEdges => spec!(
            "B-rep 面の稜線番号",
            "指定面の稜線番号を返します。Returns native edge indices, not curves.",
            "brep face edge indices topology 面 稜線 番号",
            Number,
            [B, i("face", "面番号", 0., 0., 19999.)]
        ),
        K::ExactBrepFaceNeighbors => spec!(
            "B-rep 隣接面",
            "位相稜線を共有する面番号を返します。Returns distinct faces sharing a topological edge.",
            "brep face adjacency neighbors topology 隣接 面 位相",
            Number,
            [B, i("face", "面番号", 0., 0., 19999.)]
        ),
        K::ExactBrepTopologyClosed => spec!(
            "B-rep 位相閉鎖チェック",
            "全シェルが位相的に閉じていれば1。Checks native shell closure and orientation, not full geometric validity.",
            "brep topology closed shell solid check 位相 閉鎖 検査",
            Number,
            [B]
        ),
        K::ExactRemoveFace => spec!(
            "B-rep 面を除去",
            "指定面を除去し開口を残します。Remove a native face, leaving the hole open.",
            "brep remove face open sheet 面 削除 開口",
            Brep,
            [B, i("face", "面番号", 0., 0., 19999.)]
        ),
        K::ExactHealFace => spec!(
            "B-rep 面削除・修復（旧）",
            "「面を削除して修復」と同じ処理をする旧ノードです。保存済みのファイルを壊さないために残しています。新しく使うときは「面を削除して修復」を選んでください。",
            "brep delete face heal planar 修復 面 削除 旧 alias",
            Brep,
            [B, i("face", "面番号", 0., 0., 19999.)]
        ),
        K::ExactUntrimFace => spec!(
            "B-rep トリム解除",
            "選択面の穴を解除し、必要なら外周を復元します。Untrim a selected face; optional outer parameter span.",
            "brep untrim face trim トリム 解除",
            Brep,
            [
                B,
                i("face", "面番号", 0., 0., 19999.),
                i("outer", "外側も復元 (1=はい)", 0., 0., 1.)
            ]
        ),
        K::ExactArea => spec!(
            "B-rep の表面積",
            "B-rep の表面積（mm²）。開いた曲面にも使えます。面が直線と円弧だけで囲まれた平面で、境界を座標の機械精度の許容差で直線・円弧と認定できた場合は解析式で求めます。曲面や自由曲線トリムを含む場合、または認定できない境界は、カーネルの細かい分割（弦誤差は大きさの 5e-5 以下）で求めます。",
            "area surface brep 表面積 面積 mass",
            Number,
            [B]
        ),
        K::ExactCentroid => spec!(
            "B-rep の重心（体積／面積）",
            "重心を 3D の点で返します。閉じた B-rep は密度が一様な立体の体積重心、開いた B-rep は全ての面が平面で境界を直線・円弧として認定できる場合の面積重心です。認定できない開いた B-rep はエラーになります。「B-rep の表面積」ノードは、認定できない場合に面を細かく分割して面積を近似します。",
            "centroid center of mass brep 重心 質量 体積重心 面積重心",
            Point,
            [B]
        ),
        K::ExactHeal => spec!(
            "B-rep の修復（隙間の溶接）",
            "既存の縫合で開いた稜線を修復します。元の面と境界を検証し、許容差を超える候補や改善のない候補は拒否します。部分修復もあり、閉殻・水密性は保証しません。修復前後の比較は「B-rep 修復レポート」を使用してください。",
            "heal weld naked edge stitch repair 修復 溶接 隙間 開いた稜線",
            Brep,
            [B, n("tolerance", "許容差", 0.0001, 0.000001, 1., 0.0001)]
        ),
        K::ExactHealReport => spec!(
            "B-rep 修復レポート",
            "元の形状を変えず修復候補を比較します。数値列: [変更あり(0/1), 前の8値, 後の8値, 最大境界変位mm, 変更面数, 元の面番号…]。各8値は [位相閉殻, 表示水密, 頂点数, 稜線数, 面数, 開いた稜線数, 向き不整合数, その他の辺異常数]。番号は0始まり。拒否時は理由を表示します。",
            "heal repair report preview brep 修復 レポート 検証",
            Number,
            [B, n("tolerance", "許容差", 0.0001, 0.000001, 1., 0.0001)]
        ),
        K::ExactReverseSheet => spec!(
            "B-rep シート法線反転",
            "開いたB-repの全ての面の向きを反転。Reverse all faces of an open B-rep; closed solids are refused.",
            "brep reverse flip sheet normal 法線 反転",
            Brep,
            [B]
        ),
        K::ExactTrimByFace => spec!(
            "面でトリム",
            "別の B-rep の面（延長した曲面）で切り、指定した点のある側だけを残します。結果は開いたトリム面です。",
            "trim split cut surface face トリム 切り取り 面で切る 分割",
            Brep,
            [
                B,
                g("tool", "ツールの B-rep", D::Brep),
                i("face", "ツールの面番号", 0., 0., 100000.),
                n("x", "残す点 X", 50., -1e5, 1e5, 1.),
                n("y", "残す点 Y", 50., -1e5, 1e5, 1.),
                n("z", "残す点 Z", 0., -1e5, 1e5, 1.)
            ]
        ),
        K::ExactShellMulti => spec!(
            "複数面シェル",
            "立体を中空にし、指定した複数の面を開けます。厚みは枝ごとに1個（正は内向き、負は外向き）。平面の凸形状の内向きは厳密、自由曲面は既存の厚み付け（0.01 mm 近似）です。外向きの角部は既存の接合を使用します。",
            "shell hollow multi open faces シェル 中空 複数 面 開口",
            Brep,
            [
                B,
                n("thickness", "厚み（正=内・負=外）", 2., -1e4, 1e4, 0.2),
                g("faces", "開ける面番号のリスト", D::Number)
            ]
        ),
        K::ExactMutualTrim => spec!(
            "相互トリム",
            "2つの B-rep シートを互いに切り、それぞれ指定した点のある側を残します。足りない面は延長して交差させられます。結果は2つの開いたトリム面です。",
            "mutual trim intersect sheets 相互 トリム 交差 面 切り取り",
            Brep,
            [
                B,
                B2,
                n("ax", "面Aの残す点 X", 5., -1e5, 1e5, 1.),
                n("ay", "面Aの残す点 Y", 5., -1e5, 1e5, 1.),
                n("az", "面Aの残す点 Z", 0., -1e5, 1e5, 1.),
                n("bx", "面Bの残す点 X", 0., -1e5, 1e5, 1.),
                n("by", "面Bの残す点 Y", 5., -1e5, 1e5, 1.),
                n("bz", "面Bの残す点 Z", 5., -1e5, 1e5, 1.),
                i("extend", "足りない面を延長 (1=はい)", 0., 0., 1.)
            ]
        ),
        K::ExactTrimRegions => spec!(
            "面でトリム（複数領域）",
            "別の B-rep の面で切り、点のリストが指す領域を残します。枝ごとにツールと面番号は1つずつ指定します。結果は開いたトリム面です。",
            "trim regions multi keep points トリム 複数 領域 残す 面",
            Brep,
            [
                B,
                g("tool", "ツールの B-rep", D::Brep),
                i("face", "ツールの面番号", 0., 0., 100000.),
                g("keep", "残す点のリスト", D::Point)
            ]
        ),
        K::ExactTrimByCurve => spec!(
            "曲線でトリム",
            "平面曲線を、指定した方向（0,0,0 なら曲線の平面の法線）へ掃引した面で B-rep を切り、点のリストが指す領域を残します。結果は開いたトリム面になることがあります。直線だけの曲線では、0,0,0 のとき Z に近い向きへ掃引します。",
            "trim curve sweep sketch project トリム 曲線 掃引 スイープ 切り取り 投影 分割",
            Brep,
            [
                B,
                C,
                n("dx", "掃引方向 X", 0., -1., 1., 0.1),
                n("dy", "掃引方向 Y", 0., -1., 1., 0.1),
                n("dz", "掃引方向 Z", 0., -1., 1., 0.1),
                g("keep", "残す点のリスト", D::Point)
            ]
        ),
        _ => spec!("不明なノード", "不明なノードです。", "unknown", Any, []),
    }
}

fn brep<'a>(a: &[&'a Value], i: usize) -> Result<&'a Arc<BrepValue>, String> {
    match a.get(i) {
        Some(Value::Brep(b)) => Ok(b),
        _ => Err("B-rep を接続してください。".into()),
    }
}
fn curve<'a>(a: &[&'a Value], i: usize) -> Result<&'a crate::model::Curve, String> {
    match a.get(i) {
        Some(Value::Curve(c)) => Ok(c),
        _ => Err("曲線を接続してください。".into()),
    }
}
fn cage<'a>(a: &[&'a Value], i: usize) -> Result<&'a Arc<Cage>, String> {
    match a.get(i) {
        Some(Value::Cage(c)) => Ok(c),
        _ => Err("ケージを接続してください。".into()),
    }
}
fn index(v: f64) -> Option<usize> {
    (v >= 0.).then_some(v as usize)
}
fn out(b: BrepValue) -> Result<Vec<Value>, String> {
    Ok(vec![Value::Brep(Arc::new(b))])
}
fn outs(list: Vec<BrepValue>) -> Result<Vec<Value>, String> {
    Ok(list.into_iter().map(|b| Value::Brep(Arc::new(b))).collect())
}
fn out_cage(c: Cage) -> Result<Vec<Value>, String> {
    Ok(vec![Value::Cage(Arc::new(c))])
}

type IntersectionPoint = [f64; 3];

fn vector_norm(v: IntersectionPoint) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}

fn intersection_direction(v: IntersectionPoint) -> Result<IntersectionPoint, String> {
    let len = vector_norm(v);
    if !len.is_finite() || len == 0. {
        return Err("交差イベントの接線が無効です。".into());
    }
    Ok(v.map(|x| x / len))
}

/// Recognize the overlap cases which the point-only bridge cannot represent.
/// This is not a new intersection solver: general coincident curves still
/// require interval/provenance information from the kernel.
fn linear_spans(
    g: &crate::curve_geometry::CurveGeometry,
    stop: &dyn Fn() -> bool,
) -> Result<Option<Vec<(IntersectionPoint, IntersectionPoint)>>, String> {
    if !g.as_nurbs().is_some_and(|curve| curve.degree() == 1) {
        return Ok(None);
    }
    let breaks = g.breaks();
    let mut spans = Vec::with_capacity(breaks.len().saturating_sub(1));
    for pair in breaks.windows(2) {
        cancelled(stop)?;
        let a = g.point(pair[0])?;
        let b = g.point(pair[1])?;
        if vector_norm(crate::engine::sub(b, a)) > 0. {
            spans.push((a, b));
        }
    }
    Ok(Some(spans))
}

fn positive_linear_overlap(
    a0: IntersectionPoint,
    a1: IntersectionPoint,
    b0: IntersectionPoint,
    b1: IntersectionPoint,
    tolerance: f64,
) -> Result<bool, String> {
    use crate::engine::{cross, dot, sub};
    let da = sub(a1, a0);
    let db = sub(b1, b0);
    let (la, lb) = (vector_norm(da), vector_norm(db));
    if !la.is_finite() || !lb.is_finite() {
        return Err("交差区間の長さが無効です。".into());
    }
    if la == 0. || lb == 0. {
        return Ok(false);
    }
    let u = intersection_direction(da)?;
    let v = intersection_direction(db)?;
    if vector_norm(cross(u, v)) > kb::tol::ANGLE
        || vector_norm(cross(sub(b0, a0), u)) > tolerance
        || vector_norm(cross(sub(b1, a0), u)) > tolerance
    {
        return Ok(false);
    }
    let (s, t) = (dot(sub(b0, a0), u), dot(sub(b1, a0), u));
    Ok(s.max(t).min(la) - s.min(t).max(0.) > tolerance)
}

const CURVE_OVERLAP_ERROR: &str =
    "重複区間の交差イベントは未対応です。交点だけでは表現できません。";

fn reject_known_curve_overlap(
    a: &crate::curve_geometry::CurveGeometry,
    b: &crate::curve_geometry::CurveGeometry,
    stop: &dyn Fn() -> bool,
) -> Result<(), String> {
    let overlap_error = CURVE_OVERLAP_ERROR;
    if a == b || a == &b.reversed() {
        return Err(overlap_error.into());
    }
    let (Some(a_spans), Some(b_spans)) = (linear_spans(a, stop)?, linear_spans(b, stop)?) else {
        return Ok(());
    };
    let tolerance = kb::tol::ABS * 10.;
    for &(a0, a1) in &a_spans {
        for &(b0, b1) in &b_spans {
            cancelled(stop)?;
            if positive_linear_overlap(a0, a1, b0, b1, tolerance)? {
                return Err(overlap_error.into());
            }
        }
    }
    Ok(())
}

fn curve_curve_points(
    a: &crate::model::Curve,
    b: &crate::model::Curve,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<IntersectionPoint>, String> {
    cancelled(stop)?;
    let ga = crate::curve_nodes::geometry(a)?;
    let gb = crate::curve_nodes::geometry(b)?;
    reject_known_curve_overlap(&ga, &gb, stop)?;
    // Coincident stretches the kernel finds on any curve kind (arcs of one
    // circle, identical NURBS spans) follow the same point-only contract.
    let report = kb::curve_curve_report(a, b, stop)?;
    if !report.overlaps.is_empty() {
        return Err(CURVE_OVERLAP_ERROR.into());
    }
    Ok(report.points)
}

/// Recheck every degree-one knot span before publishing a recovered parameter.
/// Shared knot endpoints are one parameter; a closed curve's 0/1 seam is one
/// canonical parameter. Distinct preimages are ambiguous and must not be guessed.
fn linear_parameter_candidates(
    g: &crate::curve_geometry::CurveGeometry,
    p: IntersectionPoint,
    stop: &dyn Fn() -> bool,
) -> Result<Option<Vec<f64>>, String> {
    let Some(nurbs) = g.as_nurbs().filter(|curve| curve.degree() == 1) else {
        return Ok(None);
    };
    let [native_start, native_end] = g.domain();
    let breaks = g.breaks();
    let tolerance = kb::tol::ABS * 10.;
    let mut parameters = Vec::new();
    for pair in breaks.windows(2) {
        cancelled(stop)?;
        let lo = pair[0];
        let hi = pair[1];
        let span_interval = [
            (native_end - native_start).mul_add(lo, native_start),
            (native_end - native_start).mul_add(hi, native_start),
        ];
        let span =
            crate::curve_geometry::CurveGeometry::nurbs_on_interval(nurbs.clone(), span_interval)?;
        let start = span.point(0.)?;
        let end = span.point(1.)?;
        if vector_norm(crate::engine::sub(end, start)) <= tolerance {
            if vector_norm(crate::engine::sub(start, p)) <= tolerance {
                return Err("ゼロ長区間内で交点候補の曲線パラメータが一意ではありません。".into());
            }
            continue;
        }
        let local = span.closest_parameter(p, stop)?;
        if vector_norm(crate::engine::sub(span.point(local)?, p)) <= tolerance {
            parameters.push(lo + (hi - lo) * local);
        }
    }
    parameters.sort_by(f64::total_cmp);
    parameters.dedup_by(|a, b| (*a - *b).abs() <= 1e-10);
    if g.closed()?
        && parameters.iter().any(|t| *t <= 1e-10)
        && parameters.iter().any(|t| *t >= 1. - 1e-10)
    {
        parameters.retain(|t| *t < 1. - 1e-10);
    }
    Ok(Some(parameters))
}

/// A closest parameter alone is not evidence of a valid correspondence.
/// Check the residual and reject multiple linear-span preimages before publishing.
fn checked_intersection_parameter(
    g: &crate::curve_geometry::CurveGeometry,
    p: IntersectionPoint,
    stop: &dyn Fn() -> bool,
) -> Result<f64, String> {
    let mut t = g.closest_parameter(p, stop)?;
    let tolerance = kb::tol::ABS * 10.;
    let residual = vector_norm(crate::engine::sub(g.point(t)?, p));
    if !(0. ..=1.).contains(&t) || !residual.is_finite() || residual > tolerance {
        return Err("交点候補の曲線パラメータを許容差内で復元できません。".into());
    }
    if let Some(parameters) = linear_parameter_candidates(g, p, stop)? {
        if parameters.len() > 1 {
            return Err(
                "同じ交差点に複数の曲線パラメータが対応します。点だけからイベントを一意に復元できません。"
                    .into(),
            );
        }
        let candidate = parameters
            .first()
            .copied()
            .ok_or("交点候補の曲線パラメータを各直線区間で再確認できません。")?;
        let closed_seam_alias = g.closed()? && candidate <= 1e-10 && t >= 1. - 1e-10;
        if closed_seam_alias {
            t = 0.;
        } else if (candidate - t).abs() > 1e-7 {
            return Err("交点候補の最近接パラメータと一意な区間パラメータが一致しません。".into());
        } else {
            t = candidate;
        }
    } else if g.closed()?
        && vector_norm(crate::engine::sub(g.point(0.)?, p)) <= tolerance
        && vector_norm(crate::engine::sub(g.point(1.)?, p)) <= tolerance
    {
        // A non-NURBS closed curve can still expose its seam alias deterministically.
        t = 0.;
    }
    Ok(t)
}

fn curve_curve_companion(
    kind: K,
    a: &crate::model::Curve,
    b: &crate::model::Curve,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    let hits = curve_curve_points(a, b, stop)?;
    if hits.len() > kb::limits::MAX_PIECES {
        return Err("交差イベントが多すぎます。入力を分割してください。".into());
    }
    let ga = crate::curve_nodes::geometry(a)?;
    let gb = crate::curve_nodes::geometry(b)?;
    hits.into_iter()
        .map(|p| {
            cancelled(stop)?;
            // Recover both before publishing either companion; an unresolved
            // correspondence must not silently shift the output list.
            let ta = checked_intersection_parameter(&ga, p, stop)?;
            let tb = checked_intersection_parameter(&gb, p, stop)?;
            let value = match kind {
                K::ExactCurveCurveParamA => ta,
                K::ExactCurveCurveParamB => tb,
                K::ExactCurveCurveEventKind => {
                    let ua = intersection_direction(ga.derivatives(ta)?[1])?;
                    let ub = intersection_direction(gb.derivatives(tb)?[1])?;
                    if vector_norm(crate::engine::cross(ua, ub)) <= 1e-6 {
                        1.
                    } else {
                        0.
                    }
                }
                _ => return Err("不明な交差イベント出力です。".into()),
            };
            Ok(Value::Number(value))
        })
        .collect()
}

/// Item-wise evaluation.
pub fn run(kind: K, a: &[&Value], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    match kind {
        K::ExactBox => out(kb::box_solid(num(a, 0)?, num(a, 1)?, num(a, 2)?, stop)?),
        K::ExactCylinder => out(kb::cylinder(
            [0.; 3],
            [0., 0., 1.],
            num(a, 0)?,
            num(a, 1)?,
            stop,
        )?),
        K::ExactSphere => out(kb::sphere([0.; 3], num(a, 0)?, stop)?),
        K::ExactTorus => out(kb::torus(num(a, 0)?, num(a, 1)?, stop)?),
        K::ExactExtrude => out(kb::extrude(curve(a, 0)?, &[], num(a, 1)?, stop)?),
        K::ExactRevolve => out(kb::revolve(
            curve(a, 0)?,
            [0.; 3],
            [0., 0., 1.],
            num(a, 1)?,
            stop,
        )?),
        K::ExactSweep1 => out(kb::sweep1(curve(a, 0)?, curve(a, 1)?, stop)?),
        K::ExactSweep2 => out(kb::sweep2(curve(a, 0)?, curve(a, 1)?, curve(a, 2)?, stop)?),
        K::ExactRebuildCurve => {
            let source = curve(a, 0)?;
            let count = num(a, 1)?;
            let degree = num(a, 2)?;
            if count.fract() != 0.
                || degree.fract() != 0.
                || !(2. ..=128.).contains(&count)
                || !(1. ..=11.).contains(&degree)
                || degree >= count
            {
                return Err(
                    "制御点数は2〜128、次数は1〜11かつ制御点数未満の整数にしてください。".into(),
                );
            }
            let c = kb::rebuild_curve(source, count as usize, degree as usize, stop)?;
            Ok(vec![Value::Curve(Arc::new(c))])
        }
        K::ExactCurveCurve => Ok(curve_curve_points(curve(a, 0)?, curve(a, 1)?, stop)?
            .into_iter()
            .map(Value::Point)
            .collect()),
        K::ExactCurveCurveParamA | K::ExactCurveCurveParamB | K::ExactCurveCurveEventKind => {
            curve_curve_companion(kind, curve(a, 0)?, curve(a, 1)?, stop)
        }
        K::ExactCurveBrep => Ok(kb::curve_brep(curve(a, 0)?, brep(a, 1)?, stop)?
            .into_iter()
            .map(Value::Point)
            .collect()),
        K::ExactBrepBrep => {
            let (a, b) = (brep(a, 0)?, brep(a, 1)?);
            if Arc::ptr_eq(a, b) {
                return Err(
                    "同一 B-rep の重複面は交線・孤立点として表現できないため未対応です。".into(),
                );
            }
            Ok(kb::brep_brep(a, b, stop)?
                .into_iter()
                .map(|c| Value::Curve(Arc::new(c)))
                .collect())
        }
        K::ExactUnion => out(kb::boolean(brep(a, 0)?, brep(a, 1)?, Bool::Union, stop)?),
        K::ExactDifference => out(kb::boolean(
            brep(a, 0)?,
            brep(a, 1)?,
            Bool::Difference,
            stop,
        )?),
        K::ExactIntersection => out(kb::boolean(
            brep(a, 0)?,
            brep(a, 1)?,
            Bool::Intersection,
            stop,
        )?),
        K::ExactFillet => {
            let only: Vec<usize> = index(num(a, 2)?).into_iter().collect();
            out(kb::fillet(brep(a, 0)?, num(a, 1)?, &only, stop)?)
        }
        K::ExactChamfer => {
            let only: Vec<usize> = index(num(a, 2)?).into_iter().collect();
            out(kb::chamfer(brep(a, 0)?, num(a, 1)?, &only, stop)?)
        }
        K::ExactShell => {
            let b = brep(a, 0)?;
            let opening = num(a, 2).map_err(|e| format!("開ける面番号: {e}"))?;
            let open = match opening {
                -2.0 => None,
                -1.0 => Some(usize::MAX),
                v if v.is_finite() && v >= 0. && v.fract() == 0. && v < b.face_count() as f64 => {
                    Some(v as usize)
                }
                v => {
                    return Err(format!(
                        "開ける面番号 {v} は -2、-1、または存在する面の整数番号にしてください。"
                    ));
                }
            };
            out(kb::shell(b, num(a, 1)?, open, stop)?)
        }
        K::ExactCapHoles => out(kb::cap_holes(brep(a, 0)?, stop)?),
        K::ExactBrepMesh => {
            let shape = brep(a, 0)?;
            match if a.get(1).is_some() { num(a, 1)? } else { 0. } {
                0. => as_shared_mesh(shape.preview(), stop),
                1. => as_mesh(kb::fine_small_brep_mesh(shape, stop)?, stop),
                _ => Err("「精細」は 0（通常）か 1（小形状）を指定してください。".into()),
            }
        }
        K::ExactMove => out(kb::translate(
            brep(a, 0)?,
            [num(a, 1)?, num(a, 2)?, num(a, 3)?],
            stop,
        )?),
        K::ExactArea => Ok(vec![Value::Number(ko::exact_area(brep(a, 0)?, stop)?)]),
        K::ExactCentroid => {
            let b = brep(a, 0)?;
            if b.is_closed() {
                return Ok(vec![Value::Point(ko::mass_properties(b, stop)?.centroid)]);
            }
            if b.native_is_closed() {
                cancelled(stop)?;
                return Err(
                    "B-rep の位相は閉じていますが、表示用メッシュは閉じていません。体積重心は求められません。"
                        .into(),
                );
            }
            let centroid = b.body().certified_planar_area_centroid(stop);
            cancelled(stop)?;
            let centroid = centroid.ok_or(
                "この開いた B-rep の面積重心は求められません。直線・円弧で囲まれた平面を使うか、「穴をふさぐ」で閉じてください。",
            )?;
            Ok(vec![Value::Point(kb::p3(centroid))])
        }
        K::ExactVolume => {
            let v = brep(a, 0)?
                .volume()
                .ok_or("開いた B-rep には体積がありません。「穴をふさぐ」で閉じてください。")?;
            Ok(vec![Value::Number(v)])
        }
        K::SubdBoxCage => out_cage(Cage::box_cage(num(a, 0)?, num(a, 1)?, num(a, 2)?, stop)?),
        K::SubdCylinderCage => out_cage(Cage::cylinder_cage(
            num(a, 0)?,
            num(a, 1)?,
            num(a, 2)? as usize,
            num(a, 3)? as usize,
            num(a, 4)?,
            stop,
        )?),
        K::SubdSubdivide => {
            let mut c = cage(a, 0)?.as_ref().clone();
            for _ in 0..(num(a, 1)? as usize).clamp(1, 3) {
                c = c.subdivide(stop)?;
            }
            out_cage(c)
        }
        K::SubdCrease => out_cage(cage(a, 0)?.crease(&[num(a, 1)? as usize], stop)?),
        K::SubdExtrudeFace => {
            out_cage(cage(a, 0)?.extrude_face(num(a, 1)? as usize, num(a, 2)?, stop)?)
        }
        K::SubdToBrep => out(cage(a, 0)?.to_brep_refined(
            num(a, 1)? != 0.,
            num(a, 2).unwrap_or(0.).max(0.) as usize,
            stop,
        )?),
        K::SubdToMesh => as_shared_mesh(cage(a, 0)?.preview(), stop),
        K::SubdPlaneCage => out_cage(Cage::plane_cage(
            num(a, 0)?,
            num(a, 1)?,
            num(a, 2)? as usize,
            num(a, 3)? as usize,
            stop,
        )?),
        K::SubdQuadballCage => {
            out_cage(Cage::quadball_cage(num(a, 0)?, num(a, 1)? as usize, stop)?)
        }
        K::ExactTrimPlane => out(ko::trim_by_plane(
            brep(a, 0)?,
            num(a, 1)?,
            num(a, 2)? != 0.,
            stop,
        )?),
        K::ExactFilletVariable => out(ko::fillet_variable(
            brep(a, 0)?,
            num(a, 1)? as usize,
            num(a, 2)?,
            num(a, 3)?,
            stop,
        )?),
        K::ExactOffsetSurface => out(ko::offset_surface(brep(a, 0)?, num(a, 1)?, stop)?),
        K::ExactDraft => out(ko::draft(brep(a, 0)?, num(a, 1)?, stop)?),
        K::ExactMirror => outs(ko::mirror(
            brep(a, 0)?,
            num(a, 1)? as usize,
            num(a, 2)? != 0.,
            stop,
        )?),
        K::ExactLinearArray => outs(ko::linear_array(
            brep(a, 0)?,
            [num(a, 2)?, num(a, 3)?, num(a, 4)?],
            num(a, 1)? as usize,
            stop,
        )?),
        K::ExactPolarArray => outs(ko::polar_array(
            brep(a, 0)?,
            num(a, 1)? as usize,
            num(a, 2)?,
            stop,
        )?),
        K::ExactPipe => out(ko::pipe(curve(a, 0)?, num(a, 1)?, stop)?),
        K::ExactPatch => out(ko::planar_patch(curve(a, 0)?, stop)?),
        K::ExactBlendCurve => Ok(vec![Value::Curve(Arc::new(ko::blend_curve(
            curve(a, 0)?,
            curve(a, 1)?,
            num(a, 2)? != 0.,
            num(a, 3)?,
            stop,
        )?))]),
        K::ExactMatchCurve => Ok(vec![Value::Curve(Arc::new(ko::match_curve(
            curve(a, 0)?,
            curve(a, 1)?,
            num(a, 2)? as usize,
            stop,
        )?))]),
        K::ExactContinuity => Ok(ko::continuity(curve(a, 0)?, curve(a, 1)?)?
            .into_iter()
            .map(Value::Number)
            .collect()),
        K::ExactCurvatureComb => {
            Ok(
                ko::curvature_comb(curve(a, 0)?, num(a, 1)? as usize, num(a, 2)?, stop)?
                    .into_iter()
                    .map(|c| Value::Curve(Arc::new(c)))
                    .collect(),
            )
        }
        K::ExactOffsetCurve => Ok(vec![Value::Curve(Arc::new(ko::offset_curve(
            curve(a, 0)?,
            num(a, 1)?,
            stop,
        )?))]),
        K::SubdCageEdit => out_cage(cage(a, 0)?.as_ref().clone()),
        K::SubdTsplinePatch => out_cage(Cage::tspline_patch(
            num(a, 0)?,
            num(a, 1)?,
            num(a, 2)? as usize,
            num(a, 3)? as usize,
            num(a, 4)?,
            stop,
        )?),
        K::ExactThicken => out(ko::thicken(
            brep(a, 0)?,
            num(a, 1)?,
            num(a, 2)? != 0.,
            stop,
        )?),
        K::ExactFilletG2 => out(ko::advanced_fillet(
            brep(a, 0)?,
            num(a, 1)?,
            num(a, 2)?,
            true,
            stop,
        )?),
        K::ExactFilletChord => out(ko::advanced_fillet(
            brep(a, 0)?,
            num(a, 1)?,
            num(a, 2)?,
            false,
            stop,
        )?),
        K::ExactChamferAngle | K::ExactChamferUnequal => out(ko::advanced_chamfer(
            brep(a, 0)?,
            num(a, 1)?,
            num(a, 2)?,
            num(a, 3)?,
            num(a, 4)?,
            kind == K::ExactChamferAngle,
            stop,
        )?),
        K::ExactOffsetSolid => out(ko::offset_solid_edit(brep(a, 0)?, None, num(a, 1)?, stop)?),
        K::ExactMoveFaceNormal => out(ko::offset_solid_edit(
            brep(a, 0)?,
            Some(num(a, 1)?),
            num(a, 2)?,
            stop,
        )?),
        K::ExactDeleteFace => out(ko::delete_face_healed(brep(a, 0)?, num(a, 1)?, stop)?),
        K::ExactExtendSurface => out(ko::extend_surface_edit(
            brep(a, 0)?,
            num(a, 1)?,
            num(a, 2)?,
            num(a, 3)?,
            stop,
        )?),
        K::ExactHeal => out(ko::heal_brep(brep(a, 0)?, num(a, 1)?, stop)?),
        K::ExactHealReport => Ok(ko::preview_brep_heal(brep(a, 0)?, num(a, 1)?, stop)?
            .1
            .numbers()
            .into_iter()
            .map(Value::Number)
            .collect()),
        K::ExactStitch => out(ko::stitch_surfaces(
            brep(a, 0)?,
            brep(a, 1)?,
            num(a, 2)?,
            stop,
        )?),
        K::ExactOffsetSelectedSurface => out(ko::offset_selected_surface(
            brep(a, 0)?,
            num(a, 1)?,
            num(a, 2)?,
            num(a, 3)?,
            stop,
        )?),
        K::ExactZebra => as_mesh(
            ko::zebra(brep(a, 0)?, num(a, 1)?, num(a, 2)? as usize, stop)?,
            stop,
        ),
        K::ExactDraftAnalysis => as_mesh(ko::draft_analysis(brep(a, 0)?, num(a, 1)?, stop)?, stop),
        K::ExactDiagnose => Ok(ko::diagnose(brep(a, 0)?, stop)?
            .into_iter()
            .map(Value::Number)
            .collect()),
        K::ExactBlendSurface => out(ko::blend_surface(
            brep(a, 0)?,
            num(a, 1)?,
            brep(a, 2)?,
            num(a, 3)?,
            (num(a, 4)?, num(a, 5)?),
            num(a, 6)?,
            stop,
        )?),
        K::ExactMatchSurface => out(ko::match_sheet(
            brep(a, 0)?,
            num(a, 1)?,
            brep(a, 2)?,
            num(a, 3)?,
            num(a, 4)?,
            stop,
        )?),
        K::ExactTrimByPlane => out(ko::trim_by_any_plane(
            brep(a, 0)?,
            [num(a, 1)?, num(a, 2)?, num(a, 3)?],
            [num(a, 4)?, num(a, 5)?, num(a, 6)?],
            num(a, 7)? != 0.,
            stop,
        )?),
        K::ExactTrimByFace => out(ko::trim_by_face(
            brep(a, 0)?,
            brep(a, 1)?,
            index(num(a, 2)?).ok_or("面番号は 0 以上の整数にしてください")?,
            [num(a, 3)?, num(a, 4)?, num(a, 5)?],
            stop,
        )?),
        K::ExactMutualTrim => {
            let (ta, tb) = ko::mutual_trim_sheets(
                brep(a, 0)?,
                brep(a, 1)?,
                [num(a, 2)?, num(a, 3)?, num(a, 4)?],
                [num(a, 5)?, num(a, 6)?, num(a, 7)?],
                num(a, 8)? != 0.,
                stop,
            )?;
            outs(vec![ta, tb])
        }
        K::ExactSeamReport => Ok(ko::seam_report(
            brep(a, 0)?,
            num(a, 1)?,
            [num(a, 2)?, num(a, 3)?, num(a, 4)?],
            stop,
        )?
        .into_iter()
        .map(Value::Number)
        .collect()),
        K::ExactSeamEdges | K::ExactSeamMarkers => {
            let grade = num(a, 2)?;
            let only = match num(a, 7)? {
                0. => false,
                1. => true,
                _ => return Err("違反の限定は 0 または 1 を指定してください。".into()),
            };
            let field = if kind == K::ExactSeamEdges {
                num(a, 8)?
            } else {
                0.
            };
            if !(0.0..=5.0).contains(&field) || field.fract() != 0. {
                return Err("出力は 0〜5 の整数を指定してください。".into());
            }
            let failures = ko::seam_failures(
                brep(a, 0)?,
                num(a, 1)?,
                num(a, 2)?,
                num(a, 3)?,
                [num(a, 4)?, num(a, 5)?, num(a, 6)?],
                stop,
            )?;
            Ok(failures
                .into_iter()
                .filter(|f| !only || f.order as f64 == grade)
                .map(|f| {
                    if kind == K::ExactSeamMarkers {
                        return Value::Point(f.at);
                    }
                    Value::Number(match field as usize {
                        0 => f.edge as f64,
                        1 => f.order as f64,
                        5 => f.fraction,
                        i => f.maxima[i - 2],
                    })
                })
                .collect())
        }
        K::ExactCurvatureMap => as_mesh(ko::curvature_map(brep(a, 0)?, num(a, 1)?, stop)?, stop),
        K::ExactBrepFaces
        | K::ExactBrepVertices
        | K::ExactBrepFaceEdges
        | K::ExactBrepFaceNeighbors
        | K::ExactBrepTopologyClosed
        | K::ExactRemoveFace
        | K::ExactHealFace
        | K::ExactUntrimFace
        | K::ExactReverseSheet => crate::brep_edit_nodes::run(kind, a, stop),
        _ => Err("このノードはリスト評価が必要です。".into()),
    }
}

fn curves(list: &[Value]) -> Result<Vec<&crate::model::Curve>, String> {
    list.iter()
        .map(|v| match v {
            Value::Curve(c) => Ok(c.as_ref()),
            _ => Err("曲線のリストを接続してください。".to_string()),
        })
        .collect()
}

/// List evaluation (one branch).
pub fn run_list(
    kind: K,
    lists: &[&[Value]],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    let first = lists.first().copied().unwrap_or(&[]);
    match kind {
        K::ExactLoft => {
            let smooth = lists
                .get(1)
                .and_then(|l| l.first())
                .map(Value::number)
                .transpose()?
                .unwrap_or(1.)
                != 0.;
            out(kb::loft(&curves(first)?, smooth, stop)?)
        }
        K::ExactLoftSurface => out(kb::loft_sheet(&curves(first)?, stop)?),
        K::ExactNetworkSurface => {
            let second = lists.get(1).copied().unwrap_or(&[]);
            out(kb::network_surface(
                &curves(first)?,
                &curves(second)?,
                stop,
            )?)
        }
        K::ExactFilletEach => {
            let [Value::Brep(body)] = first else {
                return Err("枝ごとに B-rep をちょうど1個指定してください。".into());
            };
            let edges = lists.get(1).copied().unwrap_or(&[]);
            let radii = lists.get(2).copied().unwrap_or(&[]);
            if edges.len() != radii.len() || !(1..=1000).contains(&edges.len()) {
                return Err("稜線番号と半径は同じ長さ（1〜1000）のリストにしてください。".into());
            }
            let edges = edges
                .iter()
                .map(Value::number)
                .collect::<Result<Vec<_>, _>>()?;
            let radii = radii
                .iter()
                .map(Value::number)
                .collect::<Result<Vec<_>, _>>()?;
            out(ko::fillet_each_edit(body, &edges, &radii, stop)?)
        }
        K::ExactShellMulti => {
            let [Value::Brep(body)] = first else {
                return Err("枝ごとに B-rep をちょうど1個指定してください。".into());
            };
            let thickness = match lists.get(1).copied().unwrap_or(&[]) {
                [value] => value.number()?,
                [] => return Err("厚みを指定してください。".into()),
                _ => {
                    return Err(
                        "厚みは枝ごとに1個だけ指定してください。複数の厚みを試す場合は「枝を分ける」を使ってください。"
                            .into(),
                    );
                }
            };
            let face_values = lists.get(2).copied().unwrap_or(&[]);
            let faces = face_values
                .iter()
                .map(|value| {
                    let number = value.number()?;
                    if number.fract() != 0. {
                        return Err(format!(
                            "開ける面番号 {number} は 0 以上の整数にしてください。"
                        ));
                    }
                    index(number).ok_or_else(|| {
                        format!("開ける面番号 {number} は 0 以上の整数にしてください。")
                    })
                })
                .collect::<Result<Vec<usize>, String>>()?;
            out(ko::shell_faces(body, thickness, &faces, stop)?)
        }
        K::ExactTrimRegions => {
            let [Value::Brep(body)] = first else {
                return Err("枝ごとに B-rep をちょうど1個指定してください。".into());
            };
            let tool = match lists.get(1).copied().unwrap_or(&[]) {
                [Value::Brep(tool)] => tool,
                [_] => return Err("ツールには B-rep の面を指定してください。".into()),
                [] => return Err("ツールの B-rep を指定してください。".into()),
                _ => {
                    return Err(
                        "ツールは枝ごとに1個だけ指定してください。複数のツールを試す場合は「枝を分ける」を使ってください。"
                            .into(),
                    );
                }
            };
            let face = match lists.get(2).copied().unwrap_or(&[]) {
                [value] => value.number()?,
                [] => return Err("ツールの面番号を指定してください。".into()),
                _ => {
                    return Err(
                        "ツールの面番号は枝ごとに1個だけ指定してください。複数の面番号を試す場合は「枝を分ける」を使ってください。"
                            .into(),
                    );
                }
            };
            let face = index(face).ok_or("面番号は 0 以上の整数にしてください")?;
            let keep_values = lists.get(3).copied().unwrap_or(&[]);
            if keep_values.is_empty() {
                return Err("残す点を 1 個以上指定してください。".into());
            }
            let keep = keep_values
                .iter()
                .map(|value| match value {
                    Value::Point(point) => Ok(*point),
                    _ => Err("残す点は点のリストで指定してください。".into()),
                })
                .collect::<Result<Vec<[f64; 3]>, String>>()?;
            out(ko::trim_by_face_regions(body, tool, face, &keep, stop)?)
        }
        K::ExactTrimByCurve => {
            let [Value::Brep(body)] = first else {
                return Err("枝ごとに B-rep をちょうど1個指定してください。".into());
            };
            let curve = match lists.get(1).copied().unwrap_or(&[]) {
                [Value::Curve(curve)] => curve,
                [] => return Err("曲線を指定してください。".into()),
                [other] => {
                    return Err(format!(
                        "曲線には曲線を指定してください（現在: {}）。",
                        other.kind().label()
                    ));
                }
                _ => {
                    return Err(
                        "曲線は枝ごとに1本だけ指定してください。複数の曲線は「枝を分ける」で1本ずつ分けてください。"
                            .into(),
                    );
                }
            };
            let mut along = [0.; 3];
            for (slot, (index, name)) in
                along
                    .iter_mut()
                    .zip([(2, "掃引方向 X"), (3, "掃引方向 Y"), (4, "掃引方向 Z")])
            {
                *slot = match lists.get(index).copied().unwrap_or(&[]) {
                    [value] => value.number()?,
                    [] => return Err(format!("{name}を指定してください。")),
                    _ => return Err(format!("{name}は枝ごとに1個だけ指定してください。")),
                };
            }
            let keep_values = lists.get(5).copied().unwrap_or(&[]);
            if keep_values.is_empty() {
                return Err("残す点を 1 個以上指定してください。".into());
            }
            let keep = keep_values
                .iter()
                .map(|value| match value {
                    Value::Point(point) => Ok(*point),
                    _ => Err("残す点は点のリストで指定してください。".into()),
                })
                .collect::<Result<Vec<[f64; 3]>, String>>()?;
            out(ko::trim_by_curve(body, curve, along, &keep, stop)?)
        }
        _ => Err("このノードはリスト評価に対応していません。".into()),
    }
}

pub(crate) fn step_text(inputs: &[Tree], stop: &dyn Fn() -> bool) -> Result<String, String> {
    let bodies: Vec<&BrepValue> = inputs
        .iter()
        .flat_map(|t| t.branches.values())
        .flatten()
        .filter_map(|value| match value {
            Value::Brep(brep) => Some(brep.as_ref()),
            _ => None,
        })
        .collect();
    kb::step_export(&bodies, stop)
}

pub(crate) fn iges_text(inputs: &[Tree], stop: &dyn Fn() -> bool) -> Result<String, String> {
    let bodies: Vec<&BrepValue> = inputs
        .iter()
        .flat_map(|t| t.branches.values())
        .flatten()
        .filter_map(|value| match value {
            Value::Brep(brep) => Some(brep.as_ref()),
            _ => None,
        })
        .collect();
    kb::iges_export(&bodies, stop)
}

fn check_step_extension(path: &Path) -> Result<(), String> {
    if path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["step", "stp", "iges", "igs"]
                .iter()
                .any(|e| ext.eq_ignore_ascii_case(e))
        })
    {
        Ok(())
    } else {
        Err("拡張子が .step / .stp / .iges / .igs のファイルを指定してください。".into())
    }
}

/// Whether the path names an IGES file (by extension).
fn is_iges(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("iges") || ext.eq_ignore_ascii_case("igs"))
}

/// Saves a STEP export node using its evaluated upstream data. The caller confirms
/// any overwrite before invoking this entry point.
pub fn write_step(path: &Path, node: &Node, evaluation: &Evaluation) -> Result<usize, String> {
    if node.kind != K::ExactStepExport || node.off {
        return Err("STEP 書き出しノードを有効にしてください。".into());
    }
    check_step_extension(path)?;
    let stop = || false;
    let inputs: Vec<Tree> = node_inputs(node, &evaluation.outputs, &stop)?
        .into_iter()
        .map(std::borrow::Cow::into_owned)
        .collect();
    let text = if is_iges(path) {
        iges_text(&inputs, &stop)?
    } else {
        step_text(&inputs, &stop)?
    };
    crate::persistence::atomic_write(path, |file| file.write_all(text.as_bytes()))?;
    Ok(text.len())
}

pub(crate) fn read_3dm_breps(path: &str, stop: &dyn Fn() -> bool) -> Result<Tree, String> {
    cancelled(stop)?;
    let bodies = crate::import::read_brep_file(path, stop)?;
    Ok(Tree {
        branches: BTreeMap::from([(
            vec![0],
            bodies
                .into_iter()
                .map(|body| Value::Brep(Arc::new(body)))
                .collect(),
        )]),
    })
}

pub(crate) fn read_step(path: &str, stop: &dyn Fn() -> bool) -> Result<Tree, String> {
    cancelled(stop)?;
    let path = path.trim();
    if path.is_empty() {
        return Err("「ファイルを選ぶ」から .step / .stp ファイルを指定してください。".into());
    }
    let path = Path::new(path);
    check_step_extension(path)?;
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("STEP ファイルを開けません（{e}）。パスを確認してください。"))?;
    if !meta.is_file() {
        return Err("フォルダーではなくファイルを選んでください。".into());
    }
    let max_bytes = kb::limits::MAX_STEP_BYTES as u64;
    if meta.len() > max_bytes {
        return Err("STEP ファイルが大きすぎます。".into());
    }
    let mut text = String::new();
    File::open(path)
        .and_then(|file| file.take(max_bytes + 1).read_to_string(&mut text))
        .map_err(|e| format!("STEP ファイルを読めません（{e}）。"))?;
    let bodies = if is_iges(path) {
        kb::iges_import(&text, stop)?
    } else {
        kb::step_import(&text, stop)?
    };
    Ok(Tree {
        branches: BTreeMap::from([(
            vec![0],
            bodies
                .into_iter()
                .map(|body| Value::Brep(Arc::new(body)))
                .collect(),
        )]),
    })
}

/// ケージ編集: every cage of the input with the node's edit list (`script`, JSON) applied.
pub fn run_cage_edit(
    node: &Node,
    inputs: &[Tree],
    stop: &dyn Fn() -> bool,
) -> Result<Tree, String> {
    let input = inputs.first().ok_or("ケージを接続してください。")?;
    let mut out = Tree::default();
    for (path, values) in &input.branches {
        let mut list = Vec::with_capacity(values.len());
        for v in values {
            cancelled(stop)?;
            match v {
                Value::Cage(c) => {
                    list.push(Value::Cage(Arc::new(c.apply_edits(&node.script, stop)?)))
                }
                _ => return Err("ケージを接続してください。".into()),
            }
        }
        out.branches.insert(path.clone(), list);
    }
    Ok(out)
}

#[cfg(test)]
mod brep_mesh_boundary_tests {
    use super::*;
    use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};
    use solidcraft_kernel::{box_solid, patch_region};

    #[test]
    fn normal_brep_mesh_keeps_the_new_key_out_of_legacy_project_bytes() {
        use crate::graph_api::{API_VERSION, Edit, Request, apply};
        let mut g = crate::model::Graph::default();
        let id = g.add(K::ExactBrepMesh, [0.; 2]).unwrap();
        let node = || id.to_string();
        let edit = |g: &mut crate::model::Graph, op| {
            apply(
                g,
                &Request {
                    api_version: API_VERSION,
                    edits: vec![op],
                },
            )
            .unwrap();
        };
        let normal = serde_json::to_vec(&g).unwrap();
        assert!(!g.node(id).unwrap().params.contains_key("fine"));
        for reset in [true, false] {
            edit(
                &mut g,
                Edit::Set {
                    node: node(),
                    input: "fine".into(),
                    value: 1.,
                },
            );
            assert_eq!(g.node(id).unwrap().params.get("fine"), Some(&1.));
            assert_ne!(serde_json::to_vec(&g).unwrap(), normal);
            let restored = if reset {
                Edit::Reset {
                    node: node(),
                    input: "fine".into(),
                }
            } else {
                Edit::Set {
                    node: node(),
                    input: "fine".into(),
                    value: 0.,
                }
            };
            edit(&mut g, restored);
            assert!(!g.node(id).unwrap().params.contains_key("fine"));
            assert_eq!(serde_json::to_vec(&g).unwrap(), normal);
        }
    }

    #[test]
    fn fine_mesh_envelope_catches_a_cylinder_whose_topology_undershoots_its_span() {
        let stop = &|| false;
        for height in [2.625, 2.6875] {
            let source = kb::cylinder([0.; 3], [0., 0., 1.], 1.5, height, stop).unwrap();
            assert!(source.native_is_closed());
            assert!(source.body().size() < 5.);
            let original = Arc::clone(source.preview());
            let brep = Value::Brep(Arc::new(source));
            let normal = run(K::ExactBrepMesh, &[&brep], stop).unwrap();
            let [Value::Mesh(copy)] = normal.as_slice() else {
                panic!("ordinary mesh");
            };
            assert!(Arc::ptr_eq(copy, &original));
            let fine = run(K::ExactBrepMesh, &[&brep, &Value::Number(1.)], stop);
            if height == 2.625 {
                let output = fine.unwrap();
                let [Value::Mesh(mesh)] = output.as_slice() else {
                    panic!("fine mesh");
                };
                assert!(kb::is_watertight(mesh));
            } else {
                assert!(fine.unwrap_err().contains("メッシュ外形が対角5 mm以下"));
            }
            let normal_again = run(K::ExactBrepMesh, &[&brep], stop).unwrap();
            assert_eq!(normal_again, normal);
        }
    }

    #[test]
    fn opt_in_small_brep_mesh_keeps_the_existing_preview_and_improves_the_lens() {
        let stop = &|| false;
        let input = include_str!("../tests/fixtures/brep-mesh-lens-quality.step");
        let mut bodies = kb::step_import(input, stop).unwrap();
        assert_eq!(bodies.len(), 1);
        let origin = bodies.remove(0);
        let far = kb::translate(&origin, [32768., -16384., 8192.], stop).unwrap();
        for shape in [origin, far] {
            let native = Arc::new(shape);
            let serialized = solidcraft_kernel::encode_native_body(native.body()).unwrap();
            let base = Arc::clone(native.preview());
            let source = Value::Brep(Arc::clone(&native));
            let normal = Value::Number(0.);
            for inputs in [vec![&source], vec![&source, &normal]] {
                let values = run(K::ExactBrepMesh, &inputs, stop).unwrap();
                let [Value::Mesh(ordinary)] = values.as_slice() else {
                    panic!("ordinary mesh expected")
                };
                assert!(Arc::ptr_eq(ordinary, &base));
            }
            let values = run(K::ExactBrepMesh, &[&source, &Value::Number(1.)], stop).unwrap();
            let [Value::Mesh(fine)] = values.as_slice() else {
                panic!("fine mesh expected")
            };
            assert!(!Arc::ptr_eq(fine, &base));
            assert_eq!((base.triangles.len(), fine.triangles.len()), (60, 240));
            assert!(kb::is_watertight(fine));
            let truth = 1. / 32.;
            let coarse_error = (kb::mesh_volume(&base) - truth).abs();
            assert!((kb::mesh_volume(fine) - truth).abs() < coarse_error * 0.3);
            assert!(Arc::ptr_eq(native.preview(), &base));
            assert_eq!(
                solidcraft_kernel::encode_native_body(native.body()).unwrap(),
                serialized
            );
            assert!(run(K::ExactBrepMesh, &[&source, &Value::Number(0.5)], stop).is_err());
            assert!(run(K::ExactBrepMesh, &[&source, &Value::Number(1.)], &|| true).is_err());
        }
        let large = Value::Brep(Arc::new(kb::box_solid(20., 20., 20., stop).unwrap()));
        assert!(run(K::ExactBrepMesh, &[&large, &Value::Number(1.)], stop).is_err());
        assert!(run(K::ExactBrepMesh, &[&large], stop).is_ok());
    }

    #[test]
    fn brep_to_preview_mesh_does_not_close_an_open_sheet() {
        let stop = &|| false;
        let region = Region2 {
            outer: Loop2::polygon(&[
                Vec2::new(0., 0.),
                Vec2::new(2., 0.),
                Vec2::new(2., 2.),
                Vec2::new(0., 2.),
            ]),
            holes: Vec::new(),
        };
        let sheet = patch_region(&Plane::XY, &region).unwrap();
        let solid = box_solid(Vec3::ZERO, Vec3::new(2., 2., 2.)).unwrap();
        for (body, closed) in [(sheet, false), (solid, true)] {
            let source = Value::Brep(Arc::new(BrepValue::new(body, stop).unwrap()));
            let rendered = run(K::ExactBrepMesh, &[&source], stop).unwrap();
            let [mesh @ Value::Mesh(_)] = rendered.as_slice() else {
                panic!("one preview mesh expected");
            };
            let report = crate::persistence::mesh_stats(&[Tree::single(mesh.clone())]).unwrap();
            assert_eq!(report.is_closed(), closed);
            assert_eq!(report.open_edges, if closed { 0 } else { 4 });
            let refined = run(K::ExactBrepMesh, &[&source, &Value::Number(1.)], stop);
            if closed {
                let refined = refined.unwrap();
                let [mesh @ Value::Mesh(_)] = refined.as_slice() else {
                    panic!("one fine mesh expected");
                };
                let fine_report =
                    crate::persistence::mesh_stats(&[Tree::single(mesh.clone())]).unwrap();
                assert!(fine_report.is_closed());
            } else {
                assert!(refined.unwrap_err().contains("閉じたネイティブB-rep専用"));
            }
        }
        assert!(
            spec(K::ExactBrepMesh)
                .description
                .contains("開いた面は閉じません")
        );
    }
}

#[cfg(test)]
mod shell_thickness_tests {
    use super::*;
    use solidcraft_geom::Vec3;

    #[test]
    fn single_shell_rejects_fractional_and_nonfinite_opening_indices() {
        let stop = &|| false;
        let body = solidcraft_kernel::box_solid(Vec3::ZERO, Vec3::new(20., 20., 20.)).unwrap();
        let b = Value::Brep(Arc::new(BrepValue::new(body, stop).unwrap()));
        let thickness = Value::Number(2.);
        for index in [0.5, -0.5, -1.5, -3., 6., f64::NAN, f64::INFINITY] {
            let value = Value::Number(index);
            let err = run(K::ExactShell, &[&b, &thickness, &value], stop).unwrap_err();
            assert!(err.contains("面番号"), "{err}");
        }
        let outward = Value::Number(-2.);
        let no_open = Value::Number(-2.);
        let err = run(K::ExactShell, &[&b, &outward, &no_open], stop).unwrap_err();
        assert!(err.contains("外向き"), "{err}");
    }

    #[test]
    fn multi_face_shell_never_silently_uses_first_thickness() {
        let stop = &|| false;
        let body = solidcraft_kernel::box_solid(Vec3::ZERO, Vec3::new(20., 20., 20.)).unwrap();
        let bodies = [Value::Brep(Arc::new(BrepValue::new(body, stop).unwrap()))];
        let faces = [Value::Number(0.)];

        for (a, b) in [(2., 7.), (7., 2.)] {
            let thicknesses = [Value::Number(a), Value::Number(b)];
            let err = run_list(K::ExactShellMulti, &[&bodies, &thicknesses, &faces], stop)
                .expect_err("branch with two thicknesses must be rejected");
            assert!(err.contains("厚みは枝ごとに1個"), "{err}");
        }
        let absent = run_list(K::ExactShellMulti, &[&bodies, &[], &faces], stop)
            .expect_err("branch with no thickness must be rejected");
        assert!(absent.contains("厚みを指定してください"), "{absent}");

        for thickness in [2., 7.] {
            let one = [Value::Number(thickness)];
            let output = run_list(K::ExactShellMulti, &[&bodies, &one, &faces], stop).unwrap();
            let [Value::Brep(shell)] = output.as_slice() else {
                panic!("one closed B-rep expected for a single thickness");
            };
            assert!(shell.is_closed());
            let expected = 8000. - (20. - 2. * thickness).powi(2) * (20. - thickness);
            let volume = shell.volume().unwrap();
            assert!((volume - expected).abs() < 1e-6, "{volume} != {expected}");
        }
    }
}

#[cfg(test)]
mod trim_regions_input_tests {
    use super::*;
    use crate::node_access::{InputAccess, for_input};
    use solidcraft_geom::Vec3;

    #[test]
    fn trim_regions_rejects_multiple_selectors_without_rejecting_keep_point_lists() {
        let stop = &|| false;
        let body = solidcraft_kernel::box_solid(Vec3::ZERO, Vec3::new(10., 10., 10.)).unwrap();
        let body = Value::Brep(Arc::new(BrepValue::new(body, stop).unwrap()));
        let bodies = [body.clone()];
        let tools = [body.clone(), body.clone()];
        let points = [Value::Point([3., 1., 1.]), Value::Point([4., 1., 1.])];
        let face = [Value::Number(0.)];

        let error = run_list(
            K::ExactTrimRegions,
            &[&bodies, &tools, &face, &points],
            stop,
        )
        .expect_err("two tools must not silently cut with the first tool");
        assert!(error.contains("ツールは枝ごとに1個"), "{error}");
        for faces in [
            [Value::Number(0.), Value::Number(7.)],
            [Value::Number(7.), Value::Number(0.)],
        ] {
            let error = run_list(
                K::ExactTrimRegions,
                &[&bodies, &bodies, &faces, &points],
                stop,
            )
            .expect_err("two face numbers must not silently select the first face");
            assert!(error.contains("ツールの面番号は枝ごとに1個"), "{error}");
        }
        let error = run_list(K::ExactTrimRegions, &[&bodies, &[], &face, &points], stop)
            .expect_err("the missing tool needs a diagnostic");
        assert!(error.contains("ツールの B-rep を指定"), "{error}");
        let error = run_list(K::ExactTrimRegions, &[&bodies, &bodies, &[], &points], stop)
            .expect_err("the missing face number needs a diagnostic");
        assert!(error.contains("ツールの面番号を指定"), "{error}");

        for index in 0..3 {
            assert_eq!(
                for_input(K::ExactTrimRegions, index),
                Some(InputAccess::SingleItem)
            );
        }
        assert_eq!(for_input(K::ExactTrimRegions, 3), Some(InputAccess::List));
    }
}

#[cfg(test)]
mod trim_by_curve_input_tests {
    use super::*;
    use crate::node_access::{InputAccess, for_input};
    use solidcraft_geom::Vec3;

    fn line_curve(a: [f64; 3], b: [f64; 3]) -> Value {
        Value::Curve(Arc::new(crate::model::Curve {
            points: vec![a, b],
            closed: false,
            geometry: None,
        }))
    }

    #[test]
    fn trim_by_curve_rejects_multiple_fields_but_keeps_a_point_list() {
        let stop = &|| false;
        let body = solidcraft_kernel::box_solid(Vec3::ZERO, Vec3::new(10., 10., 10.)).unwrap();
        let body = Value::Brep(Arc::new(BrepValue::new(body, stop).unwrap()));
        let bodies = [body];
        let one = [line_curve([0., 5., 10.], [10., 5., 10.])];
        let two = [
            line_curve([0., 5., 10.], [10., 5., 10.]),
            line_curve([0., 6., 10.], [10., 6., 10.]),
        ];
        let zero = [Value::Number(0.)];
        let points = [Value::Point([2., 2., 2.]), Value::Point([8., 2., 2.])];

        let error = run_list(
            K::ExactTrimByCurve,
            &[&bodies, &two, &zero, &zero, &zero, &points],
            stop,
        )
        .expect_err("two curves must not silently use the first field");
        assert!(error.contains("1本だけ"), "{error}");

        let other_zero = [Value::Number(0.), Value::Number(0.)];
        let error = run_list(
            K::ExactTrimByCurve,
            &[&bodies, &one, &other_zero, &zero, &zero, &points],
            stop,
        )
        .expect_err("two sweep directions must not silently use the first");
        assert!(error.contains("掃引方向 Xは枝ごとに1個"), "{error}");

        let error = run_list(
            K::ExactTrimByCurve,
            &[&bodies, &[], &zero, &zero, &zero, &points],
            stop,
        )
        .expect_err("the missing curve needs a diagnostic");
        assert!(error.contains("曲線を指定"), "{error}");

        for index in 0..=4 {
            assert_eq!(
                for_input(K::ExactTrimByCurve, index),
                Some(InputAccess::SingleItem)
            );
        }
        assert_eq!(for_input(K::ExactTrimByCurve, 5), Some(InputAccess::List));
    }
}

#[cfg(test)]
mod exact_difference_preview_tests {
    use super::*;

    #[test]
    fn exact_difference_node_keeps_solver_body_and_uses_plain_preview_only_when_unchanged() {
        let go = &|| false;
        let stock = Arc::new(kb::box_solid(12., 10., 8., go).unwrap());
        let original_native = solidcraft_kernel::encode_native_body(stock.body()).unwrap();
        let source = Value::Brep(Arc::clone(&stock));
        let tool = kb::box_solid(4., 6., 4., go).unwrap();
        for (translation, volume, preview_unchanged) in
            [([501., 1., 2.], 960., true), ([5., 1., 2.], 888., false)]
        {
            let placed = Arc::new(kb::translate(&tool, translation, go).unwrap());
            let operand = Value::Brep(Arc::clone(&placed));
            let out = run(K::ExactDifference, &[&source, &operand], go).unwrap();
            let [Value::Brep(cut)] = out.as_slice() else {
                panic!("exact difference must publish a single native B-rep");
            };
            assert!(cut.native_is_closed() && cut.mesh_is_watertight());
            assert!((cut.volume().unwrap() - volume).abs() < 1e-6);
            assert_eq!(
                Arc::ptr_eq(cut.preview(), stock.preview()),
                preview_unchanged
            );
            assert!(
                !Arc::ptr_eq(cut, &stock),
                "solver result retains independent ancestry"
            );
            let history = cut.body().history().expect("real operation history");
            assert_eq!(history.operands, 2);
            history
                .check(cut.body(), &[stock.body(), placed.body()])
                .unwrap();
            assert_eq!(
                run(K::ExactDifference, &[&source, &operand], &|| true).unwrap_err(),
                kb::STOPPED
            );
            let again = run(K::ExactDifference, &[&source, &operand], go).unwrap();
            let [Value::Brep(again)] = again.as_slice() else {
                panic!("one complete result after a cancelled node");
            };
            assert_eq!(cut, again);
            assert_eq!(cut.body().history(), again.body().history());
            assert_eq!(
                original_native,
                solidcraft_kernel::encode_native_body(stock.body()).unwrap()
            );
        }
    }
}
