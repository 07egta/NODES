//! Gコード nodes: a Grasshopper-style node set that builds G-code from a mesh.
//!
//! One value type, `Value::Gcode`, carries the whole job (printer, settings, slices,
//! toolpaths). Setting nodes change the job; 輪切り and the path nodes fill it; the
//! 書き出し node marks it for writing (the file itself is written from the inspector,
//! never during evaluation). Maths and the writer live in `gcode_job.rs`; the slicing
//! and infill routines are the ones the vase-mode export already uses (`gcode.rs`).
//!
//! Every node works on whole trees: each G-code job in the first input is processed
//! on its own and the tree layout is kept. STL stays the main export; this is a
//! sub-feature and has not been verified on a real printer.

use crate::engine::cancelled;
use crate::gcode;
use crate::gcode_job::{
    ColorBy, GcodeJob, Issue, MAX_COLOR_CHANGES, MAX_POINTS, NONPLANAR_AMPLITUDE_RANGE_MM,
    NONPLANAR_LAYER_MAX, NONPLANAR_MODE_MAX, NONPLANAR_PHASE_RANGE_DEG,
    NONPLANAR_WAVELENGTH_RANGE_MM, Nonplanar, PathKind, PathSeg, Preset, Preview, Printer,
    SPLIT_CORNER_RANGE_DEG, SPLIT_MAX_LEN_RANGE, Script, ScriptMode, Slice,
    TEXTURE_AMPLITUDE_RANGE_MM, TEXTURE_MODE_MAX, TEXTURE_TWIST_RANGE_DEG,
    TEXTURE_WAVELENGTH_RANGE_MM, TEXTURE_Z_WAVELENGTH_RANGE_MM, Texture, dist3, gradient_layers,
    validate_script,
};
use crate::model::{
    DataType as D, InputSpec, Mesh, Node, NodeKind as K, NodeSpec, Tree, Value, g, i, n,
};
use crate::persistence;
use std::collections::BTreeMap;
use std::sync::Arc;

pub const KINDS: &[K] = &[
    K::GcodePrinter,
    K::GcodeSlice,
    K::GcodeContour,
    K::GcodeSpiral,
    K::GcodeSort,
    K::GcodeSplit,
    K::GcodeExtrusion,
    K::GcodeSpeed,
    K::GcodeTemp,
    K::GcodeRetract,
    K::GcodeZHop,
    K::GcodeNonplanar,
    K::GcodeTexture,
    K::GcodeClay,
    K::GcodeStart,
    K::GcodeEnd,
    K::GcodeJoin,
    K::GcodeWrite,
    K::GcodePreview,
    K::GcodeEstimate,
    K::GcodeSafety,
    K::GcodeColorChange,
    K::GcodeColorGradient,
    K::GcodeBridge,
    K::GcodeHeightColorPlan,
    K::PrintAxisCompensation,
    K::PrintCalibrationCoupon,
    K::PrintSnapFit,
    K::PrintScrewHole,
    K::GcodeOptimize,
];

pub fn is_kind(kind: K) -> bool {
    KINDS.contains(&kind)
}

/// Nodes whose text lives in `Node::script` (開始・終了Gコード).
pub fn uses_script(kind: K) -> bool {
    matches!(kind, K::GcodeStart | K::GcodeEnd)
}

const CATEGORY: &str = "Gコード";
const MAX_LOOPS_PER_LAYER: usize = 400;
const MAX_BUCKET_ENTRIES: usize = 8_000_000;
/// Prefix of the non-fatal note for dropped tiny cross-section loops. The contour,
/// spiral and safety nodes keep notes with this prefix when they replace `job.notes`.
const TINY_LOOP_NOTE_PREFIX: &str = "最小面積";
/// Mode input label derived from the mode maximum, so the shown range and the
/// validation constant cannot drift apart. Out-of-table maximums fall back to a
/// plain label instead of claiming a wrong range.
const fn mode_label(max: u8) -> &'static str {
    match max {
        0 => "モード（0）",
        1 => "モード（0〜1）",
        2 => "モード（0〜2）",
        3 => "モード（0〜3）",
        _ => "モード",
    }
}
const JOB: InputSpec = g("job", "Gコード", D::Gcode);

macro_rules! spec {
    ($label:literal, $description:literal, $keywords:literal, $out:ident, [$($input:expr),* $(,)?]) => {{
        static SPEC: NodeSpec = NodeSpec {
            label: $label,
            category: CATEGORY,
            description: $description,
            keywords: $keywords,
            inputs: &[$($input),*],
            output: D::$out,
        };
        &SPEC
    }};
}

pub fn spec(kind: K) -> &'static NodeSpec {
    match kind {
        K::GcodePrinter => spec!(
            "プリンタ設定",
            "機種を選んで G-code の土台を作ります。機種 0=Bambu A1 mini（原点は角）1=Bambu A1 mini（原点は中心 90,90）2=FlashForge Creator 5 3=TRONXY Moore 1（粘土）4=Marlin 汎用。機種名のある設定はメーカー公表の造形寸法です。Marlin 汎用の寸法は例です。M600 は Marlin 汎用で実機の ADVANCED_PAUSE_FEATURE を確認した場合のみ許可してください。",
            "printer preset bambu a1 mini flashforge tronxy moore marlin gcode プリンタ 機種 ベッド",
            Gcode,
            [
                i(
                    "preset",
                    "機種（番号。表の順）",
                    0.,
                    0.,
                    (crate::printer_presets::PRINTERS.len() - 1) as f64
                ),
                n("bed_x", "ベッドX（0=機種の値）", 0., 0., 1000., 1.),
                n("bed_y", "ベッドY（0=機種の値）", 0., 0., 1000., 1.),
                n("bed_z", "ベッド高さ（0=機種の値）", 0., 0., 1000., 1.),
                n("filament_d", "フィラメント径（0=既定）", 0., 0., 100., 0.05),
                n("nozzle_d", "ノズル径（0=既定）", 0., 0., 20., 0.05),
                i(
                    "m600_confirmed",
                    "Marlin M600 実機対応確認（1=許可）",
                    0.,
                    0.,
                    1.
                )
            ]
        ),
        K::GcodeSlice => spec!(
            "輪切り",
            "閉じたメッシュを水平に輪切りにします。自動配置を 1 にすると、ベッドの中央・床に置きます。プリンタ・速度などの設定ノードは、このノードより前につなぎます。",
            "slice slicer layers 輪切り スライス 層 gcode",
            Gcode,
            [
                g("mesh", "形状", D::Mesh),
                JOB,
                n("layer_height", "層の高さ", 0.2, 0.02, 10., 0.01),
                i("place", "自動配置（0=しない 1=する）", 1., 0., 1.)
            ]
        ),
        K::GcodeContour => spec!(
            "等高線パス",
            "輪切りの輪郭から、壁（外壁・内壁）の経路を作ります。順序 0=外壁が先 1=内壁が先。底の層は底の充填密度（既定 100 % で中実。0 は充填なし）、上面の層は中実（線幅どおりに塗りつぶし）にします。その間の層は充填密度（0〜100 %。0 は充填なし）の間隔で埋めます。穴や空洞は別の輪郭として壁を作ります。壁を 2 本以上にする単純なオフセットは、尖った角や薄い部分で崩れることがあります。 初層の広がり補正・ブリム・スカートも作れます。",
            "contour perimeter walls extrude path infill density solid top bottom gcode 等高線 壁 パス 経路 充填 密度 上面 底面 中実 初層 ブリム スカート 広がり elephant brim skirt",
            Gcode,
            [
                JOB,
                i("walls", "壁の本数", 2., 1., 10.),
                i("order", "順序（0=外壁が先 1=内壁が先）", 0., 0., 1.),
                i("bottom_layers", "底の塗りつぶし層数", 3., 0., 50.),
                n("spacing", "サンプル間隔 (mm)", 1., 0.2, 10., 0.1),
                i("inset", "外寸を保つ（1=壁を半線幅内側に）", 1., 0., 1.),
                i(
                    "pattern",
                    "底の充填（0=ジグザグ 1=格子 2=三角）",
                    0.,
                    0.,
                    2.
                ),
                n("angle", "充填の回転角（度）", 0., 0., 180., 1.),
                i(
                    "alternate",
                    "層ごとに 90 度ずらす（0=しない 1=する）",
                    0.,
                    0.,
                    1.
                ),
                i("top_layers", "上面の中実層数", 0., 0., 50.),
                n("density", "充填密度 %（0=充填なし）", 0., 0., 100., 1.),
                n(
                    "bottom_density",
                    "底の充填密度 (%)（0=充填しない）",
                    100.,
                    0.,
                    100.,
                    1.
                ),
                n(
                    "elephant_foot",
                    "初層の広がり補正 (mm、0=なし)",
                    0.,
                    0.,
                    5.,
                    0.05
                ),
                i(
                    "elephant_target",
                    "補正の対象（0=外形 1=穴 2=両方）",
                    0.,
                    0.,
                    2.
                ),
                n(
                    "brim_width",
                    "初層のブリム幅 (mm、0=なし)",
                    0.,
                    0.,
                    30.,
                    0.1
                ),
                n("brim_gap", "ブリムと本体の隙間 (mm)", 0., 0., 10., 0.05),
                n(
                    "skirt_gap",
                    "初層のスカート隙間 (mm、0=なし)",
                    0.,
                    0.,
                    30.,
                    0.1
                )
            ]
        ),
        K::GcodeSpiral => spec!(
            "らせん連続Z",
            "花瓶モード。底を塗りつぶし、その上は 1 本のらせんで壁を連続して印刷します。1 周で 1 層分、周の長さに比例して Z を上げるので、ピッチが均一です。リトラクトはしません。",
            "spiral vase mode continuous z gcode らせん 花瓶 連続 螺旋",
            Gcode,
            [
                JOB,
                i("bottom_layers", "底の塗りつぶし層数", 3., 1., 50.),
                n("spacing", "サンプル間隔 (mm)", 1., 0.2, 10., 0.1),
                i("inset", "外寸を保つ（1=壁を半線幅内側に）", 1., 0., 1.)
            ]
        ),
        K::GcodeOptimize => spec!(
            "経路の最適化",
            "印刷中の移動を短くし、ファイルを軽くします。経路の順番を2-optで短くします（並べ替えノードの後に置くと効きます）。外周の内側だけの移動では引き戻しを省きます。許容誤差を入れると円弧（G2/G3）にまとめます。座標と F の重複を省けます。すべて 0 で従来どおりの出力です。終わると、見積もりの前後比較を注記します。",
            "optimize optimise travel arc g2 g3 2opt compact retract 最適化 移動 円弧 短縮 重複 gcode",
            Gcode,
            [
                JOB,
                i(
                    "two_opt",
                    "経路の順番を2-optで短くする（1=する）",
                    0.,
                    0.,
                    1.
                ),
                i(
                    "skip_retract",
                    "外周の内側だけの移動で引き戻しを省く（1=省く）",
                    0.,
                    0.,
                    1.
                ),
                n(
                    "arc_tol",
                    "円弧にまとめる許容誤差 (mm)（0で無効、G2/G3対応機のみ）",
                    0.,
                    0.,
                    0.5,
                    0.01
                ),
                i("compact", "座標の重複を省く（1=省く）", 0., 0., 1.)
            ]
        ),
        K::GcodeSort => spec!(
            "経路の並び替え",
            "層ごと・種類ごとに、いまのノズル位置から近い経路を順に選びます（最近傍）。閉じた経路は近い点から始め、開いた経路は必要なら向きを反転します。らせんは動かしません。",
            "sort order nearest travel optimize 並び替え 最近傍 移動 gcode",
            Gcode,
            [JOB]
        ),
        K::GcodeSplit => spec!(
            "経路の分割",
            "長い経路を最大長で分けます。角度を指定すると、その角度より急な角でも分けます（0 は角で分けない）。閉じた経路は開いた経路になります。",
            "split divide segment path 分割 経路 gcode",
            Gcode,
            [
                JOB,
                n(
                    "max_len",
                    "最大長 (mm)",
                    50.,
                    SPLIT_MAX_LEN_RANGE.0,
                    SPLIT_MAX_LEN_RANGE.1,
                    1.
                ),
                n(
                    "corner_deg",
                    "角で分ける角度（0=分けない）",
                    0.,
                    SPLIT_CORNER_RANGE_DEG.0,
                    SPLIT_CORNER_RANGE_DEG.1,
                    1.
                )
            ]
        ),
        K::GcodeExtrusion => spec!(
            "押出量計算",
            "押出量 E = 長さ × 線幅 × 層の高さ ÷ (π(フィラメント径/2)²) × 流量。E の書き方は 0=絶対（M82）1=相対（M83）。線幅・層の高さが 0 のときは今の値のままです。",
            "extrusion flow e width height volume 押出量 流量 線幅 gcode",
            Gcode,
            [
                JOB,
                n("flow", "流量 (%)", 100., 1., 400., 1.),
                i(
                    "relative",
                    "E の書き方（0=絶対 M82 1=相対 M83）",
                    0.,
                    0.,
                    1.
                ),
                n("line_width", "線幅（0=そのまま）", 0., 0., 20., 0.01),
                n("layer_height", "層の高さ（0=そのまま）", 0., 0., 10., 0.01)
            ]
        ),
        K::GcodeSpeed => spec!(
            "速度設定",
            "外壁・内側（内壁と充填）・移動・1層目の速さ（mm/s）を決めます。",
            "speed feed perimeter travel first layer 速度 速さ 移動 gcode",
            Gcode,
            [
                JOB,
                n("outer", "外壁 (mm/s)", 40., 1., 500., 1.),
                n("inner", "内側・充填 (mm/s)", 60., 1., 500., 1.),
                n("travel", "移動 (mm/s)", 150., 5., 1000., 1.),
                n("first", "1層目 (mm/s)", 20., 1., 500., 1.),
                i("first_layers", "1層目扱いの層数", 1., 0., 50.)
            ]
        ),
        K::GcodeBridge => spec!(
            "ブリッジ区間",
            "両端が支えられた水平の区間（ブリッジ）だけ、速度とファンを変えます。速度 0・ファン -1 のときは変えません。",
            "bridge overhang speed fan ブリッジ 橋渡し 速度 ファン gcode",
            Gcode,
            [
                JOB,
                n("speed", "速度 (mm/s、0=そのまま)", 0., 0., 500., 1.),
                n("fan", "ファン (%、-1=そのまま)", -1., -1., 100., 1.)
            ]
        ),
        K::GcodeTemp => spec!(
            "温度・ファン",
            "ノズル温度・ベッド温度・ファンを決めます。粘土用プリンタでは書き出されません。",
            "temperature nozzle bed fan cooling 温度 ファン ノズル ベッド gcode",
            Gcode,
            [
                JOB,
                n("nozzle", "ノズル (℃)", 220., 0., 400., 1.),
                n("bed", "ベッド (℃)", 60., 0., 200., 1.),
                n("fan", "ファン (%)", 100., 0., 100., 1.),
                i("fan_from_layer", "ファン開始の層", 2., 0., 3000.)
            ]
        ),
        K::GcodeRetract => spec!(
            "リトラクト",
            "離れた場所へ移動する前にフィラメントを引き戻します。短い移動では引き戻しません。",
            "retract retraction stringing リトラクト 引き戻し 糸引き gcode",
            Gcode,
            [
                JOB,
                n("length", "引き戻し量 (mm)", 0.8, 0., 30., 0.1),
                n("speed", "引き戻し速度 (mm/s)", 30., 1., 200., 1.),
                n(
                    "min_travel",
                    "この距離以上の移動で引き戻す (mm)",
                    2.,
                    0.,
                    500.,
                    0.5
                )
            ]
        ),
        K::GcodeZHop => spec!(
            "Zホップ",
            "離れた場所へ移動するとき、ノズルを持ち上げて印刷済みの部分をこすらないようにします。0 で無効。",
            "z hop lift zhop ホップ 持ち上げ gcode",
            Gcode,
            [
                JOB,
                n("height", "持ち上げる高さ (mm)", 0.4, 0., 50., 0.1),
                n(
                    "min_travel",
                    "この距離以上の移動で持ち上げる (mm)",
                    2.,
                    0.,
                    500.,
                    0.5
                )
            ]
        ),
        K::GcodeNonplanar => spec!(
            "ノンプラナー変形",
            "経路の Z を波で変形します。モード 0=X方向の波 1=Y方向の波 2=同心円 3=格子のうねり。開始層までは平らのままで、フェード層数で少しずつ強くなります。傾斜が 45° を超えるとノズルが当たる恐れがあり、安全チェックが知らせます。",
            "nonplanar non-planar wave z deform ノンプラナー 波 変形 gcode",
            Gcode,
            [
                JOB,
                i(
                    "mode",
                    mode_label(NONPLANAR_MODE_MAX),
                    0.,
                    0.,
                    NONPLANAR_MODE_MAX as f64
                ),
                n(
                    "amplitude",
                    "振幅 (mm)",
                    2.,
                    NONPLANAR_AMPLITUDE_RANGE_MM.0,
                    NONPLANAR_AMPLITUDE_RANGE_MM.1,
                    0.1
                ),
                n(
                    "wavelength",
                    "波長 (mm)",
                    30.,
                    NONPLANAR_WAVELENGTH_RANGE_MM.0,
                    NONPLANAR_WAVELENGTH_RANGE_MM.1,
                    1.
                ),
                n(
                    "phase",
                    "位相 (度)",
                    0.,
                    NONPLANAR_PHASE_RANGE_DEG.0,
                    NONPLANAR_PHASE_RANGE_DEG.1,
                    1.
                ),
                i(
                    "start_layer",
                    "開始する層",
                    3.,
                    0.,
                    NONPLANAR_LAYER_MAX as f64
                ),
                i(
                    "fade_layers",
                    "フェード層数",
                    5.,
                    1.,
                    NONPLANAR_LAYER_MAX as f64
                )
            ]
        ),
        K::GcodeTexture => spec!(
            "波・テクスチャ付加",
            "壁を横方向に波打たせます（外向きに出入り）。モード 0=波 1=三角 2=角ばった波。縦波長を入れると上下にも模様が変わり、層ごとのねじりでうろこ模様になります。閉じた壁は、つなぎ目が合うように波長を調整します。",
            "texture wave ripple surface clay pattern テクスチャ 波 模様 粘土 gcode",
            Gcode,
            [
                JOB,
                i(
                    "mode",
                    mode_label(TEXTURE_MODE_MAX),
                    0.,
                    0.,
                    TEXTURE_MODE_MAX as f64
                ),
                n(
                    "amplitude",
                    "振幅 (mm)",
                    0.6,
                    TEXTURE_AMPLITUDE_RANGE_MM.0,
                    TEXTURE_AMPLITUDE_RANGE_MM.1,
                    0.05
                ),
                n(
                    "wavelength",
                    "波長 (mm)",
                    12.,
                    TEXTURE_WAVELENGTH_RANGE_MM.0,
                    TEXTURE_WAVELENGTH_RANGE_MM.1,
                    0.5
                ),
                n(
                    "z_wavelength",
                    "縦の波長 (mm・0=なし)",
                    0.,
                    TEXTURE_Z_WAVELENGTH_RANGE_MM.0,
                    TEXTURE_Z_WAVELENGTH_RANGE_MM.1,
                    1.
                ),
                n(
                    "twist",
                    "層ごとのねじり (度)",
                    0.,
                    TEXTURE_TWIST_RANGE_DEG.0,
                    TEXTURE_TWIST_RANGE_DEG.1,
                    1.
                )
            ]
        ),
        K::GcodeClay => spec!(
            "粘土用設定",
            "粘土プリンタ向けの値にします。加熱とファンを切り、太いノズル・線幅、遅い速度、相対 E にします。押出筒の直径は E の単位に影響するので、実機で校正してください（未検証）。",
            "clay ceramic paste pressure dwell 粘土 陶芸 押出 gcode",
            Gcode,
            [
                JOB,
                n("nozzle_d", "ノズル径 (mm)", 2., 0.5, 20., 0.1),
                n("layer_height", "層の高さ (mm)", 1., 0.1, 10., 0.05),
                n("width", "線幅 (mm)", 2.4, 0.5, 20., 0.1),
                n("cartridge_d", "押出筒の直径 (mm)", 30., 5., 100., 0.5),
                n("flow", "流量 (%)", 100., 1., 400., 1.),
                n("speed", "印刷速度 (mm/s)", 20., 1., 200., 1.),
                n("retract", "圧抜き（引き戻し）(mm)", 2., 0., 30., 0.1),
                n("pressure_dwell", "印刷後の待ち (ms)", 0., 0., 5000., 10.),
                n("preflow_dwell", "印刷前の待ち (ms)", 0., 0., 5000., 10.)
            ]
        ),
        K::GcodeStart => spec!(
            "開始Gコード",
            "開始の G-code を決めます。モード 0=機種ごとの標準 1=標準＋下の文章 2=下の文章だけ。どのモードでも、そのあとに M82 または M83 と G92 E0 を必ず出します。文章は右の欄（このノードを選ぶと出ます）に書きます。",
            "start gcode header preheat home 開始 ヘッダ gcode",
            Gcode,
            [
                JOB,
                i(
                    "mode",
                    "モード（0=標準 1=標準+文章 2=文章のみ）",
                    0.,
                    0.,
                    2.
                )
            ]
        ),
        K::GcodeEnd => spec!(
            "終了Gコード",
            "終了の G-code を決めます。モード 0=標準（引き戻し・持ち上げ・加熱停止）1=標準＋文章 2=文章だけ。",
            "end gcode footer cooldown 終了 フッタ gcode",
            Gcode,
            [
                JOB,
                i(
                    "mode",
                    "モード（0=標準 1=標準+文章 2=文章のみ）",
                    0.,
                    0.,
                    2.
                )
            ]
        ),
        K::GcodeJoin => spec!(
            "Gコード結合",
            "A の経路のあとに B の経路を続けます。設定と開始Gコードは A のもの、終了Gコードは B に指定があれば B のものです。",
            "join merge combine concat 結合 連結 gcode",
            Gcode,
            [g("a", "A（先）", D::Gcode), g("b", "B（後）", D::Gcode)]
        ),
        K::GcodeWrite => spec!(
            "Gコード書き出し",
            "このノードを選ぶと、右のパネルに「.gcode を書き出す」ボタンが出ます。安全チェックでエラーがあると書き出せません。既存のファイルは確認なしに上書きしません。Bambu向けは実験的なStudio外部連携APIがあります。このボタンからの直接.gcode.3mf出力は未対応です。",
            "write export save file gcode 書き出し 保存 出力 .gcode",
            Gcode,
            [JOB]
        ),
        K::GcodePreview => spec!(
            "パスプレビュー",
            "経路を色分けして 3D 表示します。色 0=速度 1=押出の進み 2=層 3=種類。移動を灰色の線で見せることもできます。",
            "preview path color speed extrusion view プレビュー 色 速度 経路 gcode",
            Gcode,
            [
                JOB,
                i(
                    "color_by",
                    "色（0=速度 1=押出の進み 2=層 3=種類）",
                    0.,
                    0.,
                    3.
                ),
                i("show_travel", "移動も表示（0=しない 1=する）", 0., 0., 1.)
            ]
        ),
        K::GcodeEstimate => spec!(
            "時間・材料見積り",
            "経路から数値を計算します。出す値 0=印刷時間（分）1=フィラメント長（m）2=重さ（g・PLA 1.24 g/cm³）3=層数 4=印刷距離（m）5=体積（cm³）6=色替え回数 7〜10=種類別の時間（分、外壁・内壁・充填・らせん）11〜14=種類別の印刷距離（m、同じ順）。移動・引き戻しの時間は、その先の経路の種類に含めます。加減速と加熱待ちは含まない目安です。",
            "estimate time material weight filament 見積り 時間 材料 重さ gcode",
            Number,
            [JOB, i("item", "出す値（0〜14）", 0., 0., 14.)]
        ),
        K::GcodeColorChange => spec!(
            "色替え（M600）",
            "指定した層の直前に、フィラメント交換の指令 M600 を入れます。層番号は 0 が 1 層目で、0 は無視されます。2 回以上入れるときは「くり返し」に間隔を入れます（0=1 回だけ）。交換中の待ち時間は見積りに入りません。プリンタ設定で Marlin の M600 対応を明示確認した場合のみ書き出せます。実機では未確認です。",
            "color change filament swap m600 multicolor 色替え フィラメント交換 多色 gcode",
            Gcode,
            [
                JOB,
                i("layer", "色替えする層（0 が 1 層目）", 10., 1., 100000.),
                i("every", "くり返しの間隔（0=1 回だけ）", 0., 0., 100000.),
                i("times", "回数（くり返すとき）", 1., 1., 256.)
            ]
        ),
        K::GcodeColorGradient => spec!(
            "グラデーション層",
            "はじめの層から終わりの層まで、色替え M600 を等間隔に入れます（最初と最後の層にも入る）。色の数だけ交換が必要なので、フィラメントを順に並べて使います。プリンタ設定で Marlin の M600 対応を明示確認してください。色の見た目は実機で確認してください。",
            "gradient color change layers filament m600 グラデーション 色替え 層 多色 gcode",
            Gcode,
            [
                JOB,
                i("from_layer", "はじめの層（0 が 1 層目）", 10., 1., 100000.),
                i("to_layer", "終わりの層", 100., 1., 100000.),
                i("count", "色替えの回数", 5., 1., 256.)
            ]
        ),
        K::GcodeHeightColorPlan => spec!(
            "高さから色替え計画",
            "境界高さmmを印刷層の開始高さへ切り上げます。RGBは0xRRGGBBの整数。確認済みMarlinのみM600を追加し、それ以外は計画のみです。フィラメント不足では変更しません。実機未確認。",
            "height color plan filament 色替え 高さ 計画",
            Gcode,
            [
                JOB,
                g("heights", "境界高さ mm（リスト）", D::Number),
                g("colors", "色 RGB 整数（リスト）", D::Number),
                i("available", "フィラメント本数", 3., 1., 257.)
            ]
        ),
        K::PrintAxisCompensation => spec!(
            "軸別収縮補正",
            "水密メッシュを原点基準に軸別倍率で補正します。任意輪郭のオフセットではありません。",
            "axis shrink scale compensation 収縮 公差",
            Mesh,
            [
                g("mesh", "メッシュ", D::Mesh),
                n("x", "X倍率", 1., 0.001, 100., 0.001),
                n("y", "Y倍率", 1., 0.001, 100., 0.001),
                n("z", "Z倍率", 1., 0.001, 100., 0.001)
            ]
        ),
        K::PrintCalibrationCoupon => spec!(
            "印刷試験体",
            "0=段付き温度塔（A=底幅 B=段の縮み C=段高）、1=ブリッジ（A=隙間 B=壁 C=高さ）、2=張り出し（A=角度 B=壁 C=高さ）、3=穴（A=穴径 B=径補正 C=外径 幅=高さ）、4=壁厚（A=最小 B=増分 C=段高）。温度指令は生成しません。実機で確認してから使ってください。",
            "calibration tower bridge hole wall overhang tolerance 試験 温度 壁厚",
            Mesh,
            [
                i("mode", "種類 0〜4", 0., 0., 4.),
                n("a", "寸法 A", 10., 0., 1000., 0.1),
                n("b", "寸法 B", 1., -100., 1000., 0.1),
                n("c", "寸法 C", 5., 0.01, 1000., 0.1),
                n("width", "幅 / 穴試験高さ", 10., 0.01, 1000., 0.1),
                i("count", "段数", 4., 2., 32.),
                i("printer", "機種 0〜4", 0., 0., 4.)
            ]
        ),
        K::PrintSnapFit => spec!(
            "スナップフィット爪",
            "片持ち梁の小変形近似 ε=1.5*t*y/L²。許容ひずみは材料メーカー値や実測から入力。超過時はエラー（必要長を表示）。実機未確認。",
            "snap fit cantilever 爪 嵌合",
            Mesh,
            [
                n("length", "長さ mm", 20., 0.01, 1000., 0.1),
                n("thickness", "厚み mm", 2., 0.01, 1000., 0.1),
                n("width", "幅 mm", 5., 0.01, 1000., 0.1),
                n("hook", "引っかかり mm", 1., 0.01, 1000., 0.1),
                n("strain", "許容ひずみ（比率）", 0.02, 0.0001, 0.99, 0.001)
            ]
        ),
        K::PrintScrewHole => spec!(
            "ねじ・インサート下穴寸法",
            "M2〜M6。方式0=切削タップ（呼び径−ピッチ）またはメーカー指定径、1=CNC Kitchen標準長の熱圧入止まり穴（L+1 mm以上）、2=OSG 14-3のインサートねじ用切削タップ下穴（コイル式）。方式1/2は指定径0。径・深さを出力。適合製品・工具・肉厚・実測寸法を確認してください。実機未確認。",
            "tap drill heat set insert screw ねじ 下穴 インサート ヘリサート",
            Number,
            [
                n("nominal", "呼び径 mm", 3., 2., 6., 0.5),
                n("depth", "深さ mm", 8., 0.01, 1000., 0.1),
                n("insert", "指定径（0=表またはタップ）", 0., 0., 1000., 0.1),
                i("mode", "方式 0〜2", 0., 0., 2.)
            ]
        ),
        K::GcodeSafety => spec!(
            "安全チェック",
            "ベッドの外、数値でない座標、過押出、Zホップなしで印刷済みの部分を横切る移動、急な傾斜を調べます。結果は「値を見る」に日本語で出ます。厳格 1 にすると、エラーがあるときこのノードが赤くなります。",
            "safety check validate warning bed over extrusion 安全 チェック 警告 gcode",
            Gcode,
            [JOB, i("strict", "厳格（1=エラーで停止）", 0., 0., 1.)]
        ),
        _ => spec!(
            "不明な Gコード ノード",
            "このノードは Gコード の一覧にありません。",
            "gcode",
            Gcode,
            []
        ),
    }
}

// ---------------------------------------------------------------------------
// Evaluation
// ---------------------------------------------------------------------------

type JobTree = Vec<(Vec<u32>, Vec<Arc<GcodeJob>>)>;

fn scalar(inputs: &[Tree], index: usize) -> Result<f64, String> {
    inputs
        .get(index)
        .and_then(|t| t.branches.values().flatten().next())
        .ok_or("数値の入力がありません。")?
        .number()
}

fn index_of(inputs: &[Tree], index: usize) -> Result<i64, String> {
    let v = scalar(inputs, index)?;
    if v.fract() != 0.0 || v.abs() > 1e9 {
        return Err("整数を指定してください。".into());
    }
    Ok(v as i64)
}

fn jobs_of(tree: Option<&Tree>) -> Result<JobTree, String> {
    let tree = tree.ok_or("Gコードをつないでください。")?;
    let mut out: JobTree = Vec::new();
    for (path, values) in &tree.branches {
        let mut jobs = Vec::new();
        for value in values {
            match value {
                Value::Gcode(job) => jobs.push(Arc::clone(job)),
                _ => return Err("Gコードの入力に別の種類のデータが混ざっています。".into()),
            }
        }
        out.push((path.clone(), jobs));
    }
    if out.iter().all(|(_, jobs)| jobs.is_empty()) {
        return Err("Gコードがありません。「プリンタ設定」から順につないでください。".into());
    }
    Ok(out)
}

fn rebuild(jobs: Vec<(Vec<u32>, Vec<GcodeJob>)>) -> Tree {
    let mut branches = BTreeMap::new();
    for (path, list) in jobs {
        branches.insert(
            path,
            list.into_iter()
                .map(|j| Value::Gcode(Arc::new(j)))
                .collect(),
        );
    }
    Tree { branches }
}

fn finish(job: GcodeJob) -> Result<GcodeJob, String> {
    job.profile.validate()?;
    job.printer.validate()?;
    job.check_limits()?;
    Ok(job)
}

pub fn run(node: &Node, inputs: &[Tree], cancel: &dyn Fn() -> bool) -> Result<Tree, String> {
    let kind = node.kind;
    match kind {
        K::GcodePrinter => return printer(inputs),
        K::GcodeJoin => return join(inputs),
        K::GcodeSlice => return slice(inputs, cancel),
        K::PrintAxisCompensation
        | K::PrintCalibrationCoupon
        | K::PrintSnapFit
        | K::PrintScrewHole => return preparation_node(kind, inputs, cancel),
        _ => {}
    }
    let source = jobs_of(inputs.first())?;
    if kind == K::GcodeEstimate {
        let item = index_of(inputs, 1)?;
        let mut branches = BTreeMap::new();
        for (path, jobs) in source {
            let mut values = Vec::new();
            for job in jobs {
                cancelled(cancel)?;
                let stats = job.stats(cancel)?;
                let v = match item {
                    0 => stats.seconds / 60.0,
                    1 => stats.filament_mm / 1000.0,
                    2 => stats.grams,
                    3 => f64::from(stats.layers),
                    4 => stats.print_mm / 1000.0,
                    5 => stats.volume_cm3,
                    6 => stats.color_changes as f64,
                    7..=10 => stats.by_kind[(item - 7) as usize].seconds / 60.0,
                    11..=14 => stats.by_kind[(item - 11) as usize].mm / 1000.0,
                    _ => return Err("出す値は 0〜14 で指定してください。".into()),
                };
                values.push(Value::Number(v));
            }
            branches.insert(path, values);
        }
        return Ok(Tree { branches });
    }
    let mut result = Vec::with_capacity(source.len());
    for (path, jobs) in source {
        let mut list = Vec::with_capacity(jobs.len());
        for job in jobs {
            cancelled(cancel)?;
            list.push(finish(apply(node, inputs, &job, cancel)?)?);
        }
        result.push((path, list));
    }
    Ok(rebuild(result))
}

fn apply(
    node: &Node,
    inputs: &[Tree],
    source: &GcodeJob,
    cancel: &dyn Fn() -> bool,
) -> Result<GcodeJob, String> {
    let mut job = source.clone();
    let s = |index: usize| scalar(inputs, index);
    match node.kind {
        K::GcodeContour => {
            let cfg = ContourConfig {
                walls: index_of(inputs, 1)?.clamp(1, 10) as usize,
                inner_first: index_of(inputs, 2)? == 1,
                bottom: index_of(inputs, 3)?.clamp(0, 50) as usize,
                spacing: s(4)?,
                inset: index_of(inputs, 5)? == 1,
                pattern: gcode::FillPattern::from_index(index_of(inputs, 6)?)
                    .ok_or("底の充填は 0〜2 で指定してください。")?,
                angle_deg: s(7)?.clamp(0., 180.),
                alternate: index_of(inputs, 8)? == 1,
                top: index_of(inputs, 9)?.clamp(0, 50) as usize,
                density: s(10)?,
                bottom_density: s(11)?,
                first: FirstLayer {
                    elephant: s(12)?.clamp(0., 5.),
                    target: index_of(inputs, 13)?.clamp(0, 2) as u8,
                    brim_width: s(14)?.clamp(0., 30.),
                    brim_gap: s(15)?.clamp(0., 10.),
                    skirt_gap: s(16)?.clamp(0., 30.),
                },
            };
            if !(0.0..=100.0).contains(&cfg.bottom_density) {
                return Err("底の充填密度は 0〜100 % で指定してください。".into());
            }
            let (paths, notes) = contour_paths(&job, cfg, cancel)?;
            job.paths = paths;
            job.notes
                .retain(|note| !note.error && note.text.starts_with(TINY_LOOP_NOTE_PREFIX));
            job.notes.extend(notes);
        }
        K::GcodeSpiral => {
            let bottom = index_of(inputs, 1)?.clamp(1, 50) as usize;
            job.paths = spiral_paths(&job, bottom, s(2)?, index_of(inputs, 3)? == 1, cancel)?;
            job.notes
                .retain(|note| !note.error && note.text.starts_with(TINY_LOOP_NOTE_PREFIX));
        }
        K::GcodeSort => {
            require_paths(&job)?;
            job.sort_nearest(cancel)?;
        }
        K::GcodeSplit => {
            require_paths(&job)?;
            job.apply_split(s(1)?, s(2)?, cancel)?;
        }
        K::GcodeExtrusion => {
            job.profile.flow_pct = s(1)?;
            job.profile.relative_e = index_of(inputs, 2)? == 1;
            let width = s(3)?;
            let height = s(4)?;
            if width > 0.0 {
                job.profile.width = width;
            }
            if height > 0.0 {
                job.profile.layer_h = height;
            }
        }
        K::GcodeSpeed => {
            job.profile.speed_outer = s(1)?;
            job.profile.speed_inner = s(2)?;
            job.profile.speed_travel = s(3)?;
            job.profile.speed_first = s(4)?;
            job.profile.first_layers = index_of(inputs, 5)?.clamp(0, 50) as u32;
        }
        K::GcodeBridge => {
            let speed = s(1)?;
            let fan = s(2)?;
            job.profile.bridge_speed = (speed > 0.0).then_some(speed);
            job.profile.bridge_fan_pct = (fan >= 0.0).then_some(fan);
        }
        K::GcodeTemp => {
            job.profile.nozzle_c = s(1)?;
            job.profile.bed_c = s(2)?;
            job.profile.fan_pct = s(3)?;
            job.profile.fan_from_layer = index_of(inputs, 4)?.clamp(0, 3000) as u32;
        }
        K::GcodeRetract => {
            job.profile.retract_mm = s(1)?;
            job.profile.retract_speed = s(2)?;
            job.profile.retract_min_travel = s(3)?;
        }
        K::GcodeZHop => {
            job.profile.hop_mm = s(1)?;
            job.profile.hop_min_travel = s(2)?;
        }
        K::GcodeNonplanar => {
            require_paths(&job)?;
            let mode = index_of(inputs, 1)?;
            if !(0..=i64::from(NONPLANAR_MODE_MAX)).contains(&mode) {
                return Err(format!(
                    "ノンプラナーのモードは 0〜{NONPLANAR_MODE_MAX} で指定してください。"
                ));
            }
            let start_layer = index_of(inputs, 5)?;
            if !(0..=i64::from(NONPLANAR_LAYER_MAX)).contains(&start_layer) {
                return Err(format!(
                    "ノンプラナーの開始する層は 0〜{NONPLANAR_LAYER_MAX} で指定してください。"
                ));
            }
            let fade_layers = index_of(inputs, 6)?;
            if !(1..=i64::from(NONPLANAR_LAYER_MAX)).contains(&fade_layers) {
                return Err(format!(
                    "ノンプラナーのフェード層数は 1〜{NONPLANAR_LAYER_MAX} で指定してください。"
                ));
            }
            let np = Nonplanar {
                mode: mode as u8,
                amplitude: s(2)?,
                wavelength: s(3)?,
                phase_deg: s(4)?,
                start_layer: start_layer as u32,
                fade_layers: fade_layers as u32,
            };
            job.apply_nonplanar(np, cancel)?;
        }
        K::GcodeTexture => {
            require_paths(&job)?;
            let mode = index_of(inputs, 1)?;
            if !(0..=i64::from(TEXTURE_MODE_MAX)).contains(&mode) {
                return Err(format!(
                    "テクスチャのモードは 0〜{TEXTURE_MODE_MAX} で指定してください。"
                ));
            }
            let tx = Texture {
                mode: mode as u8,
                amplitude: s(2)?,
                wavelength: s(3)?,
                z_wavelength: s(4)?,
                twist_deg: s(5)?,
            };
            job.apply_texture(tx, cancel)?;
        }
        K::GcodeClay => {
            let p = &mut job.profile;
            job.printer.nozzle_d = s(1)?;
            p.layer_h = s(2)?;
            p.width = s(3)?;
            job.printer.filament_d = s(4)?;
            p.flow_pct = s(5)?;
            let speed = s(6)?;
            p.speed_outer = speed;
            p.speed_inner = speed;
            p.speed_first = speed.min(p.speed_first);
            p.retract_mm = s(7)?;
            p.pressure_dwell_ms = s(8)?.round().clamp(0.0, 60_000.0) as u32;
            p.preflow_dwell_ms = s(9)?.round().clamp(0.0, 60_000.0) as u32;
            p.relative_e = true;
            p.nozzle_c = 0.0;
            p.bed_c = 0.0;
            p.fan_pct = 0.0;
            p.max_flow_mm3_s = 0.0;
            job.printer.heated = false;
        }
        K::GcodeStart | K::GcodeEnd => {
            let mode = match index_of(inputs, 1)? {
                0 => ScriptMode::Auto,
                1 => ScriptMode::AutoPlus,
                2 => ScriptMode::Custom,
                _ => return Err("モードは 0〜2 で指定してください。".into()),
            };
            validate_script(&node.script)?;
            let script = Script {
                mode,
                text: node.script.clone(),
            };
            if node.kind == K::GcodeStart {
                job.start = script;
            } else {
                job.end = script;
            }
        }
        K::GcodeWrite => {
            require_paths(&job)?;
            validate_script(&job.start.text)?;
            validate_script(&job.end.text)?;
        }
        K::GcodePreview => {
            let color_by = ColorBy::from_index(index_of(inputs, 1)?)
                .ok_or("色は 0〜3 で指定してください。")?;
            job.preview = Some(Preview {
                color_by,
                show_travel: index_of(inputs, 2)? == 1,
            });
        }
        K::GcodeColorChange => {
            require_paths(&job)?;
            let layer = index_of(inputs, 1)?.clamp(0, 100_000) as u32;
            let every = index_of(inputs, 2)?.clamp(0, 100_000) as u32;
            let times = if every == 0 {
                1
            } else {
                index_of(inputs, 3)?.clamp(1, MAX_COLOR_CHANGES as i64) as u32
            };
            let layers: Vec<u32> = (0..times)
                .map(|k| layer.saturating_add(k.saturating_mul(every)))
                .collect();
            job.add_color_changes(&layers)?;
        }
        K::GcodeHeightColorPlan => {
            let read = |index: usize| -> Result<Vec<f64>, String> {
                let tree = inputs.get(index).ok_or("色替え計画の入力がありません。")?;
                if tree.item_count() > MAX_COLOR_CHANGES + 1 {
                    return Err("色替え計画の入力が多すぎます。".into());
                }
                tree.branches
                    .values()
                    .flatten()
                    .map(Value::number)
                    .collect()
            };
            let heights = read(1)?;
            let colors: Vec<u32> = read(2)?
                .into_iter()
                .map(|v| {
                    if (0.0..=16777215.0).contains(&v) && v.fract() == 0.0 {
                        Ok(v as u32)
                    } else {
                        Err("RGB色は0〜16777215の整数にしてください。".to_owned())
                    }
                })
                .collect::<Result<_, _>>()?;
            let count = index_of(inputs, 3)?;
            if !(1..=257).contains(&count) {
                return Err("フィラメント本数が不正です。".into());
            }
            let plan = crate::print_preparation::color_plan(
                &job,
                &heights,
                &colors,
                count as usize,
                cancel,
            )?;
            if plan.enough_filaments && job.printer.can_emit_m600() {
                if job.color_changes.iter().any(|l| !plan.changes.contains(l)) {
                    return Err(
                        "既存の色替えと計画が競合します。既存の色替えノードを外してください。"
                            .into(),
                    );
                }
                job.add_color_changes(&plan.changes)?;
            }
            job.notes
                .retain(|issue| !issue.text.starts_with("色替え計画（"));
            job.notes.push(crate::gcode_job::Issue {
                error: false,
                text: plan.report(),
            });
        }
        K::GcodeColorGradient => {
            require_paths(&job)?;
            let layers = gradient_layers(
                index_of(inputs, 1)?.clamp(0, 100_000) as u32,
                index_of(inputs, 2)?.clamp(0, 100_000) as u32,
                index_of(inputs, 3)?.clamp(0, 100_000) as u32,
            )?;
            job.add_color_changes(&layers)?;
        }
        K::GcodeOptimize => {
            let before = source.stats(cancel)?;
            let mut reversals = 0usize;
            if index_of(inputs, 1)? == 1 {
                reversals = job.two_opt(cancel)?;
            }
            let tol = s(3)?;
            let p = &mut job.profile;
            p.skip_retract_inside = index_of(inputs, 2)? == 1;
            p.arc_tol_mm = if tol.is_finite() {
                tol.clamp(0.0, 0.5)
            } else {
                0.0
            };
            p.compact = index_of(inputs, 4)? == 1;
            let after = job.stats(cancel)?;
            job.notes.push(Issue {
                error: false,
                text: format!(
                    "[最適化] 移動 {:.0}→{:.0} mm ・ 時間 {:.1}→{:.1} 分 ・ フィラメント {:.2}→{:.2} m ・ 引き戻し {}→{} 回 ・ 経路の反転 {} 回",
                    before.travel_mm,
                    after.travel_mm,
                    before.seconds / 60.0,
                    after.seconds / 60.0,
                    before.filament_mm / 1000.0,
                    after.filament_mm / 1000.0,
                    before.retractions,
                    after.retractions,
                    reversals
                ),
            });
            if job.profile.arc_tol_mm > 0.0 {
                job.notes.push(Issue {
                    error: false,
                    text: "[注意] 円弧（G2/G3）は対応ファームウェアだけで使ってください。時間の見積もりは円弧を反映せず、行数だけ減ります。".into(),
                });
            }
        }
        K::GcodeSafety => {
            let tiny_loop_notes: Vec<Issue> = job
                .notes
                .iter()
                .filter(|note| !note.error && note.text.starts_with(TINY_LOOP_NOTE_PREFIX))
                .cloned()
                .collect();
            job.notes = job.check(cancel)?;
            job.notes.extend(tiny_loop_notes);
            if index_of(inputs, 1)? == 1 && job.notes.iter().any(|n| n.error) {
                let lines: Vec<&str> = job
                    .notes
                    .iter()
                    .filter(|n| n.error)
                    .map(|n| n.text.as_str())
                    .collect();
                return Err(format!("安全チェックのエラー:\n{}", lines.join("\n")));
            }
        }
        _ => return Err("このノードは Gコード の処理に対応していません。".into()),
    }
    Ok(job)
}

fn preparation_node(kind: K, inputs: &[Tree], cancel: &dyn Fn() -> bool) -> Result<Tree, String> {
    use crate::print_preparation as prep;
    cancelled(cancel)?;
    let s = |i| scalar(inputs, i);
    if kind == K::PrintAxisCompensation {
        let mut branches = BTreeMap::new();
        let tree = inputs.first().ok_or("メッシュを接続してください。")?;
        let factors = [s(1)?, s(2)?, s(3)?];
        for (path, values) in &tree.branches {
            let mut out = Vec::new();
            for value in values {
                cancelled(cancel)?;
                let Value::Mesh(mesh) = value else {
                    return Err("メッシュを接続してください。".into());
                };
                out.push(Value::Mesh(Arc::new(prep::scale_mesh(
                    mesh, factors, [0.; 3], cancel,
                )?)));
            }
            branches.insert(path.clone(), out);
        }
        return Ok(Tree { branches });
    }
    if kind == K::PrintScrewHole {
        let insert = s(2)?;
        let mode = if inputs.get(3).is_some() {
            index_of(inputs, 3)?
        } else {
            0
        };
        if mode != 0 && insert != 0.0 {
            return Err("表の方式では指定径を0にしてください。".into());
        }
        let v = match mode {
            0 => prep::screw_hole(
                s(0)?,
                s(1)?,
                if insert == 0.0 { None } else { Some(insert) },
            )?,
            1 => prep::reference_insert_hole(
                s(0)?,
                s(1)?,
                prep::InsertReference::CncKitchenStandardBlind,
            )?,
            2 => prep::reference_insert_hole(s(0)?, s(1)?, prep::InsertReference::OsgWireInsert)?,
            _ => return Err("下穴の方式が不正です。".into()),
        };
        return Ok(Tree {
            branches: BTreeMap::from([(vec![0], v.into_iter().map(Value::Number).collect())]),
        });
    }
    let mesh = if kind == K::PrintSnapFit {
        let (mesh, info) = prep::snap_fit(s(0)?, s(1)?, s(2)?, s(3)?, s(4)?, cancel)?;
        if info.exceeds_limit {
            return Err(format!(
                "許容ひずみを超過: {:.6}、必要長の目安 {:.3} mm（小変形近似）",
                info.strain, info.minimum_length
            ));
        }
        mesh
    } else {
        let a = s(1)?;
        let b = s(2)?;
        let c = s(3)?;
        let width = s(4)?;
        let count = usize::try_from(index_of(inputs, 5)?).map_err(|_| "段数が不正です。")?;
        let mesh = match index_of(inputs, 0)? {
            0 => prep::stepped_tower(a, width, c, b, count, cancel)?,
            1 => prep::bridge(a, b, c, width, cancel)?,
            2 => prep::overhang(a, c, b, width, cancel)?,
            3 => prep::hole_coupon(a, b, c, width, cancel)?,
            4 => prep::wall_coupon(a, b, c, width, count, cancel)?,
            _ => return Err("試験体の種類が不正です。".into()),
        };
        let preset = Preset::from_index(index_of(inputs, 6)?).ok_or("機種が不正です。")?;
        prep::fit(&mesh, preset.bed())?;
        mesh
    };
    Ok(Tree::single(Value::Mesh(Arc::new(mesh))))
}

fn require_paths(job: &GcodeJob) -> Result<(), String> {
    if job.paths.is_empty() {
        Err("経路がありません。「輪切り」のあとに「等高線パス」または「らせん連続Z」をつないでください。".into())
    } else {
        Ok(())
    }
}

fn printer(inputs: &[Tree]) -> Result<Tree, String> {
    let spec = crate::printer_presets::by_index(index_of(inputs, 0)?).ok_or(
        "機種は 0〜(機種の数-1) で指定してください。機種の番号は説明の一覧を見てください。",
    )?;
    let mut printer = Printer::from_spec(spec);
    for (axis, index) in [(0usize, 1usize), (1, 2), (2, 3)] {
        let v = scalar(inputs, index)?;
        if v > 0.0
            && let Some(slot) = printer.bed.get_mut(axis)
        {
            *slot = v;
        }
    }
    let filament = scalar(inputs, 4)?;
    if filament > 0.0 {
        printer.filament_d = filament;
    }
    let nozzle = scalar(inputs, 5)?;
    if nozzle > 0.0 {
        printer.nozzle_d = nozzle;
    }
    // Older callers/projects without the new port must default to unconfirmed.
    if inputs.get(6).is_some() {
        printer.m600_confirmed = index_of(inputs, 6)? == 1;
    }
    let job = finish(GcodeJob::new(printer))?;
    Ok(Tree::single(Value::Gcode(Arc::new(job))))
}

fn paths_z_range(paths: &[PathSeg]) -> Option<(f64, f64)> {
    let mut bottom = f64::INFINITY;
    let mut top = f64::NEG_INFINITY;
    let mut found = false;
    for path in paths {
        for point in &path.pts {
            if !point[2].is_finite() {
                continue;
            }
            found = true;
            bottom = bottom.min(point[2]);
            top = top.max(point[2]);
        }
    }
    found.then_some((bottom, top))
}

/// The tiny cross-section warning comes from 輪切り and must survive the nodes
/// that rebuild `job.notes`; only non-error notes with the dedicated prefix
/// count, so stale or unrelated notes are not carried over.
fn is_tiny_loop_note(note: &Issue) -> bool {
    !note.error && note.text.starts_with(TINY_LOOP_NOTE_PREFIX)
}

/// Merge another job's tiny-loop warnings. Identical text is kept once, so a
/// job that appears on both join inputs is not warned about twice.
fn merge_tiny_loop_notes(into: &mut Vec<Issue>, job: &GcodeJob) {
    for note in job.notes.iter().filter(|note| is_tiny_loop_note(note)) {
        if !into.iter().any(|seen| seen.text == note.text) {
            into.push(note.clone());
        }
    }
}

fn join(inputs: &[Tree]) -> Result<Tree, String> {
    let a = jobs_of(inputs.first())?;
    let b = jobs_of(inputs.get(1))?;
    let first = a
        .iter()
        .flat_map(|(_, j)| j.iter())
        .next()
        .ok_or("A に Gコードがありません。")?;
    let mut job = (**first).clone();
    let mut tiny_loop_notes = Vec::new();
    merge_tiny_loop_notes(&mut tiny_loop_notes, first);
    let mut layer_shift = job.layer_count();
    let mut z_top = paths_z_range(&job.paths).map(|(_, top)| top);
    for extra in a.iter().flat_map(|(_, j)| j.iter()).skip(1) {
        append(&mut job, extra, &mut layer_shift, &mut z_top, None)?;
        merge_tiny_loop_notes(&mut tiny_loop_notes, extra);
    }
    let b_jobs: Vec<&GcodeJob> = b
        .iter()
        .flat_map(|(_, jobs)| jobs.iter().map(|job| job.as_ref()))
        .collect();
    let last_end_index = b_jobs
        .iter()
        .rposition(|extra| extra.end.mode != ScriptMode::Auto);
    for (index, &extra) in b_jobs.iter().enumerate() {
        let end = (last_end_index == Some(index)).then_some(&extra.end);
        append(&mut job, extra, &mut layer_shift, &mut z_top, end)?;
        merge_tiny_loop_notes(&mut tiny_loop_notes, extra);
    }
    if let Some(end) = last_end_index
        .and_then(|index| b_jobs.get(index))
        .map(|extra| extra.end.clone())
    {
        job.end = end;
    }
    job.slices.clear();
    job.notes = tiny_loop_notes;
    let job = finish(job)?;
    Ok(Tree::single(Value::Gcode(Arc::new(job))))
}

fn append(
    job: &mut GcodeJob,
    other: &GcodeJob,
    layer_shift: &mut u32,
    z_top: &mut Option<f64>,
    other_end: Option<&Script>,
) -> Result<(), String> {
    job.ensure_join_compatible_with_end(other, other_end)?;
    let shifted: Vec<u32> = other
        .color_changes
        .iter()
        .map(|l| l.saturating_add(*layer_shift))
        .collect();
    job.add_color_changes(&shifted)?;
    let z_shift = match (*z_top, paths_z_range(&other.paths)) {
        (Some(top), Some((bottom, _))) => top + job.profile.layer_h - bottom,
        _ => 0.0,
    };
    for p in &other.paths {
        let mut p = p.clone();
        p.layer = p.layer.saturating_add(*layer_shift);
        if z_shift != 0.0 {
            for point in &mut p.pts {
                point[2] += z_shift;
            }
        }
        for point in &p.pts {
            if point[2].is_finite() {
                *z_top = Some(z_top.map_or(point[2], |top| top.max(point[2])));
            }
        }
        job.paths.push(p);
    }
    *layer_shift = layer_shift.saturating_add(other.layer_count());
    Ok(())
}

// ---------------------------------------------------------------------------
// Slicing
// ---------------------------------------------------------------------------

fn slice(inputs: &[Tree], cancel: &dyn Fn() -> bool) -> Result<Tree, String> {
    let mesh_tree = inputs.first().ok_or("形状をつないでください。")?;
    let meshes: Vec<&Arc<Mesh>> = mesh_tree
        .branches
        .values()
        .flatten()
        .filter_map(|v| match v {
            Value::Mesh(m) => Some(m),
            _ => None,
        })
        .collect();
    let mesh = match meshes.as_slice() {
        [one] => one,
        [] => return Err("形状（メッシュ）をつないでください。".into()),
        _ => {
            return Err(
                "輪切りにできる形状は 1 つだけです。「結合」で 1 つにするか、別々に処理してください。"
                    .into(),
            );
        }
    };
    let source = jobs_of(inputs.get(1))?;
    let height = scalar(inputs, 2)?;
    let place = index_of(inputs, 3)? == 1;
    let mut result = Vec::with_capacity(source.len());
    for (path, jobs) in source {
        let mut list = Vec::with_capacity(jobs.len());
        for job in jobs {
            let mut job = (*job).clone();
            job.profile.layer_h = height;
            let (slices, notes) = slice_mesh(mesh_tree, mesh, &job, height, place, cancel)?;
            job.slices = slices;
            job.paths.clear();
            job.notes = notes;
            list.push(finish(job)?);
        }
        result.push((path, list));
    }
    Ok(rebuild(result))
}

fn slice_mesh(
    tree: &Tree,
    mesh: &Mesh,
    job: &GcodeJob,
    h: f64,
    place: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<(Vec<Slice>, Vec<Issue>), String> {
    if !persistence::mesh_stats(std::slice::from_ref(tree))?.is_closed() {
        return Err(
            "閉じた形状ではないため、輪切りにできません。「肉厚」などで閉じた立体にしてください。"
                .into(),
        );
    }
    let (low, high) = gcode::bounds(&mesh.vertices)?;
    let offset = if place {
        let c = job.printer.bed_center_design();
        [
            c[0] - (low[0] + high[0]) / 2.0,
            c[1] - (low[1] + high[1]) / 2.0,
            -low[2],
        ]
    } else {
        if low[2] < -0.01 {
            return Err(
                "形状が床（Z=0）より下にあります。自動配置を 1 にするか、形状を上げてください。"
                    .into(),
            );
        }
        [0.0; 3]
    };
    let verts: Vec<[f64; 3]> = mesh
        .vertices
        .iter()
        .map(|p| [p[0] + offset[0], p[1] + offset[1], p[2] + offset[2]])
        .collect();
    let top = high[2] + offset[2];
    let layers = gcode::planned_layers(top, h)?;

    // Put each triangle only into the layers it crosses, so the work stays bounded.
    let mut buckets: Vec<Vec<[u32; 3]>> = vec![Vec::new(); layers];
    let mut entries = 0usize;
    for (index, tri) in mesh.triangles.iter().enumerate() {
        if index % 4096 == 0 {
            cancelled(cancel)?;
        }
        let zs = tri.map(|v| verts.get(v as usize).map_or(f64::NAN, |p| p[2]));
        if zs.iter().any(|z| !z.is_finite()) {
            continue;
        }
        let z_min = zs.iter().copied().fold(f64::INFINITY, f64::min);
        let z_max = zs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let first = ((z_min / h) - 0.5).ceil().max(0.0) as usize;
        let last = (((z_max / h) - 0.5).floor().max(-1.0) + 1.0) as usize;
        for k in first..last.min(layers) {
            if let Some(bucket) = buckets.get_mut(k) {
                bucket.push(*tri);
                entries += 1;
            }
        }
        if entries > MAX_BUCKET_ENTRIES {
            return Err(
                "メッシュが大きすぎるか層が多すぎて、輪切りの計算量が上限を超えました。層の高さを大きくするか、メッシュを簡略化してください。"
                    .into(),
            );
        }
    }

    let mut slices = Vec::with_capacity(layers);
    let mut points = 0usize;
    let mut dropped_loops = 0usize;
    let mut dropped_layers = 0usize;
    for (k, bucket) in buckets.iter().enumerate() {
        cancelled(cancel)?;
        let plane = (k as f64 + 0.5) * h;
        let (loops, dropped) = gcode::filter_tiny_loops(gcode::slice_plane(&verts, bucket, plane));
        if dropped > 0 {
            dropped_loops += dropped;
            dropped_layers += 1;
        }
        if loops.is_empty() {
            return Err(if dropped > 0 {
                format!(
                    "高さ {plane:.2} mm で断面が得られません（最小面積 {:.1} mm² 未満の輪郭 {dropped} 個を省略）。形状を大きくするか、厚みを増やしてください。",
                    gcode::MIN_LOOP_AREA_MM2
                )
            } else {
                format!(
                    "高さ {plane:.2} mm で断面が得られません。形状が閉じているか確認してください。"
                )
            });
        }
        points += loops.iter().map(Vec::len).sum::<usize>();
        if points > MAX_POINTS {
            return Err(
                "輪切りの点が多すぎます。層の高さを大きくするか、メッシュを簡略化してください。"
                    .into(),
            );
        }
        slices.push(Slice {
            z_top: (k as f64 + 1.0) * h,
            loops,
        });
    }
    let mut notes = Vec::new();
    if dropped_loops > 0 {
        notes.push(Issue {
            error: false,
            text: format!(
                "{TINY_LOOP_NOTE_PREFIX} {:.1} mm² 未満の小さな断面輪郭を {dropped_loops} 個（{dropped_layers} 層）省略しました。細い部分は印刷されません。形状を太くするか確認してください。",
                gcode::MIN_LOOP_AREA_MM2
            ),
        });
    }
    Ok((slices, notes))
}

// ---------------------------------------------------------------------------
// Paths from slices
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct ContourConfig {
    walls: usize,
    inner_first: bool,
    bottom: usize,
    spacing: f64,
    inset: bool,
    pattern: gcode::FillPattern,
    angle_deg: f64,
    alternate: bool,
    /// Solid layers at the top of the part (filled at line width).
    top: usize,
    /// Infill density in percent for the layers between the solid ones; 0 gives no infill.
    density: f64,
    /// Fill density in percent for the bottom layers. Line spacing is the line width divided
    /// by it; 0 fills nothing, 100 keeps them solid.
    bottom_density: f64,
    first: FirstLayer,
}

/// First-layer settings. Every value is off at zero, which keeps the old output.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct FirstLayer {
    /// Inward move of outer contours (holes move outward), mm.
    elephant: f64,
    /// 0 = outer contours, 1 = holes, 2 = both.
    target: u8,
    /// Brim width, mm. Lines are one extrusion width apart.
    brim_width: f64,
    /// Gap between the part and the brim, mm.
    brim_gap: f64,
    /// Gap between the outermost brim line (or the part) and one skirt loop, mm.
    skirt_gap: f64,
}

const FIRST_LAYER_CHECK_BUDGET: usize = 4_000_000;
const FIRST_LAYER_CANCEL_STRIDE: usize = 4096;
const SEGMENT_EPS: f64 = 1e-9;
const RELATION_WARNING: &str =
    "1層目の輪郭の位置関係が広がり補正で崩れるため、1層目の補正を取り消して出力しました。";
const UNPROVEN_WARNING: &str = "1層目の輪郭の確認が計算量上限を超えたため、安全を確認できないので1層目の補正を取り消して出力しました。";
const WALL_RELATION_WARNING: &str = "1層目の壁が広がり補正で接触・交差・自己交差・欠落するため、1層目の補正を取り消して出力しました。";
const WALL_UNPROVEN_WARNING: &str = "1層目の壁の確認が計算量上限を超えたため、安全を確認できないので1層目の補正を取り消して出力しました。";

struct CheckBudget<'a> {
    remaining: usize,
    ticks: usize,
    cancel: &'a dyn Fn() -> bool,
}

impl<'a> CheckBudget<'a> {
    fn new(cancel: &'a dyn Fn() -> bool) -> Self {
        Self {
            remaining: FIRST_LAYER_CHECK_BUDGET,
            ticks: 0,
            cancel,
        }
    }

    #[cfg(test)]
    fn with_limit(limit: usize, cancel: &'a dyn Fn() -> bool) -> Self {
        Self {
            remaining: limit,
            ticks: 0,
            cancel,
        }
    }

    fn spend(&mut self) -> Result<bool, String> {
        if self.remaining == 0 {
            // Exhaustion falls back, but cancellation still wins. Do not
            // silently return a successful first-layer path after the user
            // stopped the calculation.
            if (self.cancel)() {
                return Err("計算を停止しました。".into());
            }
            return Ok(false);
        }
        if self.ticks.is_multiple_of(FIRST_LAYER_CANCEL_STRIDE) && (self.cancel)() {
            return Err("計算を停止しました。".into());
        }
        self.remaining -= 1;
        self.ticks += 1;
        Ok(true)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CheckOutcome {
    Safe,
    Invalid,
    Unproven,
}

enum ShiftOutcome {
    Shifted(Vec<[f64; 2]>),
    Invalid,
    Unproven,
}

struct PreparedLoop {
    base: Vec<[f64; 2]>,
    original: Vec<[f64; 2]>,
}

struct PreparedFirstLayer {
    loops: Vec<Option<PreparedLoop>>,
    corrected: bool,
}

fn cross2(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn point_on_segment(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> bool {
    p[0] >= a[0].min(b[0]) - SEGMENT_EPS
        && p[0] <= a[0].max(b[0]) + SEGMENT_EPS
        && p[1] >= a[1].min(b[1]) - SEGMENT_EPS
        && p[1] <= a[1].max(b[1]) + SEGMENT_EPS
        && cross2(a, b, p).abs() <= SEGMENT_EPS
}

fn segments_meet(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    if a[0].max(b[0]) < c[0].min(d[0]) - SEGMENT_EPS
        || c[0].max(d[0]) < a[0].min(b[0]) - SEGMENT_EPS
        || a[1].max(b[1]) < c[1].min(d[1]) - SEGMENT_EPS
        || c[1].max(d[1]) < a[1].min(b[1]) - SEGMENT_EPS
    {
        return false;
    }
    let sign = |v: f64| {
        if v > SEGMENT_EPS {
            1
        } else if v < -SEGMENT_EPS {
            -1
        } else {
            0
        }
    };
    let o1 = sign(cross2(a, b, c));
    let o2 = sign(cross2(a, b, d));
    let o3 = sign(cross2(c, d, a));
    let o4 = sign(cross2(c, d, b));
    if o1 * o2 < 0 && o3 * o4 < 0 {
        return true;
    }
    (o1 == 0 && point_on_segment(a, b, c))
        || (o2 == 0 && point_on_segment(a, b, d))
        || (o3 == 0 && point_on_segment(c, d, a))
        || (o4 == 0 && point_on_segment(c, d, b))
}

/// Each offset edge must keep the direction of the edge it came from.
fn edges_follow(original: &[[f64; 2]], shifted: &[[f64; 2]]) -> bool {
    if original.len() != shifted.len() || original.len() < 3 {
        return false;
    }
    let count = original.len();
    (0..count).all(|i| {
        let j = (i + 1) % count;
        let e0 = [
            original[j][0] - original[i][0],
            original[j][1] - original[i][1],
        ];
        let e1 = [shifted[j][0] - shifted[i][0], shifted[j][1] - shifted[i][1]];
        e0[0] * e1[0] + e0[1] * e1[1] > 0.0
    })
}

fn ring_is_simple(ring: &[[f64; 2]], budget: &mut CheckBudget) -> Result<CheckOutcome, String> {
    let count = ring.len();
    if count < 3 || ring.iter().flatten().any(|v| !v.is_finite()) {
        return Ok(CheckOutcome::Invalid);
    }
    for i in 0..count {
        let prev = ring[(i + count - 1) % count];
        let point = ring[i];
        let next = ring[(i + 1) % count];
        let e0 = [point[0] - prev[0], point[1] - prev[1]];
        let e1 = [next[0] - point[0], next[1] - point[1]];
        if e0[0].hypot(e0[1]) <= SEGMENT_EPS || e1[0].hypot(e1[1]) <= SEGMENT_EPS {
            return Ok(CheckOutcome::Invalid);
        }
        if cross2(prev, point, next).abs() <= SEGMENT_EPS && e0[0] * e1[0] + e0[1] * e1[1] < 0.0 {
            return Ok(CheckOutcome::Invalid);
        }
    }
    for i in 0..count {
        let a = ring[i];
        let b = ring[(i + 1) % count];
        for j in (i + 1)..count {
            if j == i + 1 || (i == 0 && j == count - 1) {
                continue;
            }
            if !budget.spend()? {
                return Ok(CheckOutcome::Unproven);
            }
            let c = ring[j];
            let d = ring[(j + 1) % count];
            if segments_meet(a, b, c, d) {
                return Ok(CheckOutcome::Invalid);
            }
        }
    }
    Ok(CheckOutcome::Safe)
}

fn ring_bbox(ring: &[[f64; 2]]) -> [f64; 4] {
    let mut bbox = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for &[x, y] in ring {
        bbox[0] = bbox[0].min(x);
        bbox[1] = bbox[1].min(y);
        bbox[2] = bbox[2].max(x);
        bbox[3] = bbox[3].max(y);
    }
    bbox
}

fn rings_boundaries_clear(
    a: &[[f64; 2]],
    b: &[[f64; 2]],
    ba: [f64; 4],
    bb: [f64; 4],
    budget: &mut CheckBudget,
) -> Result<CheckOutcome, String> {
    if ba[2] < bb[0] - SEGMENT_EPS
        || bb[2] < ba[0] - SEGMENT_EPS
        || ba[3] < bb[1] - SEGMENT_EPS
        || bb[3] < ba[1] - SEGMENT_EPS
    {
        return Ok(CheckOutcome::Safe);
    }
    let na = a.len();
    let nb = b.len();
    for i in 0..na {
        let a0 = a[i];
        let a1 = a[(i + 1) % na];
        for j in 0..nb {
            if !budget.spend()? {
                return Ok(CheckOutcome::Unproven);
            }
            let b0 = b[j];
            let b1 = b[(j + 1) % nb];
            if segments_meet(a0, a1, b0, b1) {
                return Ok(CheckOutcome::Invalid);
            }
        }
    }
    Ok(CheckOutcome::Safe)
}

fn point_in_checked(
    poly: &[[f64; 2]],
    p: [f64; 2],
    budget: &mut CheckBudget,
) -> Result<Option<bool>, String> {
    let mut inside = false;
    let count = poly.len();
    for i in 0..count {
        if !budget.spend()? {
            return Ok(None);
        }
        let a = poly[i];
        let b = poly[(i + 1) % count];
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
            if p[0] < x {
                inside = !inside;
            }
        }
    }
    Ok(Some(inside))
}

/// Move a first-layer ring toward the material's inside: inward for an outer loop, and
/// outward for a hole, since the spreading material pushes into the hole. Invalid if the
/// ring collapses, flips, loses edge direction, or self-intersects.
fn first_layer_shift(
    ring: &[[f64; 2]],
    hole: bool,
    d: f64,
    budget: &mut CheckBudget,
) -> Result<ShiftOutcome, String> {
    let area = gcode::signed_area(ring);
    if !area.is_finite() || area == 0.0 {
        return Ok(ShiftOutcome::Invalid);
    }
    let sign = if area > 0.0 { 1.0 } else { -1.0 };
    let Some(shifted) = offset_left(ring, if hole { -sign * d } else { sign * d }) else {
        return Ok(ShiftOutcome::Invalid);
    };
    if !edges_follow(ring, &shifted) {
        return Ok(ShiftOutcome::Invalid);
    }
    let new_area = gcode::signed_area(&shifted);
    if !new_area.is_finite() || new_area * area <= 0.0 || new_area.abs() <= 0.5 {
        return Ok(ShiftOutcome::Invalid);
    }
    match ring_is_simple(&shifted, budget)? {
        CheckOutcome::Safe => Ok(ShiftOutcome::Shifted(shifted)),
        CheckOutcome::Invalid => Ok(ShiftOutcome::Invalid),
        CheckOutcome::Unproven => Ok(ShiftOutcome::Unproven),
    }
}

fn first_layer_relationships(
    original: &[Vec<[f64; 2]>],
    final_rings: &[Vec<[f64; 2]>],
    budget: &mut CheckBudget,
) -> Result<CheckOutcome, String> {
    let count = original.len();
    if count != final_rings.len() {
        return Ok(CheckOutcome::Invalid);
    }
    for (before, after) in original.iter().zip(final_rings) {
        if before.len() != after.len() || after.len() < 3 {
            return Ok(CheckOutcome::Invalid);
        }
        if after.iter().flatten().any(|v| !v.is_finite()) {
            return Ok(CheckOutcome::Invalid);
        }
        let area_before = gcode::signed_area(before);
        let area_after = gcode::signed_area(after);
        if area_before == 0.0 || !area_after.is_finite() || area_before * area_after <= 0.0 {
            return Ok(CheckOutcome::Invalid);
        }
    }
    let boxes: Vec<[f64; 4]> = final_rings.iter().map(|ring| ring_bbox(ring)).collect();
    for i in 0..count {
        for j in (i + 1)..count {
            if !budget.spend()? {
                return Ok(CheckOutcome::Unproven);
            }
            match rings_boundaries_clear(
                &final_rings[i],
                &final_rings[j],
                boxes[i],
                boxes[j],
                budget,
            )? {
                CheckOutcome::Safe => {}
                outcome => return Ok(outcome),
            }
            let before_ij = point_in_checked(&original[i], original[j][0], budget)?;
            let before_ji = point_in_checked(&original[j], original[i][0], budget)?;
            let after_ij = point_in_checked(&final_rings[i], final_rings[j][0], budget)?;
            let after_ji = point_in_checked(&final_rings[j], final_rings[i][0], budget)?;
            let (Some(before_ij), Some(before_ji), Some(after_ij), Some(after_ji)) =
                (before_ij, before_ji, after_ij, after_ji)
            else {
                return Ok(CheckOutcome::Unproven);
            };
            if before_ij != after_ij || before_ji != after_ji {
                return Ok(CheckOutcome::Invalid);
            }
        }
    }
    Ok(CheckOutcome::Safe)
}

/// Wall ring acceptance, matching the existing contour cutoff: outer walls must stay
/// above 0.5 mm² and neither grow nor shrink past the previous ring, while holes must
/// grow or hold their area.
fn wall_ring_ok(area: f64, area0: f64, previous: f64, hole: bool) -> bool {
    let same_side = area * area0 > 0.0;
    let sensible = if hole {
        area.abs() >= previous * 0.999
    } else {
        area.abs() > 0.5 && area.abs() <= previous * 1.001
    };
    same_side && sensible
}

fn first_wall_ok(base: &[[f64; 2]], hole: bool, width: f64, half: f64) -> bool {
    let area0 = gcode::signed_area(base);
    if !area0.is_finite() || area0 == 0.0 {
        return false;
    }
    let Some(ring) = offset_left(base, half * width) else {
        return false;
    };
    let area = gcode::signed_area(&ring);
    wall_ring_ok(area, area0, area0.abs(), hole)
}

/// Prepare first-layer rings for correction. A rejected correction keeps the
/// original ring under the same strict wall policy as disabled mode.
/// `elephant_foot = 0` never enters this path.
fn prepare_first_layer(
    slice: &Slice,
    depth: &[usize],
    cfg: &ContourConfig,
    width: f64,
    half: f64,
    notes: &mut Vec<Issue>,
    cancel: &dyn Fn() -> bool,
) -> Result<PreparedFirstLayer, String> {
    let mut budget = CheckBudget::new(cancel);
    let mut loops: Vec<Option<PreparedLoop>> = Vec::with_capacity(slice.loops.len());
    let mut corrected = false;
    let mut layer_warning: Option<&'static str> = None;
    for (loop_index, lp) in slice.loops.iter().enumerate() {
        let hole = depth.get(loop_index).copied().unwrap_or(0) % 2 == 1;
        let Some(mut base) = gcode::resample_ring(lp, cfg.spacing)? else {
            loops.push(None);
            continue;
        };
        if hole {
            base.reverse();
        }
        let original = base.clone();
        let applies = match cfg.first.target {
            0 => !hole,
            1 => hole,
            _ => true,
        };
        if applies && layer_warning.is_none() {
            match first_layer_shift(&base, hole, cfg.first.elephant, &mut budget)? {
                ShiftOutcome::Shifted(shifted) => {
                    if first_wall_ok(&shifted, hole, width, half) {
                        base = shifted;
                        corrected = true;
                    } else {
                        notes.push(Issue {
                            error: false,
                            text: format!(
                                "1層目の輪郭 {} は広がり補正で壁が消えるため、補正せずに出力しました。",
                                loop_index + 1
                            ),
                        });
                    }
                }
                ShiftOutcome::Invalid => {
                    notes.push(Issue {
                        error: false,
                        text: format!(
                            "1層目の輪郭 {} は広がり補正で消えるため、補正せずに出力しました。",
                            loop_index + 1
                        ),
                    });
                }
                ShiftOutcome::Unproven => {
                    layer_warning = Some(UNPROVEN_WARNING);
                }
            }
        }
        loops.push(Some(PreparedLoop { base, original }));
    }
    if layer_warning.is_none() && corrected {
        let mut before = Vec::new();
        let mut after = Vec::new();
        for item in loops.iter().flatten() {
            before.push(item.original.clone());
            after.push(item.base.clone());
        }
        match first_layer_relationships(&before, &after, &mut budget)? {
            CheckOutcome::Safe => {}
            CheckOutcome::Invalid => layer_warning = Some(RELATION_WARNING),
            CheckOutcome::Unproven => layer_warning = Some(UNPROVEN_WARNING),
        }
    }
    if let Some(text) = layer_warning {
        for item in loops.iter_mut().flatten() {
            item.base.clone_from(&item.original);
        }
        corrected = false;
        notes.push(Issue {
            error: false,
            text: text.into(),
        });
    }
    Ok(PreparedFirstLayer { loops, corrected })
}

/// Move a ring away from its material by `d`, whatever its orientation.
fn outward(ring: &[[f64; 2]], d: f64) -> Option<Vec<[f64; 2]>> {
    let sign = if gcode::signed_area(ring) >= 0.0 {
        1.0
    } else {
        -1.0
    };
    offset_left(ring, -sign * d)
}

const FIRST_LAYER_PATH_LIMIT: &str =
    "経路が多すぎます。層の高さやサンプル間隔を大きくするか、形状を小さくしてください。";
const FIRST_LAYER_OVERLAP: &str = "ブリムまたはスカートが別の輪郭、または別のブリム・スカートと重なります。物体どうしを離すか、ブリム幅やスカート隙間を小さくしてください。";

#[derive(Clone, Copy, Debug)]
struct RingBounds {
    min: [f64; 2],
    max: [f64; 2],
}

fn ring_bounds(ring: &[[f64; 2]]) -> Option<RingBounds> {
    let first = *ring.first()?;
    let mut bounds = RingBounds {
        min: first,
        max: first,
    };
    for &[x, y] in &ring[1..] {
        bounds.min[0] = bounds.min[0].min(x);
        bounds.min[1] = bounds.min[1].min(y);
        bounds.max[0] = bounds.max[0].max(x);
        bounds.max[1] = bounds.max[1].max(y);
    }
    Some(bounds)
}

fn bounds_overlap(a: RingBounds, b: RingBounds) -> bool {
    a.min[0] <= b.max[0] && b.min[0] <= a.max[0] && a.min[1] <= b.max[1] && b.min[1] <= a.max[1]
}

fn on_segment(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> bool {
    const EPS: f64 = 1e-9;
    p[0] >= a[0].min(b[0]) - EPS
        && p[0] <= a[0].max(b[0]) + EPS
        && p[1] >= a[1].min(b[1]) - EPS
        && p[1] <= a[1].max(b[1]) + EPS
}

fn segments_intersect(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    const EPS: f64 = 1e-9;
    let cross = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| {
        (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    };
    let d1 = cross(a, b, c);
    let d2 = cross(a, b, d);
    let d3 = cross(c, d, a);
    let d4 = cross(c, d, b);
    let opposite = |x: f64, y: f64| (x > EPS && y < -EPS) || (x < -EPS && y > EPS);
    if opposite(d1, d2) && opposite(d3, d4) {
        return true;
    }
    (d1.abs() <= EPS && on_segment(a, b, c))
        || (d2.abs() <= EPS && on_segment(a, b, d))
        || (d3.abs() <= EPS && on_segment(c, d, a))
        || (d4.abs() <= EPS && on_segment(c, d, b))
}

fn rings_touch_xy(a: &[[f64; 2]], b: &[[f64; 2]]) -> bool {
    if a.len() < 2 || b.len() < 2 {
        return false;
    }
    for (i, &a0) in a.iter().enumerate() {
        let a1 = a[(i + 1) % a.len()];
        for (j, &b0) in b.iter().enumerate() {
            let b1 = b[(j + 1) % b.len()];
            if segments_intersect(a0, a1, b0, b1) {
                return true;
            }
        }
    }
    false
}

fn ring_touches_path(ring: &[[f64; 2]], path: &PathSeg) -> bool {
    let pts = &path.pts;
    if ring.len() < 2 || pts.len() < 2 {
        return false;
    }
    for (i, &a0) in ring.iter().enumerate() {
        let a1 = ring[(i + 1) % ring.len()];
        for (j, p0) in pts.iter().enumerate() {
            let p1 = &pts[(j + 1) % pts.len()];
            if segments_intersect(a0, a1, [p0[0], p0[1]], [p1[0], p1[1]]) {
                return true;
            }
        }
    }
    false
}

/// Validate and count the brim lines before building any ring.
fn first_layer_line_count(first: FirstLayer, width: f64) -> Result<usize, String> {
    if first.brim_width > 0.0 {
        let lines = (first.brim_width / width).ceil();
        if !(lines.is_finite() && (0.0..=crate::gcode_job::MAX_PATHS as f64).contains(&lines)) {
            return Err(FIRST_LAYER_PATH_LIMIT.into());
        }
        Ok(lines as usize)
    } else {
        Ok(0)
    }
}

/// Brim lines, one per extrusion width, then one skirt loop, around the outer
/// footprints of the first layer. Brim lines come first, nearest the part.
/// `wall_edge` is how far the outer wall bead reaches beyond the footprint base.
/// Rings are emitted one at a time so callers can enforce limits and cancel.
fn first_layer_rings<F>(
    footprint: &[Vec<[f64; 2]>],
    first: FirstLayer,
    width: f64,
    wall_edge: f64,
    lines: usize,
    cancel: &dyn Fn() -> bool,
    mut emit: F,
) -> Result<(), String>
where
    F: FnMut(usize, Vec<[f64; 2]>) -> Result<(), String>,
{
    if footprint.is_empty() {
        return Ok(());
    }
    let mut attempts = 0usize;
    let mut send = |source: usize, base: &[[f64; 2]], d: f64| -> Result<(), String> {
        if attempts.is_multiple_of(64) {
            cancelled(cancel)?;
        }
        attempts = attempts.saturating_add(1);
        if let Some(ring) = outward(base, d) {
            emit(source, ring)?;
        }
        Ok(())
    };
    for k in 0..lines {
        let d = wall_edge + first.brim_gap + (k as f64 + 0.5) * width;
        for (source, base) in footprint.iter().enumerate() {
            send(source, base, d)?;
        }
    }
    if first.skirt_gap > 0.0 {
        let brim_outer = if lines > 0 {
            wall_edge + first.brim_gap + lines as f64 * width
        } else {
            wall_edge
        };
        let d = brim_outer + first.skirt_gap + 0.5 * width;
        for (source, base) in footprint.iter().enumerate() {
            send(source, base, d)?;
        }
    }
    Ok(())
}

struct FirstLayerRingRecord {
    source: usize,
    bounds: RingBounds,
    path_index: usize,
}

fn inside_bed(printer: &Printer, p: [f64; 2]) -> bool {
    let c = printer.bed_center_design();
    (p[0] - c[0]).abs() <= printer.bed[0] / 2.0 && (p[1] - c[1]).abs() <= printer.bed[1] / 2.0
}

/// Distance between infill lines for a density in percent. A solid layer uses the line width.
fn density_spacing(width: f64, density: f64) -> Option<f64> {
    (density > 0.0).then(|| width * 100.0 / density)
}

fn point_in(poly: &[[f64; 2]], p: [f64; 2]) -> bool {
    let mut inside = false;
    for (a, b) in poly.iter().zip(poly.iter().cycle().skip(1)) {
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
            if p[0] < x {
                inside = !inside;
            }
        }
    }
    inside
}

/// How many other loops contain each loop: even = outer boundary, odd = hole.
fn depths(loops: &[Vec<[f64; 2]>]) -> Vec<usize> {
    loops
        .iter()
        .enumerate()
        .map(|(a, lp)| {
            let Some(&p) = lp.first() else { return 0 };
            loops
                .iter()
                .enumerate()
                .filter(|(b, other)| *b != a && point_in(other, p))
                .count()
        })
        .collect()
}

/// Move a ring to its left by `d` (inside the material for counter-clockwise outer
/// loops and clockwise holes). Mitred corners, clamped.
fn offset_left(ring: &[[f64; 2]], d: f64) -> Option<Vec<[f64; 2]>> {
    if d == 0.0 {
        return Some(ring.to_vec());
    }
    let count = ring.len();
    if count < 3 {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        let p = *ring.get(index)?;
        let a = *ring.get((index + count - 1) % count)?;
        let b = *ring.get((index + 1) % count)?;
        let e1 = [p[0] - a[0], p[1] - a[1]];
        let e2 = [b[0] - p[0], b[1] - p[1]];
        let l1 = e1[0].hypot(e1[1]);
        let l2 = e2[0].hypot(e2[1]);
        if l1 < 1e-9 || l2 < 1e-9 {
            return None;
        }
        let n1 = [-e1[1] / l1, e1[0] / l1];
        let n2 = [-e2[1] / l2, e2[0] / l2];
        let denom = (1.0 + n1[0] * n2[0] + n1[1] * n2[1]).max(0.3);
        out.push([
            p[0] + (n1[0] + n2[0]) * d / denom,
            p[1] + (n1[1] + n2[1]) * d / denom,
        ]);
    }
    out.iter()
        .all(|p| p[0].is_finite() && p[1].is_finite())
        .then_some(out)
}

fn lift(ring: &[[f64; 2]], z: f64) -> Vec<[f64; 3]> {
    ring.iter().map(|p| [p[0], p[1], z]).collect()
}

struct Wall {
    rank: u8,
    order_key: usize,
    loop_index: usize,
    wall_index: usize,
    kind: PathKind,
    ring: Vec<[f64; 2]>,
}

type InnermostRings = Vec<Vec<[f64; 2]>>;

/// Rebuild walls from the uncorrected rings for baseline comparison or rollback.
fn build_original_walls(
    prepared: &[Option<PreparedLoop>],
    depth: &[usize],
    cfg: &ContourConfig,
    width: f64,
    half: f64,
    cancel: &dyn Fn() -> bool,
) -> Result<(Vec<Wall>, InnermostRings), String> {
    let mut walls: Vec<Wall> = Vec::new();
    let mut innermost = InnermostRings::new();
    let mut points = 0usize;
    for (loop_index, item) in prepared.iter().enumerate() {
        cancelled(cancel)?;
        let Some(item) = item else {
            continue;
        };
        let hole = depth.get(loop_index).copied().unwrap_or(0) % 2 == 1;
        let base = &item.original;
        let area0 = gcode::signed_area(base);
        let mut previous = area0.abs();
        let mut last_good: Option<Vec<[f64; 2]>> = None;
        for w in 0..cfg.walls {
            cancelled(cancel)?;
            let d = (w as f64 + half) * width;
            let Some(ring) = offset_left(base, d) else {
                break;
            };
            let area = gcode::signed_area(&ring);
            if !wall_ring_ok(area, area0, previous, hole) {
                break;
            }
            points = points.saturating_add(ring.len());
            if points > MAX_POINTS {
                return Err("経路の点が多すぎます。サンプル間隔を大きくしてください。".into());
            }
            previous = area.abs();
            last_good = Some(ring.clone());
            let outer = w == 0;
            let (rank, order_key) = match (cfg.inner_first, outer) {
                (false, true) => (0, 0),
                (false, false) => (1, w),
                (true, true) => (1, 0),
                (true, false) => (0, cfg.walls - w),
            };
            walls.push(Wall {
                rank,
                order_key,
                loop_index,
                wall_index: w,
                kind: if outer {
                    PathKind::Outer
                } else {
                    PathKind::Inner
                },
                ring,
            });
        }
        if let Some(ring) = last_good {
            innermost.push(ring);
        }
    }
    Ok((walls, innermost))
}

/// Validate all emitted first-layer walls against the uncorrected baseline:
/// no lost walls, no new self-intersections, no new boundary contacts/crossings,
/// and no nesting change for wall pairs that existed in the baseline.
fn validate_first_layer_walls(
    baseline: &[Wall],
    corrected: &[Wall],
    budget: &mut CheckBudget,
) -> Result<CheckOutcome, String> {
    let mut base_map: BTreeMap<(usize, usize), &Wall> = BTreeMap::new();
    for wall in baseline {
        base_map.insert((wall.loop_index, wall.wall_index), wall);
    }
    let mut corrected_map: BTreeMap<(usize, usize), &Wall> = BTreeMap::new();
    for wall in corrected {
        corrected_map.insert((wall.loop_index, wall.wall_index), wall);
    }
    for key in base_map.keys() {
        if !corrected_map.contains_key(key) {
            return Ok(CheckOutcome::Invalid);
        }
    }
    let corrected_walls: Vec<((usize, usize), &Wall)> = corrected_map.into_iter().collect();
    for (key, wall) in &corrected_walls {
        match ring_is_simple(&wall.ring, budget)? {
            CheckOutcome::Safe => {}
            CheckOutcome::Invalid => {
                let baseline_invalid = match base_map.get(key) {
                    Some(base_wall) => match ring_is_simple(&base_wall.ring, budget)? {
                        CheckOutcome::Invalid => true,
                        CheckOutcome::Safe => false,
                        CheckOutcome::Unproven => return Ok(CheckOutcome::Unproven),
                    },
                    None => false,
                };
                if !baseline_invalid {
                    return Ok(CheckOutcome::Invalid);
                }
            }
            CheckOutcome::Unproven => return Ok(CheckOutcome::Unproven),
        }
    }
    let boxes: Vec<[f64; 4]> = corrected_walls
        .iter()
        .map(|(_, wall)| ring_bbox(&wall.ring))
        .collect();
    for i in 0..corrected_walls.len() {
        for j in (i + 1)..corrected_walls.len() {
            if !budget.spend()? {
                return Ok(CheckOutcome::Unproven);
            }
            let (ki, wi) = corrected_walls[i];
            let (kj, wj) = corrected_walls[j];
            match rings_boundaries_clear(&wi.ring, &wj.ring, boxes[i], boxes[j], budget)? {
                CheckOutcome::Safe => {
                    let Some((bi, bj)) = base_map.get(&ki).zip(base_map.get(&kj)) else {
                        continue;
                    };
                    let before_i = ring_bbox(&bi.ring);
                    let before_j = ring_bbox(&bj.ring);
                    match rings_boundaries_clear(&bi.ring, &bj.ring, before_i, before_j, budget)? {
                        CheckOutcome::Safe => {}
                        CheckOutcome::Invalid => continue,
                        CheckOutcome::Unproven => return Ok(CheckOutcome::Unproven),
                    }
                    let before_ij = point_in_checked(&bi.ring, bj.ring[0], budget)?;
                    let before_ji = point_in_checked(&bj.ring, bi.ring[0], budget)?;
                    let after_ij = point_in_checked(&wi.ring, wj.ring[0], budget)?;
                    let after_ji = point_in_checked(&wj.ring, wi.ring[0], budget)?;
                    let (Some(before_ij), Some(before_ji), Some(after_ij), Some(after_ji)) =
                        (before_ij, before_ji, after_ij, after_ji)
                    else {
                        return Ok(CheckOutcome::Unproven);
                    };
                    if before_ij != after_ij || before_ji != after_ji {
                        return Ok(CheckOutcome::Invalid);
                    }
                }
                CheckOutcome::Invalid => {
                    let preexisting = match base_map.get(&ki).zip(base_map.get(&kj)) {
                        Some((bi, bj)) => {
                            let before_i = ring_bbox(&bi.ring);
                            let before_j = ring_bbox(&bj.ring);
                            match rings_boundaries_clear(
                                &bi.ring, &bj.ring, before_i, before_j, budget,
                            )? {
                                CheckOutcome::Invalid => true,
                                CheckOutcome::Safe => false,
                                CheckOutcome::Unproven => return Ok(CheckOutcome::Unproven),
                            }
                        }
                        None => false,
                    };
                    if !preexisting {
                        return Ok(CheckOutcome::Invalid);
                    }
                }
                CheckOutcome::Unproven => return Ok(CheckOutcome::Unproven),
            }
        }
    }
    Ok(CheckOutcome::Safe)
}

/// The path-capacity check shared by the corrected first-layer wall loop and its
/// rollback, so a fallback cannot push the job past `MAX_PATHS` unchecked.
fn check_path_capacity(paths: usize, walls: usize) -> Result<(), String> {
    if paths.saturating_add(walls) >= crate::gcode_job::MAX_PATHS {
        return Err("経路が多すぎます。形状を簡略化してください。".into());
    }
    Ok(())
}

fn contour_paths(
    job: &GcodeJob,
    cfg: ContourConfig,
    cancel: &dyn Fn() -> bool,
) -> Result<(Vec<PathSeg>, Vec<Issue>), String> {
    if job.slices.is_empty() {
        return Err("輪切りがありません。「輪切り」のあとにつないでください。".into());
    }
    if !(cfg.density.is_finite() && (0.0..=100.0).contains(&cfg.density)) {
        return Err("充填密度は 0〜100 % で指定してください。".into());
    }
    let width = job.profile.width;
    let half = if cfg.inset { 0.5 } else { 0.0 };
    let mut paths: Vec<PathSeg> = Vec::new();
    let mut notes: Vec<Issue> = Vec::new();
    let mut points = 0usize;
    let mut seam: Option<[f64; 2]> = None;
    for (layer, slice) in job.slices.iter().enumerate() {
        cancelled(cancel)?;
        if slice.loops.len() > MAX_LOOPS_PER_LAYER {
            return Err(format!(
                "層 {} の輪郭が {MAX_LOOPS_PER_LAYER} 個を超えています。形状を簡略化してください。",
                layer + 1
            ));
        }
        let depth = depths(&slice.loops);
        let mut cfg = cfg;
        if layer == 0 && !cfg.first.elephant.is_finite() {
            notes.push(Issue {
                error: false,
                text: "1層目の広がり補正の値が有限ではないため、補正しません。".into(),
            });
            cfg.first.elephant = 0.0;
        }
        let prepared = if layer == 0 && cfg.first.elephant > 0.0 {
            Some(prepare_first_layer(
                slice, &depth, &cfg, width, half, &mut notes, cancel,
            )?)
        } else {
            None
        };
        let points_before_walls = points;
        let mut walls: Vec<Wall> = Vec::new();
        let mut innermost = InnermostRings::new();
        // Outer material loops of the first layer (including islands in holes),
        // for the brim and skirt.
        let mut footprint: Vec<Vec<[f64; 2]>> = Vec::new();
        for (loop_index, lp) in slice.loops.iter().enumerate() {
            let hole = depth.get(loop_index).copied().unwrap_or(0) % 2 == 1;
            let base = if let Some(prepared) = &prepared {
                let Some(Some(item)) = prepared.loops.get(loop_index) else {
                    continue;
                };
                item.base.clone()
            } else {
                let Some(mut base) = gcode::resample_ring(lp, cfg.spacing)? else {
                    continue;
                };
                if hole {
                    base.reverse();
                }
                base
            };
            if layer == 0 && !hole {
                footprint.push(base.clone());
            }
            let area0 = gcode::signed_area(&base);
            let mut previous = area0.abs();
            let mut last_good: Option<Vec<[f64; 2]>> = None;
            for w in 0..cfg.walls {
                let d = (w as f64 + half) * width;
                let Some(mut ring) = offset_left(&base, d) else {
                    break;
                };
                let area = gcode::signed_area(&ring);
                if !wall_ring_ok(area, area0, previous, hole) {
                    break;
                }
                if points.saturating_add(ring.len()) > MAX_POINTS {
                    return Err("経路の点が多すぎます。サンプル間隔を大きくしてください。".into());
                }
                check_path_capacity(paths.len(), walls.len())?;
                points += ring.len();
                previous = area.abs();
                if let Some(s) = seam {
                    gcode::rotate_to_nearest(&mut ring, s);
                }
                last_good = Some(ring.clone());
                let outer = w == 0;
                let (rank, order_key) = match (cfg.inner_first, outer) {
                    (false, true) => (0, 0),
                    (false, false) => (1, w),
                    (true, true) => (1, 0),
                    (true, false) => (0, cfg.walls - w),
                };
                walls.push(Wall {
                    rank,
                    order_key,
                    loop_index,
                    wall_index: w,
                    kind: if outer {
                        PathKind::Outer
                    } else {
                        PathKind::Inner
                    },
                    ring,
                });
            }
            if let Some(ring) = last_good {
                innermost.push(ring);
            }
        }
        if let Some(prepared) = &prepared
            && prepared.corrected
        {
            let (baseline_walls, _) =
                build_original_walls(&prepared.loops, &depth, &cfg, width, half, cancel)?;
            let mut budget = CheckBudget::new(cancel);
            let outcome = validate_first_layer_walls(&baseline_walls, &walls, &mut budget)?;
            if outcome != CheckOutcome::Safe {
                let (rollback_walls, rollback_innermost) =
                    build_original_walls(&prepared.loops, &depth, &cfg, width, half, cancel)?;
                let rollback_points: usize = rollback_walls.iter().map(|w| w.ring.len()).sum();
                if points_before_walls.saturating_add(rollback_points) > MAX_POINTS {
                    return Err("経路の点が多すぎます。サンプル間隔を大きくしてください。".into());
                }
                points = points_before_walls + rollback_points;
                walls = rollback_walls;
                innermost = rollback_innermost;
                // Brim and skirt must follow the rolled-back outer loops.
                footprint.clear();
                for (loop_index, item) in prepared.loops.iter().enumerate() {
                    let hole = depth.get(loop_index).copied().unwrap_or(0) % 2 == 1;
                    if !hole && let Some(item) = item {
                        footprint.push(item.original.clone());
                    }
                }
                check_path_capacity(paths.len(), walls.len())?;
                notes.push(Issue {
                    error: false,
                    text: if outcome == CheckOutcome::Invalid {
                        WALL_RELATION_WARNING
                    } else {
                        WALL_UNPROVEN_WARNING
                    }
                    .into(),
                });
            }
        }
        walls.sort_by_key(|w| (w.rank, w.order_key, w.loop_index));
        let z = slice.z_top;
        if layer == 0 && (cfg.first.brim_width > 0.0 || cfg.first.skirt_gap > 0.0) {
            let lines = first_layer_line_count(cfg.first, width)?;
            let passes = lines.saturating_add(usize::from(cfg.first.skirt_gap > 0.0));
            let ring_paths = footprint.len().saturating_mul(passes);
            let footprint_points = footprint
                .iter()
                .fold(0usize, |sum, ring| sum.saturating_add(ring.len()));
            let ring_points = footprint_points.saturating_mul(passes);
            if paths
                .len()
                .saturating_add(walls.len())
                .saturating_add(ring_paths)
                > crate::gcode_job::MAX_PATHS
                || points.saturating_add(ring_points) > MAX_POINTS
            {
                return Err(FIRST_LAYER_PATH_LIMIT.into());
            }
            let footprint_bounds: Vec<Option<RingBounds>> =
                footprint.iter().map(|ring| ring_bounds(ring)).collect();
            // With inset=false the outer wall is centred on the footprint, so
            // its bead reaches half a line width further out.
            let wall_edge = if cfg.walls > 0 && !cfg.inset {
                0.5 * width
            } else {
                0.0
            };
            let mut rings: Vec<FirstLayerRingRecord> = Vec::new();
            first_layer_rings(
                &footprint,
                cfg.first,
                width,
                wall_edge,
                lines,
                cancel,
                |source, ring| {
                    if !ring.iter().all(|p| inside_bed(&job.printer, *p)) {
                        return Err(
                            "ブリムまたはスカートが造形範囲からはみ出します。本体を内側に置くか、幅を小さくしてください。"
                                .into(),
                        );
                    }
                    if paths.len() >= crate::gcode_job::MAX_PATHS
                        || points.saturating_add(ring.len()) > MAX_POINTS
                    {
                        return Err(FIRST_LAYER_PATH_LIMIT.into());
                    }
                    let Some(bounds) = ring_bounds(&ring) else {
                        return Ok(());
                    };
                    for (other_index, other) in footprint.iter().enumerate() {
                        if other_index == source {
                            continue;
                        }
                        let Some(other_bounds) =
                            footprint_bounds.get(other_index).copied().flatten()
                        else {
                            continue;
                        };
                        if bounds_overlap(bounds, other_bounds) && rings_touch_xy(&ring, other) {
                            return Err(FIRST_LAYER_OVERLAP.into());
                        }
                    }
                    for other in &rings {
                        if other.source == source || !bounds_overlap(bounds, other.bounds) {
                            continue;
                        }
                        if ring_touches_path(&ring, &paths[other.path_index]) {
                            return Err(FIRST_LAYER_OVERLAP.into());
                        }
                    }
                    points += ring.len();
                    let path_index = paths.len();
                    paths.push(PathSeg {
                        pts: lift(&ring, z),
                        kind: PathKind::Outer,
                        layer: 0,
                        rank: 0,
                        closed: true,
                    });
                    rings.push(FirstLayerRingRecord {
                        source,
                        bounds,
                        path_index,
                    });
                    Ok(())
                },
            )?;
        }
        if seam.is_none()
            && let Some(first) = walls.first().and_then(|w| w.ring.first())
        {
            seam = Some(*first);
        }
        for wall in walls {
            paths.push(PathSeg {
                pts: lift(&wall.ring, z),
                kind: wall.kind,
                layer: layer as u32,
                rank: wall.rank,
                closed: true,
            });
        }
        let spacing = if layer < cfg.bottom {
            density_spacing(width, cfg.bottom_density)
        } else if layer + cfg.top >= job.slices.len() {
            Some(width)
        } else {
            density_spacing(width, cfg.density)
        };
        if let Some(spacing) = spacing {
            let angle = gcode::fill_angle(cfg.angle_deg, cfg.alternate, layer);
            for (a, b) in gcode::infill_pattern(&innermost, spacing, cfg.pattern, angle) {
                points += 2;
                paths.push(PathSeg {
                    pts: vec![[a[0], a[1], z], [b[0], b[1], z]],
                    kind: PathKind::Infill,
                    layer: layer as u32,
                    rank: 2,
                    closed: false,
                });
            }
        }
        if points > MAX_POINTS || paths.len() > crate::gcode_job::MAX_PATHS {
            return Err(FIRST_LAYER_PATH_LIMIT.into());
        }
    }
    if paths.is_empty() {
        return Err("経路ができませんでした。壁の本数を減らすか、形状を確認してください。".into());
    }
    Ok((paths, notes))
}

fn spiral_paths(
    job: &GcodeJob,
    bottom: usize,
    spacing: f64,
    inset: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<PathSeg>, String> {
    if job.slices.is_empty() {
        return Err("輪切りがありません。「輪切り」のあとにつないでください。".into());
    }
    let width = job.profile.width;
    let h = job.profile.layer_h;
    let d = if inset { 0.5 * width } else { 0.0 };
    let flat = bottom.min(job.slices.len());
    if flat >= job.slices.len() {
        return Err("らせん部分がありません。底の層数を減らすか、形状を高くしてください。".into());
    }
    let mut paths: Vec<PathSeg> = Vec::new();
    let mut spiral: Vec<[f64; 3]> = Vec::new();
    let mut prev_start: Option<[f64; 2]> = None;
    let mut last_ring_start: Option<[f64; 3]> = None;
    let mut nesting_budget = gcode::MAX_VASE_NESTING_CHECKS;
    for (layer, slice) in job.slices.iter().enumerate() {
        cancelled(cancel)?;
        let outer = gcode::vase_outer(&slice.loops, &mut nesting_budget, cancel)
            .map_err(|e| format!("層 {}: {e}", layer + 1))?
            .ok_or_else(|| format!("層 {} に輪郭がありません。", layer + 1))?;
        let base = gcode::resample_ring(outer, spacing)?
            .ok_or("断面の輪郭が小さすぎるため、らせんにできません。")?;
        let area0 = gcode::signed_area(&base);
        let mut ring = offset_left(&base, d).ok_or("壁の位置を計算できません。")?;
        let area = gcode::signed_area(&ring);
        if !(area > 0.5 && area <= area0 * 1.001) {
            return Err(format!(
                "層 {} は壁が細すぎてらせんにできません。外寸を保つを 0 にするか、形状を太くしてください。",
                layer + 1
            ));
        }
        if let Some(target) = prev_start {
            gcode::rotate_to_nearest(&mut ring, target);
        }
        prev_start = ring.first().copied();
        let z_top = slice.z_top;
        if layer < flat {
            paths.push(PathSeg {
                pts: lift(&ring, z_top),
                kind: PathKind::Outer,
                layer: layer as u32,
                rank: 0,
                closed: true,
            });
            for (a, b) in gcode::infill(&slice.loops, width) {
                paths.push(PathSeg {
                    pts: vec![[a[0], a[1], z_top], [b[0], b[1], z_top]],
                    kind: PathKind::Infill,
                    layer: layer as u32,
                    rank: 2,
                    closed: false,
                });
            }
        } else {
            // Z rises with the distance travelled, so the pitch is equal everywhere.
            let count = ring.len();
            if spiral.len().saturating_add(count).saturating_add(1) > MAX_POINTS {
                return Err(
                    "らせんの点が多すぎます。層の高さやサンプル間隔を大きくしてください。".into(),
                );
            }
            let perimeter: f64 = ring
                .iter()
                .zip(ring.iter().cycle().skip(1))
                .map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]))
                .sum();
            if !(perimeter.is_finite() && perimeter > 0.0) {
                return Err("輪郭の長さが無効です。".into());
            }
            let z0 = z_top - h;
            let mut run = 0.0;
            for index in 0..count {
                let (Some(p), Some(q)) = (ring.get(index), ring.get((index + 1) % count)) else {
                    break;
                };
                spiral.push([p[0], p[1], z0 + h * run / perimeter]);
                run += (p[0] - q[0]).hypot(p[1] - q[1]);
            }
            last_ring_start = ring.first().map(|p| [p[0], p[1], z_top]);
            if spiral.len() > MAX_POINTS {
                return Err(
                    "らせんの点が多すぎます。層の高さやサンプル間隔を大きくしてください。".into(),
                );
            }
        }
    }
    if let Some(end) = last_ring_start {
        spiral.push(end);
    }
    paths.push(PathSeg {
        pts: spiral,
        kind: PathKind::Spiral,
        layer: flat as u32,
        rank: 0,
        closed: false,
    });
    Ok(paths)
}

/// Render a job and write it atomically. The old file is kept if anything fails.
/// The caller has already asked the user before replacing an existing file.
pub fn write_job(
    path: &std::path::Path,
    job: &GcodeJob,
) -> Result<crate::gcode_job::Stats, String> {
    let (stats, _) = crate::gcode_verify::write_verified(path, job, &|| false)?;
    Ok(stats)
}

/// The first G-code job in a node's evaluated output.
pub fn first_job(tree: &Tree) -> Option<Arc<GcodeJob>> {
    tree.branches.values().flatten().find_map(|v| match v {
        Value::Gcode(job) => Some(Arc::clone(job)),
        _ => None,
    })
}

/// Total printed distance of all paths (for tests and messages).
pub fn print_length(job: &GcodeJob) -> f64 {
    job.paths.iter().map(PathSeg::length).sum()
}

/// Straight-line distance between the first and last point of a path.
pub fn span(path: &PathSeg) -> f64 {
    match (path.pts.first(), path.pts.last()) {
        (Some(a), Some(b)) => dist3(*a, *b),
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gcode_job::{Op, Origin, Preset};
    use crate::model::Graph;

    fn never() -> bool {
        false
    }

    fn cube_mesh(size: f64) -> Mesh {
        let s = size;
        let vertices = vec![
            [0.0, 0.0, 0.0],
            [s, 0.0, 0.0],
            [s, s, 0.0],
            [0.0, s, 0.0],
            [0.0, 0.0, s],
            [s, 0.0, s],
            [s, s, s],
            [0.0, s, s],
        ];
        let triangles = vec![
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
        ];
        Mesh {
            vertices,
            triangles,
        }
    }

    fn eval(g: &Graph, id: u64) -> Result<Tree, String> {
        let e = crate::engine::Evaluator::default().evaluate(g, &|| false);
        e.outputs
            .get(&id)
            .cloned()
            .ok_or_else(|| "no output".to_string())?
    }

    #[test]
    fn every_kind_has_a_spec_with_japanese_label_and_category() {
        // Print preparation nodes (#1156) share the G-code category but are
        // searched by their own fabrication keywords.
        let print_preparation = [
            K::GcodeHeightColorPlan,
            K::PrintAxisCompensation,
            K::PrintCalibrationCoupon,
            K::PrintSnapFit,
            K::PrintScrewHole,
        ];
        for &kind in KINDS {
            let s = spec(kind);
            assert_eq!(s.category, "Gコード", "{kind:?}");
            assert!(!s.label.is_empty() && !s.description.is_empty());
            assert!(
                print_preparation.contains(&kind)
                    || s.keywords.contains("gcode")
                    || s.keywords.contains("slice"),
                "{kind:?}"
            );
        }
        assert_eq!(KINDS.len(), 30);
    }

    #[test]
    fn offset_left_shrinks_a_counter_clockwise_square() {
        let ring = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let inner = offset_left(&ring, 1.0).unwrap_or_default();
        assert_eq!(inner.len(), 4);
        assert!((gcode::signed_area(&inner) - 64.0).abs() < 1e-9);
        assert!(offset_left(&ring[..2], 1.0).is_none());
    }

    #[test]
    fn holes_are_found_by_nesting_depth() {
        let outer = vec![[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]];
        let hole = vec![[5.0, 5.0], [15.0, 5.0], [15.0, 15.0], [5.0, 15.0]];
        assert_eq!(depths(&[outer, hole]), vec![0, 1]);
    }

    fn first_layer_cfg(first: FirstLayer) -> ContourConfig {
        ContourConfig {
            walls: 1,
            inner_first: false,
            bottom: 0,
            spacing: 1.0,
            inset: false,
            pattern: gcode::FillPattern::Zigzag,
            angle_deg: 0.,
            alternate: false,
            top: 0,
            density: 0.,
            bottom_density: 100.,
            first,
        }
    }

    fn cube_job() -> GcodeJob {
        let mut job = GcodeJob::new(Printer::from_preset(Preset::BambuA1MiniCorner));
        let mesh = cube_mesh(20.0);
        let tree = Tree::single(Value::Mesh(Arc::new(mesh.clone())));
        job.slices = slice_mesh(&tree, &mesh, &job, 1.0, true, &never).unwrap().0;
        job.profile.layer_h = 1.0;
        job
    }

    fn graph_with_job_node(kind: K) -> (Graph, u64) {
        let mut g = Graph::default();
        let cube = g.add(K::Box, [0., 0.]).unwrap();
        let printer = g.add(K::GcodePrinter, [0., 0.]).unwrap();
        let slice = g.add(K::GcodeSlice, [0., 0.]).unwrap();
        g.connect(cube, slice, "mesh").unwrap();
        g.connect(printer, slice, "job").unwrap();
        // Keep the test mesh small: 20 mm cube in 2 layers of 10 mm.
        set_params(
            &mut g,
            cube,
            &[("width", 20.0), ("depth", 20.0), ("height", 20.0)],
        );
        set_params(&mut g, slice, &[("layer_height", 10.0)]);
        let contour = g.add(K::GcodeContour, [0., 0.]).unwrap();
        g.connect(slice, contour, "job").unwrap();
        let node = g.add(kind, [0., 0.]).unwrap();
        g.connect(contour, node, "job").unwrap();
        (g, node)
    }

    fn set_params(g: &mut Graph, id: u64, params: &[(&str, f64)]) {
        let node = g.node_mut(id).unwrap();
        for &(key, value) in params {
            node.params.insert(key.to_string(), value);
        }
    }

    /// Run one G-code node on `job` with the given numeric inputs after the job.
    fn apply_node(kind: K, job: &GcodeJob, values: &[f64]) -> Result<GcodeJob, String> {
        let mut g = Graph::default();
        let id = g.add(kind, [0., 0.]).unwrap();
        let node = g.node(id).unwrap().clone();
        let mut inputs = vec![Tree::single(Value::Gcode(Arc::new(job.clone())))];
        inputs.extend(values.iter().map(|&v| Tree::single(Value::Number(v))));
        apply(&node, &inputs, job, &never)
    }

    /// Two disjoint closed boxes in one mesh, both from z = 0 to `height`. The small
    /// box is `big_side + 2` to the right of the big one.
    fn combined_boxes(big_side: f64, small_side: f64, height: f64) -> Mesh {
        let mut mesh = Mesh::default();
        for (side, x) in [(big_side, 0.0), (small_side, big_side + 2.0)] {
            let mut b = cube_mesh(side);
            for v in &mut b.vertices {
                v[0] += x;
                v[2] *= height / side;
            }
            let base = mesh.vertices.len() as u32;
            mesh.vertices.extend(b.vertices);
            mesh.triangles
                .extend(b.triangles.into_iter().map(|t| t.map(|i| i + base)));
        }
        mesh
    }

    fn max_x(paths: &[PathSeg], layer: u32) -> f64 {
        paths
            .iter()
            .filter(|p| p.layer == layer && p.kind == PathKind::Outer)
            .flat_map(|p| p.pts.iter())
            .map(|p| p[0])
            .fold(f64::MIN, f64::max)
    }

    fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<[f64; 2]> {
        vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
    }

    fn job_with_loops(loops: Vec<Vec<[f64; 2]>>) -> GcodeJob {
        let mut job = cube_job();
        job.slices = vec![Slice {
            z_top: job.profile.layer_h,
            loops,
        }];
        job
    }

    #[test]
    fn elephant_foot_moves_only_the_first_layer_inward() {
        let job = cube_job();
        let (plain, _) =
            contour_paths(&job, first_layer_cfg(FirstLayer::default()), &never).unwrap();
        let shift = FirstLayer {
            elephant: 0.2,
            ..FirstLayer::default()
        };
        let (shrunk, notes) = contour_paths(&job, first_layer_cfg(shift), &never).unwrap();
        assert!(notes.is_empty());
        assert!((max_x(&plain, 0) - max_x(&shrunk, 0) - 0.2).abs() < 1e-6);
        assert!((max_x(&plain, 1) - max_x(&shrunk, 1)).abs() < 1e-9);
    }

    #[test]
    fn elephant_foot_warns_and_keeps_a_contour_that_would_vanish() {
        let job = cube_job();
        let (plain, _) =
            contour_paths(&job, first_layer_cfg(FirstLayer::default()), &never).unwrap();
        let huge = FirstLayer {
            elephant: 9.9,
            ..FirstLayer::default()
        };
        let (kept, notes) = contour_paths(&job, first_layer_cfg(huge), &never).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(!notes[0].error);
        assert!((max_x(&plain, 0) - max_x(&kept, 0)).abs() < 1e-9);
    }

    #[test]
    fn brim_lines_sit_outside_the_first_layer_and_match_the_path_count() {
        let job = cube_job();
        let w = job.profile.width;
        let brim = FirstLayer {
            brim_width: 1.0,
            ..FirstLayer::default()
        };
        let (plain, _) =
            contour_paths(&job, first_layer_cfg(FirstLayer::default()), &never).unwrap();
        let (with_brim, _) = contour_paths(&job, first_layer_cfg(brim), &never).unwrap();
        // One wall plus ceil(1.0 / width) brim lines on the first layer only.
        let lines = (1.0 / w).ceil() as usize;
        let count = |paths: &[PathSeg], layer| {
            paths
                .iter()
                .filter(|p| p.layer == layer && p.closed)
                .count()
        };
        assert_eq!(count(&with_brim, 0), count(&plain, 0) + lines);
        assert_eq!(count(&with_brim, 1), count(&plain, 1));
        // The outermost brim line is (lines - 0.5) widths outside the wall bead's
        // outer edge (the wall centreline plus half a line width).
        let wall_outer = max_x(&plain, 1) + 0.5 * w;
        let expected = (lines as f64 - 0.5) * w;
        assert!((max_x(&with_brim, 0) - wall_outer - expected).abs() < 1e-6);
    }

    #[test]
    fn first_layer_brim_and_skirt_gaps_use_the_wall_outer_edge_in_both_inset_modes() {
        let job = cube_job();
        let w = job.profile.width;
        let lines = (1.0 / w).ceil() as usize;
        for inset in [false, true] {
            let mut plain_cfg = first_layer_cfg(FirstLayer::default());
            plain_cfg.inset = inset;
            let (plain, _) = contour_paths(&job, plain_cfg, &never).unwrap();
            let wall_outer = max_x(&plain, 1) + 0.5 * w;
            for gap in [0.0, 1.0] {
                let mut cfg = first_layer_cfg(FirstLayer {
                    brim_width: 1.0,
                    brim_gap: gap,
                    ..FirstLayer::default()
                });
                cfg.inset = inset;
                let (paths, notes) = contour_paths(&job, cfg, &never).unwrap();
                assert!(notes.is_empty());
                let expected = wall_outer + gap + (lines as f64 - 0.5) * w;
                assert!(
                    (max_x(&paths, 0) - expected).abs() < 1e-6,
                    "brim inset={inset} gap={gap}"
                );
            }
            let mut cfg = first_layer_cfg(FirstLayer {
                brim_width: 1.0,
                brim_gap: 0.5,
                skirt_gap: 1.5,
                ..FirstLayer::default()
            });
            cfg.inset = inset;
            let (paths, notes) = contour_paths(&job, cfg, &never).unwrap();
            assert!(notes.is_empty());
            let expected = wall_outer + 0.5 + lines as f64 * w + 1.5 + 0.5 * w;
            assert!(
                (max_x(&paths, 0) - expected).abs() < 1e-6,
                "skirt inset={inset}"
            );
        }
    }

    #[test]
    fn brim_is_added_around_an_island_inside_a_hole() {
        let job = job_with_loops(vec![
            square(40.0, 40.0, 110.0, 110.0),
            square(55.0, 55.0, 95.0, 95.0),
            square(70.0, 70.0, 80.0, 80.0),
        ]);
        let w = job.profile.width;
        let lines = (2.0 / w).ceil() as usize;
        let (plain, _) =
            contour_paths(&job, first_layer_cfg(FirstLayer::default()), &never).unwrap();
        let (with_brim, notes) = contour_paths(
            &job,
            first_layer_cfg(FirstLayer {
                brim_width: 2.0,
                ..FirstLayer::default()
            }),
            &never,
        )
        .unwrap();
        assert!(notes.is_empty());
        let count = |paths: &[PathSeg]| paths.iter().filter(|p| p.layer == 0 && p.closed).count();
        assert_eq!(count(&with_brim), count(&plain) + 2 * lines);
        let island_outer = 80.0 + 0.5 * w + (lines as f64 - 0.5) * w;
        assert!(with_brim.iter().any(|p| {
            p.layer == 0
                && p.closed
                && p.pts.iter().all(|q| q[0] < 84.0 && q[1] < 84.0)
                && (p.pts.iter().map(|q| q[0]).fold(f64::MIN, f64::max) - island_outer).abs() < 1e-6
        }));
    }

    #[test]
    fn overlapping_multi_object_skirt_is_rejected() {
        let job = job_with_loops(vec![
            square(40.0, 40.0, 50.0, 50.0),
            square(53.0, 40.0, 63.0, 50.0),
        ]);
        let err = contour_paths(
            &job,
            first_layer_cfg(FirstLayer {
                skirt_gap: 5.0,
                ..FirstLayer::default()
            }),
            &never,
        )
        .unwrap_err();
        assert_eq!(err, FIRST_LAYER_OVERLAP);
        let separated = job_with_loops(vec![
            square(40.0, 40.0, 50.0, 50.0),
            square(80.0, 40.0, 90.0, 50.0),
        ]);
        let (paths, notes) = contour_paths(
            &separated,
            first_layer_cfg(FirstLayer {
                skirt_gap: 5.0,
                ..FirstLayer::default()
            }),
            &never,
        )
        .unwrap();
        assert!(notes.is_empty());
        assert_eq!(
            paths
                .iter()
                .filter(|p| p.layer == 0 && p.closed && p.kind == PathKind::Outer)
                .count(),
            4
        );
    }

    #[test]
    fn overlapping_multi_object_brim_is_rejected() {
        let job = job_with_loops(vec![
            square(40.0, 40.0, 50.0, 50.0),
            square(53.0, 40.0, 63.0, 50.0),
        ]);
        let err = contour_paths(
            &job,
            first_layer_cfg(FirstLayer {
                brim_width: 5.0,
                ..FirstLayer::default()
            }),
            &never,
        )
        .unwrap_err();
        assert_eq!(err, FIRST_LAYER_OVERLAP);
    }

    #[test]
    fn overlapping_brim_rings_between_objects_are_rejected() {
        let job = job_with_loops(vec![
            square(40.0, 40.0, 50.0, 50.0),
            square(55.0, 40.0, 65.0, 50.0),
        ]);
        let err = contour_paths(
            &job,
            first_layer_cfg(FirstLayer {
                brim_width: 3.0,
                ..FirstLayer::default()
            }),
            &never,
        )
        .unwrap_err();
        assert_eq!(err, FIRST_LAYER_OVERLAP);
    }

    #[test]
    fn first_layer_ring_budget_is_checked_before_allocating_rings() {
        let mut loops = Vec::new();
        for row in 0..20 {
            for col in 0..20 {
                let x = 10.0 + col as f64 * 8.0;
                let y = 10.0 + row as f64 * 8.0;
                loops.push(square(x, y, x + 5.0, y + 5.0));
            }
        }
        assert_eq!(loops.len(), 400);
        let mut job = job_with_loops(loops);
        job.profile.width = 0.1;
        let err = contour_paths(
            &job,
            first_layer_cfg(FirstLayer {
                brim_width: 30.0,
                ..FirstLayer::default()
            }),
            &never,
        )
        .unwrap_err();
        assert_eq!(err, FIRST_LAYER_PATH_LIMIT);
    }

    #[test]
    fn first_layer_line_count_rejects_an_unbounded_width_ratio() {
        let first = FirstLayer {
            brim_width: 1.0,
            ..FirstLayer::default()
        };
        assert!(first_layer_line_count(first, 0.0).is_err());
        assert!(first_layer_line_count(first, f64::NAN).is_err());
        assert_eq!(first_layer_line_count(first, 0.42).unwrap(), 3);
    }

    #[test]
    fn bottom_density_sets_the_line_spacing_and_zero_fills_nothing() {
        let printer = Printer::from_preset(Preset::BambuA1MiniCorner);
        let job = GcodeJob::new(printer);
        let mesh = cube_mesh(20.0);
        let tree = Tree::single(Value::Mesh(Arc::new(mesh.clone())));
        let (slices, _) = slice_mesh(&tree, &mesh, &job, 1.0, true, &never).unwrap();
        let mut j = job.clone();
        j.slices = slices;
        j.profile.layer_h = 1.0;
        let base = ContourConfig {
            walls: 1,
            inner_first: false,
            bottom: 1,
            spacing: 1.0,
            inset: true,
            pattern: gcode::FillPattern::Zigzag,
            angle_deg: 0.,
            alternate: false,
            top: 0,
            density: 0.,
            bottom_density: 100.,
            first: FirstLayer::default(),
        };
        let infill_count = |bottom_density: f64| {
            let cfg = ContourConfig {
                bottom_density,
                ..base
            };
            contour_paths(&j, cfg, &never)
                .unwrap()
                .0
                .iter()
                .filter(|p| p.kind == PathKind::Infill)
                .count()
        };
        let full = infill_count(100.);
        let fifth = infill_count(20.);
        assert!(full > 0);
        // Spacing is width / density, so 20 % gives about five times as many spaces.
        assert!(fifth * 4 <= full && full <= fifth * 6, "{full} vs {fifth}");
        assert_eq!(infill_count(0.), 0);
    }

    #[test]
    fn slice_contour_of_a_cube_gives_walls_and_a_filled_bottom() {
        let printer = Printer::from_preset(Preset::BambuA1MiniCorner);
        let job = GcodeJob::new(printer);
        let mesh = cube_mesh(20.0);
        let tree = Tree::single(Value::Mesh(Arc::new(mesh.clone())));
        let (slices, _) = slice_mesh(&tree, &mesh, &job, 1.0, true, &never).unwrap();
        assert_eq!(slices.len(), 20);
        // Placed on the bed centre.
        let first = slices[0].loops[0][0];
        assert!(first[0] >= 80.0 - 1e-6 && first[0] <= 100.0 + 1e-6);
        let mut j = job.clone();
        j.slices = slices;
        j.profile.layer_h = 1.0;
        let cfg = ContourConfig {
            walls: 2,
            inner_first: false,
            bottom: 2,
            spacing: 1.0,
            inset: true,
            pattern: gcode::FillPattern::Zigzag,
            angle_deg: 0.,
            alternate: false,
            top: 0,
            density: 0.,
            bottom_density: 100.,
            first: FirstLayer::default(),
        };
        let paths = contour_paths(&j, cfg, &never).unwrap().0;
        let outer = paths.iter().filter(|p| p.kind == PathKind::Outer).count();
        let inner = paths.iter().filter(|p| p.kind == PathKind::Inner).count();
        let infill = paths.iter().filter(|p| p.kind == PathKind::Infill).count();
        assert_eq!(outer, 20);
        assert_eq!(inner, 20);
        assert!(infill > 10);
        assert!(
            paths
                .iter()
                .all(|p| p.pts.iter().all(|q| q.iter().all(|v| v.is_finite())))
        );
        // Order 0 puts the outer wall first inside a layer; order 1 the inner wall.
        assert_eq!(paths[0].kind, PathKind::Outer);
        let cfg = ContourConfig {
            inner_first: true,
            ..cfg
        };
        let swapped = contour_paths(&j, cfg, &never).unwrap().0;
        assert_eq!(swapped[0].kind, PathKind::Inner);
    }

    #[test]
    fn spiral_has_equal_pitch_and_rises_one_layer_per_turn() {
        let printer = Printer::from_preset(Preset::BambuA1MiniCorner);
        let mut job = GcodeJob::new(printer);
        let mesh = cube_mesh(20.0);
        let tree = Tree::single(Value::Mesh(Arc::new(mesh.clone())));
        job.slices = slice_mesh(&tree, &mesh, &job, 0.5, true, &never).unwrap().0;
        job.profile.layer_h = 0.5;
        let paths = spiral_paths(&job, 2, 1.0, true, &never).unwrap();
        let spiral = paths.iter().find(|p| p.kind == PathKind::Spiral).unwrap();
        let (mut min_rate, mut max_rate) = (f64::INFINITY, 0.0f64);
        for w in spiral.pts.windows(2) {
            let dxy = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
            if dxy > 0.5 {
                let rate = (w[1][2] - w[0][2]) / dxy;
                min_rate = min_rate.min(rate);
                max_rate = max_rate.max(rate);
            }
        }
        // 0.5 mm per turn of 4 x 19 = 76 mm: about 0.0066 mm per mm, the same everywhere on straight runs.
        assert!((min_rate - max_rate).abs() < 0.002, "{min_rate} {max_rate}");
        let top = spiral.pts.last().unwrap()[2];
        assert!((top - 20.0).abs() < 1e-6, "{top}");
        assert!(spiral_paths(&job, 50, 1.0, true, &never).is_err());
    }

    #[test]
    fn open_mesh_is_refused_with_a_japanese_error() {
        let job = GcodeJob::new(Printer::from_preset(Preset::GenericMarlin));
        let mut mesh = cube_mesh(10.0);
        mesh.triangles.pop();
        let tree = Tree::single(Value::Mesh(Arc::new(mesh.clone())));
        let err = slice_mesh(&tree, &mesh, &job, 0.5, true, &never).unwrap_err();
        assert!(err.contains("閉じた"));
    }

    #[test]
    fn graph_vase_to_gcode_end_to_end() {
        let mut g = Graph::default();
        let cube = g.add(K::Box, [0., 0.]).unwrap();
        let printer = g.add(K::GcodePrinter, [0., 0.]).unwrap();
        let slice = g.add(K::GcodeSlice, [0., 0.]).unwrap();
        g.connect(cube, slice, "mesh").unwrap();
        g.connect(printer, slice, "job").unwrap();
        let spiral = g.add(K::GcodeSpiral, [0., 0.]).unwrap();
        g.connect(slice, spiral, "job").unwrap();
        let est = g.add(K::GcodeEstimate, [0., 0.]).unwrap();
        g.connect(spiral, est, "job").unwrap();
        let tree = eval(&g, spiral).unwrap();
        let Some(Value::Gcode(job)) = tree.branches.values().flatten().next() else {
            panic!("no job");
        };
        let (text, stats) = job.render(&never).unwrap();
        assert!(text.contains("M82") && text.contains("G92 E0"));
        assert!(stats.seconds > 0.0);
        let minutes = eval(&g, est).unwrap();
        assert!(
            minutes
                .branches
                .values()
                .flatten()
                .next()
                .unwrap()
                .number()
                .unwrap()
                > 0.0
        );
    }

    #[test]
    fn color_change_nodes_put_m600_in_the_written_file() {
        let mut g = Graph::default();
        let cube = g.add(K::Box, [0., 0.]).unwrap();
        let printer = g.add(K::GcodePrinter, [0., 0.]).unwrap();
        let slice = g.add(K::GcodeSlice, [0., 0.]).unwrap();
        g.connect(cube, slice, "mesh").unwrap();
        g.connect(printer, slice, "job").unwrap();
        let contour = g.add(K::GcodeContour, [0., 0.]).unwrap();
        g.connect(slice, contour, "job").unwrap();
        let gradient = g.add(K::GcodeColorGradient, [0., 0.]).unwrap();
        g.connect(contour, gradient, "job").unwrap();
        g.node_mut(gradient).unwrap().params.extend([
            ("from_layer".to_string(), 5.),
            ("to_layer".to_string(), 25.),
            ("count".to_string(), 3.),
        ]);
        let change = g.add(K::GcodeColorChange, [0., 0.]).unwrap();
        g.connect(gradient, change, "job").unwrap();
        g.node_mut(change)
            .unwrap()
            .params
            .extend([("layer".to_string(), 30.)]);
        let tree = eval(&g, change).unwrap();
        let Some(Value::Gcode(job)) = tree.branches.values().flatten().next() else {
            panic!("no job");
        };
        assert_eq!(job.color_changes, vec![5, 15, 25, 30]);
        assert!(job.render(&never).unwrap_err().contains("M600"));

        g.node_mut(printer).unwrap().params.extend([
            ("preset".to_string(), 4.),
            ("m600_confirmed".to_string(), 1.),
        ]);
        let tree = eval(&g, change).unwrap();
        let Some(Value::Gcode(job)) = tree.branches.values().flatten().next() else {
            panic!("no job");
        };
        let (text, stats) = job.render(&never).unwrap();
        assert_eq!(text.matches("M600").count(), 4);
        assert_eq!(stats.color_changes, 4);
    }

    fn join_tree(job: GcodeJob) -> Tree {
        Tree::single(Value::Gcode(Arc::new(job)))
    }

    fn join_trees(a: Tree, b: Tree) -> Result<GcodeJob, String> {
        let tree = join(&[a, b])?;
        let Some(Value::Gcode(job)) = tree.branches.values().flatten().next() else {
            return Err("結合結果に Gコードがありません。".into());
        };
        Ok((**job).clone())
    }

    fn join_jobs(a: GcodeJob, b: GcodeJob) -> Result<GcodeJob, String> {
        join_trees(join_tree(a), join_tree(b))
    }

    fn join_test_job(printer: Printer, layers: &[u32]) -> GcodeJob {
        let mut job = GcodeJob::new(printer);
        for &layer in layers {
            let z = 0.2 * f64::from(layer + 1);
            job.paths.push(PathSeg {
                pts: vec![[20.0, 20.0, z], [40.0, 20.0, z], [40.0, 40.0, z]],
                kind: PathKind::Outer,
                layer,
                rank: 0,
                closed: false,
            });
        }
        job
    }

    #[test]
    fn join_rejects_corner_and_center_origin_mix() {
        let a = join_test_job(Printer::from_preset(Preset::BambuA1MiniCorner), &[0]);
        let b = join_test_job(Printer::from_preset(Preset::BambuA1MiniCenter), &[0]);
        let err = join_jobs(a, b).unwrap_err();
        assert!(
            err.contains("原点") && err.contains("一致しません"),
            "{err}"
        );

        // Even with the same machine spec, a changed origin offset is refused.
        let a = join_test_job(Printer::from_preset(Preset::GenericMarlin), &[0]);
        let mut b = join_test_job(Printer::from_preset(Preset::GenericMarlin), &[0]);
        b.printer.origin = Origin::Center;
        let err = join_jobs(a, b).unwrap_err();
        assert!(
            err.contains("原点") && err.contains("一致しません"),
            "{err}"
        );
    }

    #[test]
    fn join_rejects_mismatched_printer_firmware_and_bed() {
        // Different firmware (Marlin vs Bambu Lab), same corner origin.
        let a = join_test_job(Printer::from_preset(Preset::GenericMarlin), &[0]);
        let b = join_test_job(Printer::from_preset(Preset::BambuA1MiniCorner), &[0]);
        let err = join_jobs(a, b).unwrap_err();
        assert!(
            err.contains("ファームウェア") && err.contains("一致しません"),
            "{err}"
        );

        // Different machine, same firmware, origin and bed size.
        let a = join_test_job(Printer::from_preset(Preset::GenericMarlin), &[0]);
        let kobra = crate::printer_presets::by_id("kobra_2_neo").unwrap();
        let b = join_test_job(Printer::from_spec(kobra), &[0]);
        let err = join_jobs(a, b).unwrap_err();
        assert!(
            err.contains("機種") && err.contains("一致しません"),
            "{err}"
        );

        // Same machine but different bed size.
        let a = join_test_job(Printer::from_preset(Preset::GenericMarlin), &[0]);
        let mut b = join_test_job(Printer::from_preset(Preset::GenericMarlin), &[0]);
        b.printer.bed[0] = 200.0;
        let err = join_jobs(a, b).unwrap_err();
        assert!(
            err.contains("ベッド") && err.contains("一致しません"),
            "{err}"
        );
    }

    #[test]
    fn join_rejects_mismatched_layer_width_filament_and_extrusion_mode() {
        let base = || Printer::from_preset(Preset::GenericMarlin);
        let check = |b: GcodeJob, needle: &str| {
            let a = join_test_job(base(), &[0]);
            let err = join_jobs(a, b).unwrap_err();
            assert!(
                err.contains(needle) && err.contains("一致しません"),
                "{needle}: {err}"
            );
        };

        let mut b = join_test_job(base(), &[0]);
        b.profile.layer_h = 0.3;
        check(b, "層の高さ");

        let mut b = join_test_job(base(), &[0]);
        b.profile.width = 0.5;
        check(b, "線幅");

        let mut b = join_test_job(base(), &[0]);
        b.printer.filament_d = 2.85;
        check(b, "フィラメント径");

        let mut b = join_test_job(base(), &[0]);
        b.profile.relative_e = true;
        check(b, "押出モード");

        let mut b = join_test_job(base(), &[0]);
        b.profile.flow_pct = 120.0;
        check(b, "流量");

        let mut b = join_test_job(base(), &[0]);
        b.profile.nozzle_c = 230.0;
        check(b, "ノズル温度");

        let mut b = join_test_job(base(), &[0]);
        b.profile.bed_c = 70.0;
        check(b, "ベッド温度");

        let mut b = join_test_job(base(), &[0]);
        b.profile.max_flow_mm3_s = 10.0;
        check(b, "最大押出流量");

        let mut b = join_test_job(base(), &[0]);
        b.profile.fan_pct = 50.0;
        check(b, "ファン");

        // Matching settings still join.
        let a = join_test_job(base(), &[0]);
        let b = join_test_job(base(), &[0]);
        assert!(join_jobs(a, b).is_ok());
    }

    #[test]
    fn join_allows_irrelevant_m600_confirmation_difference_but_rejects_required_m600() {
        let mut confirmed = Printer::from_preset(Preset::GenericMarlin);
        confirmed.m600_confirmed = true;
        let unconfirmed = Printer::from_preset(Preset::GenericMarlin);

        // A can emit M600 and its settings win, so B's unconfirmed flag is harmless.
        let mut a = join_test_job(confirmed.clone(), &[0, 1]);
        a.add_color_changes(&[1]).unwrap();
        let b = join_test_job(unconfirmed.clone(), &[0, 1]);
        let job = join_jobs(a, b).unwrap();
        let (text, _) = job.render(&never).unwrap();
        assert_eq!(text.matches("M600").count(), 1, "{text}");

        // B's confirmation is irrelevant when B asks for no M600 (end Auto, no color changes).
        let a = join_test_job(unconfirmed.clone(), &[0]);
        let b = join_test_job(confirmed.clone(), &[0]);
        assert!(join_jobs(a, b).is_ok());

        // B's start script is discarded, so M600 there does not force A's setting.
        let a = join_test_job(unconfirmed.clone(), &[0]);
        let mut b = join_test_job(confirmed.clone(), &[0]);
        b.start = Script {
            mode: ScriptMode::Custom,
            text: "M600".into(),
        };
        assert!(join_jobs(a, b).is_ok());

        // B reserves a color change, so it needs M600 and A cannot emit it.
        let a = join_test_job(unconfirmed.clone(), &[0]);
        let mut b = join_test_job(confirmed.clone(), &[0, 1]);
        b.add_color_changes(&[1]).unwrap();
        let err = join_jobs(a, b).unwrap_err();
        assert!(
            err.contains("M600") && err.contains("一致しません"),
            "{err}"
        );

        // B's custom end script requires M600, but A is unconfirmed.
        let a = join_test_job(unconfirmed, &[0]);
        let mut b = join_test_job(confirmed, &[0]);
        b.end = Script {
            mode: ScriptMode::Custom,
            text: "M600 ; swap".into(),
        };
        let err = join_jobs(a, b).unwrap_err();
        assert!(
            err.contains("M600") && err.contains("一致しません"),
            "{err}"
        );
    }

    #[test]
    fn join_rejects_only_klipper_macro_differences_used_by_b_end() {
        let klipper = || Printer::from_spec(crate::printer_presets::by_id("ender3_v3").unwrap());
        let mut with_macros = klipper();
        with_macros.use_klipper_macros = true;
        let without_macros = klipper();

        // B's Auto end is not used (A's end stays), so B's macro flag is irrelevant.
        let a = join_test_job(without_macros.clone(), &[0]);
        let b = join_test_job(with_macros.clone(), &[0]);
        assert!(join_jobs(a, b).is_ok());

        // B's AutoPlus end uses macros itself, but A is configured without macros.
        let a = join_test_job(without_macros.clone(), &[0]);
        let mut b = join_test_job(with_macros.clone(), &[0]);
        b.end = Script {
            mode: ScriptMode::AutoPlus,
            text: String::new(),
        };
        let err = join_jobs(a, b).unwrap_err();
        assert!(
            err.contains("Klipper マクロ") && err.contains("一致しません"),
            "{err}"
        );

        // Explicit PRINT_END in B's custom end is also refused.
        let a = join_test_job(without_macros.clone(), &[0]);
        let mut b = join_test_job(with_macros.clone(), &[0]);
        b.end = Script {
            mode: ScriptMode::Custom,
            text: "PRINT_END".into(),
        };
        let err = join_jobs(a, b).unwrap_err();
        assert!(
            err.contains("Klipper マクロ") && err.contains("PRINT_END"),
            "{err}"
        );

        // A comment mentioning PRINT_END does not require the macro.
        let a = join_test_job(without_macros.clone(), &[0]);
        let mut b = join_test_job(with_macros.clone(), &[0]);
        b.end = Script {
            mode: ScriptMode::Custom,
            text: "; PRINT_END".into(),
        };
        assert!(join_jobs(a, b).is_ok());

        // A's macros are available, so B's macro-off end is safely rendered with A's config.
        let a = join_test_job(with_macros, &[0]);
        let mut b = join_test_job(without_macros.clone(), &[0]);
        b.end = Script {
            mode: ScriptMode::AutoPlus,
            text: String::new(),
        };
        let job = join_jobs(a, b).unwrap();
        let (text, _) = job.render(&never).unwrap();
        assert!(
            text.contains("PRINT_START") && text.contains("PRINT_END"),
            "{text}"
        );

        // The macro flag is unused on non-Klipper firmware, so a difference there is harmless.
        let a = join_test_job(Printer::from_preset(Preset::GenericMarlin), &[0]);
        let mut printer = Printer::from_preset(Preset::GenericMarlin);
        printer.use_klipper_macros = true;
        let mut b = join_test_job(printer, &[0]);
        b.end = Script {
            mode: ScriptMode::AutoPlus,
            text: String::new(),
        };
        assert!(join_jobs(a, b).is_ok());
    }

    #[test]
    fn join_propagates_color_change_limit_error_and_accepts_exact_limit() {
        let mut a = join_test_job(Printer::from_preset(Preset::GenericMarlin), &[127]);
        a.color_changes = (1..=200).collect();
        let mut b = join_test_job(Printer::from_preset(Preset::GenericMarlin), &[0]);
        b.color_changes = (1..=200).collect();
        // A has 128 layers, so B's changes shift to 129..=328: 328 distinct changes.
        let err = join_jobs(a, b).unwrap_err();
        assert!(err.contains("色替え") && err.contains("256"), "{err}");

        // Exactly MAX_COLOR_CHANGES is accepted.
        let mut a = join_test_job(Printer::from_preset(Preset::GenericMarlin), &[127]);
        a.color_changes = (1..=128).collect();
        let mut b = join_test_job(Printer::from_preset(Preset::GenericMarlin), &[0]);
        b.color_changes = (1..=128).collect();
        let job = join_jobs(a, b).unwrap();
        assert_eq!(
            job.color_changes,
            (1..=MAX_COLOR_CHANGES as u32).collect::<Vec<_>>()
        );
    }

    #[test]
    fn join_keeps_a_settings_start_and_b_end_while_shifting_layers() {
        let mut printer = Printer::from_preset(Preset::GenericMarlin);
        printer.m600_confirmed = true;

        let mut a = join_test_job(printer.clone(), &[0, 1]);
        a.start = Script {
            mode: ScriptMode::AutoPlus,
            text: "; A start".into(),
        };
        a.end = Script {
            mode: ScriptMode::Custom,
            text: "; A end".into(),
        };
        a.add_color_changes(&[1]).unwrap();

        let mut b = join_test_job(printer, &[0, 1]);
        b.start = Script {
            mode: ScriptMode::Custom,
            text: "; B start".into(),
        };
        b.end = Script {
            mode: ScriptMode::AutoPlus,
            text: "; B end".into(),
        };
        // Purely stylistic settings may differ; A's values still win.
        b.profile.speed_outer = 12.0;
        b.add_color_changes(&[1]).unwrap();

        let job = join_jobs(a.clone(), b.clone()).unwrap();
        assert_eq!(job.printer.spec.id, "generic_marlin");
        assert_eq!(job.profile, a.profile);
        assert_eq!(job.start, a.start);
        assert_eq!(job.end, b.end);
        assert_eq!(job.color_changes, vec![1, 3]);
        assert_eq!(
            job.paths.iter().map(|p| p.layer).collect::<Vec<_>>(),
            vec![0, 1, 2, 3]
        );
        let zs: Vec<f64> = job.paths.iter().map(|p| p.pts[0][2]).collect();
        for (actual, expected) in zs.iter().zip([0.2, 0.4, 0.6, 0.8]) {
            assert!((actual - expected).abs() < 1e-9, "{zs:?}");
        }
        let (text, stats) = job.render(&never).unwrap();
        assert!(text.contains("; A start"), "{text}");
        assert!(!text.contains("; B start"), "{text}");
        assert!(!text.contains("; A end"), "{text}");
        assert!(text.contains("; B end"), "{text}");
        assert_eq!(text.matches("M600").count(), 2);
        assert_eq!(stats.color_changes, 2);
        assert_eq!(stats.layers, 4);
        let layer_z: Vec<&str> = text
            .lines()
            .filter(|line| line.starts_with(";Z:"))
            .collect();
        assert_eq!(
            layer_z,
            vec![";Z:0.200", ";Z:0.400", ";Z:0.600", ";Z:0.800"]
        );

        // An Auto end on B leaves A's end in place.
        let mut b_auto = b;
        b_auto.end = Script::default();
        let job = join_jobs(a, b_auto).unwrap();
        assert_eq!(job.end.mode, ScriptMode::Custom);
        assert_eq!(job.end.text, "; A end");
    }

    #[test]
    fn join_shifts_b_heights_including_hops_and_retractions() {
        let mut printer = Printer::from_preset(Preset::GenericMarlin);
        printer.m600_confirmed = true;
        let mut a = join_test_job(printer.clone(), &[0, 1]);
        a.profile.hop_mm = 2.0;
        let mut b = join_test_job(printer, &[0, 1]);
        // Move B away from A so the layer boundary needs a travel, hop and retraction.
        for path in &mut b.paths {
            for point in &mut path.pts {
                point[0] += 60.0;
            }
        }
        let job = join_jobs(a, b).unwrap();
        assert_eq!(
            job.paths.iter().map(|p| p.layer).collect::<Vec<_>>(),
            vec![0, 1, 2, 3]
        );
        let zs: Vec<f64> = job.paths.iter().map(|p| p.pts[0][2]).collect();
        for (actual, expected) in zs.iter().zip([0.2, 0.4, 0.6, 0.8]) {
            assert!((actual - expected).abs() < 1e-9, "{zs:?}");
        }

        let mut retracts = Vec::new();
        let mut unretracts = Vec::new();
        let mut prints = Vec::new();
        let mut hop_tops = Vec::new();
        job.walk(&never, &mut |m| {
            match m.op {
                Op::Retract => retracts.push((m.from[2], m.e)),
                Op::Unretract => unretracts.push((m.from[2], m.e)),
                Op::Print => prints.push((m.layer, m.to[2])),
                Op::Travel if m.hop => hop_tops.push(m.from[2].max(m.to[2])),
                _ => {}
            }
            Ok(())
        })
        .unwrap();
        assert!(
            retracts
                .iter()
                .any(|&(z, e)| (z - 0.4).abs() < 1e-9 && (e + 0.8).abs() < 1e-9),
            "{retracts:?}"
        );
        assert!(
            unretracts
                .iter()
                .any(|&(z, e)| (z - 0.6).abs() < 1e-9 && (e - 0.8).abs() < 1e-9),
            "{unretracts:?}"
        );
        assert!(!prints.is_empty());
        for &(layer, z) in &prints {
            let expected = 0.2 * f64::from(layer + 1);
            assert!((z - expected).abs() < 1e-9, "layer {layer}: z {z}");
        }
        assert!(
            hop_tops.iter().any(|&z| (z - 2.6).abs() < 1e-9),
            "{hop_tops:?}"
        );

        let (text, stats) = job.render(&never).unwrap();
        assert_eq!(stats.layers, 4);
        let layer_z: Vec<&str> = text
            .lines()
            .filter(|line| line.starts_with(";Z:"))
            .collect();
        assert_eq!(
            layer_z,
            vec![";Z:0.200", ";Z:0.400", ";Z:0.600", ";Z:0.800"]
        );
        assert!(
            text.contains(";LAYER:2") && text.contains(";LAYER:3"),
            "{text}"
        );
    }

    #[test]
    fn join_error_reaches_downstream_safety_estimate_and_preview_nodes() {
        let mut g = Graph::default();
        let printer_a = g.add(K::GcodePrinter, [0., 0.]).unwrap();
        let printer_b = g.add(K::GcodePrinter, [0., 0.]).unwrap();
        g.node_mut(printer_b)
            .unwrap()
            .params
            .extend([("preset".to_string(), 1.)]);
        let join_node = g.add(K::GcodeJoin, [0., 0.]).unwrap();
        g.connect(printer_a, join_node, "a").unwrap();
        g.connect(printer_b, join_node, "b").unwrap();
        let err = eval(&g, join_node).unwrap_err();
        assert!(
            err.contains("原点") && err.contains("一致しません"),
            "{err}"
        );

        let safety = g.add(K::GcodeSafety, [0., 0.]).unwrap();
        let estimate = g.add(K::GcodeEstimate, [0., 0.]).unwrap();
        let preview = g.add(K::GcodePreview, [0., 0.]).unwrap();
        g.connect(join_node, safety, "job").unwrap();
        g.connect(join_node, estimate, "job").unwrap();
        g.connect(join_node, preview, "job").unwrap();
        for id in [safety, estimate, preview] {
            let err = eval(&g, id).unwrap_err();
            assert!(err.contains("入力元にエラー"), "{err}");
        }
    }

    #[test]
    fn missing_inputs_give_japanese_errors_not_panics() {
        let mut g = Graph::default();
        for &kind in KINDS {
            let id = g.add(kind, [0., 0.]).unwrap();
            let r = eval(&g, id);
            if let Err(e) = r {
                assert!(!e.is_empty());
            }
        }
    }

    #[test]
    fn spiral_node_rejects_disjoint_slice_but_keeps_a_nested_boundary() {
        let ring = |x: f64, y: f64, size: f64| {
            vec![[x, y], [x + size, y], [x + size, y + size], [x, y + size]]
        };
        let outer = ring(10., 10., 20.);
        let mut job = GcodeJob::new(Printer::from_preset(Preset::GenericMarlin));
        let h = job.profile.layer_h;
        job.slices = (1..=4)
            .map(|k| Slice {
                z_top: f64::from(k) * h,
                loops: vec![outer.clone(), ring(35., 10., 7.)],
            })
            .collect();
        assert!(matches!(
            spiral_paths(&job, 1, 1., false, &|| false),
            Err(error) if error.contains("別々の外側輪郭")
        ));
        for slice in &mut job.slices {
            slice.loops[1] = ring(15., 15., 7.);
        }
        let paths = spiral_paths(&job, 1, 1., false, &|| false).unwrap();
        assert!(paths.iter().any(|path| path.kind == PathKind::Spiral));
        for slice in &mut job.slices {
            // Sibling cavity remains valid and source ring order is irrelevant.
            slice.loops = vec![ring(25., 25., 3.), slice.loops[1].clone(), outer.clone()];
        }
        assert!(spiral_paths(&job, 1, 1., false, &|| false).is_ok());
        for slice in &mut job.slices {
            slice.loops.insert(0, ring(16., 16., 2.));
        }
        assert!(matches!(
            spiral_paths(&job, 1, 1., false, &|| false),
            Err(error) if error.contains("別々の外側輪郭")
        ));
    }

    /// Outer box from `lo` to `hi`, with a through cavity from `ilo` to `ihi` in X/Y
    /// (two closed shells sharing the same Z range).
    fn hollow_box(lo: f64, hi: f64, ilo: f64, ihi: f64) -> Mesh {
        let faces: [[u32; 3]; 12] = [
            [0, 2, 3],
            [0, 3, 1],
            [4, 5, 7],
            [4, 7, 6],
            [0, 1, 5],
            [0, 5, 4],
            [2, 6, 7],
            [2, 7, 3],
            [1, 3, 7],
            [1, 7, 5],
            [0, 4, 6],
            [0, 6, 2],
        ];
        let corners = |a: f64, b: f64, z0: f64, z1: f64| -> Vec<[f64; 3]> {
            (0..8)
                .map(|k| {
                    [
                        if k & 1 == 0 { a } else { b },
                        if k & 2 == 0 { a } else { b },
                        if k & 4 == 0 { z0 } else { z1 },
                    ]
                })
                .collect()
        };
        let mut vertices = corners(lo, hi, lo, hi);
        let mut triangles = faces.to_vec();
        vertices.extend(corners(ilo, ihi, lo, hi));
        triangles.extend(faces.iter().map(|t| {
            // The cavity shell faces into the cavity: flip winding and offset indices.
            [t[0] + 8, t[2] + 8, t[1] + 8]
        }));
        Mesh {
            vertices,
            triangles,
        }
    }

    /// Torus around the z axis (major radius 50, tube radius 10), outward-facing.
    fn torus_mesh(u: usize, v: usize) -> Mesh {
        use std::f64::consts::TAU;
        let mut m = Mesh::default();
        for i in 0..u {
            for j in 0..v {
                let a = i as f64 * TAU / u as f64;
                let b = j as f64 * TAU / v as f64;
                let r = 50. + 10. * b.cos();
                m.vertices.push([r * a.cos(), r * a.sin(), 10. * b.sin()]);
            }
        }
        let id = |i: usize, j: usize| ((i % u) * v + j % v) as u32;
        for i in 0..u {
            for j in 0..v {
                let (a, b, c, d) = (id(i, j), id(i + 1, j), id(i + 1, j + 1), id(i, j + 1));
                m.triangles.extend([[a, b, c], [a, c, d]]);
            }
        }
        m
    }

    #[test]
    fn hollow_box_keeps_the_cavity_wall_as_its_own_contour() {
        let printer = Printer::from_preset(Preset::BambuA1MiniCorner);
        let job = GcodeJob::new(printer);
        let mesh = hollow_box(0., 20., 5., 15.);
        let tree = Tree::single(Value::Mesh(Arc::new(mesh.clone())));
        let (slices, _) = slice_mesh(&tree, &mesh, &job, 1.0, false, &never).unwrap();
        assert!(slices.iter().all(|s| s.loops.len() == 2));
        let mut j = job.clone();
        j.slices = slices;
        j.profile.layer_h = 1.0;
        let cfg = ContourConfig {
            walls: 2,
            inner_first: false,
            bottom: 2,
            spacing: 1.0,
            inset: true,
            pattern: gcode::FillPattern::Zigzag,
            angle_deg: 0.,
            alternate: false,
            top: 0,
            density: 0.,
            bottom_density: 100.,
            first: FirstLayer::default(),
        };
        let paths = contour_paths(&j, cfg, &never).unwrap().0;
        // Every layer: outer boundary (2 walls) and cavity boundary (2 walls).
        for layer in 0..j.slices.len() as u32 {
            let walls: Vec<&PathSeg> = paths
                .iter()
                .filter(|p| p.layer == layer && p.kind != PathKind::Infill)
                .collect();
            assert_eq!(walls.len(), 4, "layer {layer}");
            let near_cavity = walls
                .iter()
                .filter(|p| p.pts.iter().all(|q| (4.0..=16.0).contains(&q[0])))
                .count();
            assert_eq!(near_cavity, 2, "cavity walls in layer {layer}");
        }
        // Bottom infill must not fill the cavity.
        for p in paths.iter().filter(|p| p.kind == PathKind::Infill) {
            let (a, b) = (p.pts[0], p.pts[1]);
            let mid = [(a[0] + b[0]) / 2., (a[1] + b[1]) / 2.];
            let in_cavity = (5.5..=14.5).contains(&mid[0]) && (5.5..=14.5).contains(&mid[1]);
            assert!(!in_cavity, "infill inside cavity at {mid:?}");
        }
    }

    #[test]
    fn torus_middle_layers_have_outer_and_hole_contours() {
        let printer = Printer::from_preset(Preset::BambuA1MiniCorner);
        let job = GcodeJob::new(printer);
        let mesh = torus_mesh(48, 16);
        let tree = Tree::single(Value::Mesh(Arc::new(mesh.clone())));
        let (slices, _) = slice_mesh(&tree, &mesh, &job, 1.0, true, &never).unwrap();
        let two_loop_layers: Vec<usize> = slices
            .iter()
            .enumerate()
            .filter(|(_, s)| s.loops.len() == 2)
            .map(|(k, _)| k)
            .collect();
        assert!(
            !two_loop_layers.is_empty(),
            "a torus must slice into a ring"
        );
        let mut j = job.clone();
        j.slices = slices;
        j.profile.layer_h = 1.0;
        let cfg = ContourConfig {
            walls: 2,
            inner_first: false,
            bottom: 0,
            spacing: 1.0,
            inset: true,
            pattern: gcode::FillPattern::Zigzag,
            angle_deg: 0.,
            alternate: false,
            top: 0,
            density: 0.,
            bottom_density: 100.,
            first: FirstLayer::default(),
        };
        let paths = contour_paths(&j, cfg, &never).unwrap().0;
        for layer in two_loop_layers {
            let walls = paths.iter().filter(|p| p.layer == layer as u32).count();
            assert_eq!(walls, 4, "layer {layer}");
        }
    }

    /// Infill rows (distinct Y values) of the given layer, sorted.
    fn infill_rows(paths: &[PathSeg], layer: u32) -> Vec<f64> {
        let mut ys: Vec<f64> = paths
            .iter()
            .filter(|p| p.kind == PathKind::Infill && p.layer == layer)
            .map(|p| p.pts[0][1])
            .collect();
        ys.sort_by(f64::total_cmp);
        ys.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        ys
    }

    fn cube_contour_with(bottom: usize, top: usize, density: f64) -> (Vec<PathSeg>, f64) {
        let printer = Printer::from_preset(Preset::BambuA1MiniCorner);
        let job = GcodeJob::new(printer);
        let mesh = cube_mesh(20.);
        let tree = Tree::single(Value::Mesh(Arc::new(mesh.clone())));
        let (slices, _) = slice_mesh(&tree, &mesh, &job, 1.0, true, &never).unwrap();
        let mut j = job.clone();
        j.slices = slices;
        j.profile.layer_h = 1.0;
        let width = j.profile.width;
        let cfg = ContourConfig {
            walls: 1,
            inner_first: false,
            bottom,
            spacing: 1.0,
            inset: true,
            pattern: gcode::FillPattern::Zigzag,
            angle_deg: 0.,
            alternate: false,
            top,
            density,
            bottom_density: 100.,
            first: FirstLayer::default(),
        };
        (contour_paths(&j, cfg, &never).unwrap().0, width)
    }

    #[test]
    fn density_twenty_percent_spaces_infill_lines_five_widths_apart() {
        let (paths, width) = cube_contour_with(0, 0, 20.);
        let rows = infill_rows(&paths, 10);
        assert!(rows.len() > 3, "expected infill rows, got {}", rows.len());
        let expected = width * 5.;
        for pair in rows.windows(2) {
            assert!(((pair[1] - pair[0]) - expected).abs() < 1e-6);
        }
    }

    #[test]
    fn density_zero_gives_no_infill_between_solid_layers() {
        let (paths, _) = cube_contour_with(0, 0, 0.);
        assert!(paths.iter().all(|p| p.kind != PathKind::Infill));
    }

    #[test]
    fn top_layers_are_solid_at_line_width_and_lower_layers_are_not() {
        let (paths, width) = cube_contour_with(0, 3, 0.);
        for layer in [17u32, 18, 19] {
            let rows = infill_rows(&paths, layer);
            assert!(rows.len() > 10, "layer {layer}");
            for pair in rows.windows(2) {
                assert!(((pair[1] - pair[0]) - width).abs() < 1e-6, "layer {layer}");
            }
        }
        assert!(infill_rows(&paths, 10).is_empty());
    }

    #[test]
    fn density_outside_zero_to_hundred_is_refused() {
        for bad in [-1.0, 100.5, f64::NAN] {
            let printer = Printer::from_preset(Preset::BambuA1MiniCorner);
            let job = GcodeJob::new(printer);
            let mesh = cube_mesh(20.);
            let tree = Tree::single(Value::Mesh(Arc::new(mesh.clone())));
            let (slices, _) = slice_mesh(&tree, &mesh, &job, 1.0, true, &never).unwrap();
            let mut j = job.clone();
            j.slices = slices;
            let cfg = ContourConfig {
                walls: 1,
                inner_first: false,
                bottom: 0,
                spacing: 1.0,
                inset: true,
                pattern: gcode::FillPattern::Zigzag,
                angle_deg: 0.,
                alternate: false,
                top: 0,
                density: bad,
                bottom_density: 100.,
                first: FirstLayer::default(),
            };
            assert!(contour_paths(&j, cfg, &never).is_err());
        }
    }

    fn first_layer_contour_cfg(first: FirstLayer) -> ContourConfig {
        ContourConfig {
            walls: 1,
            inner_first: false,
            bottom: 0,
            spacing: 1.0,
            inset: false,
            pattern: gcode::FillPattern::Zigzag,
            angle_deg: 0.,
            alternate: false,
            top: 0,
            density: 0.,
            bottom_density: 0.,
            first,
        }
    }

    fn hollow_contour_job() -> GcodeJob {
        let printer = Printer::from_preset(Preset::BambuA1MiniCorner);
        let job = GcodeJob::new(printer);
        let mesh = hollow_box(0.0, 20.0, 5.0, 15.0);
        let tree = Tree::single(Value::Mesh(Arc::new(mesh.clone())));
        let (slices, _) = slice_mesh(&tree, &mesh, &job, 1.0, false, &never).unwrap();
        let mut job = job;
        job.slices = slices;
        job.profile.layer_h = 1.0;
        job
    }

    fn path_max_x(paths: &[PathSeg], layer: u32) -> f64 {
        paths
            .iter()
            .filter(|p| p.layer == layer && p.kind == PathKind::Outer)
            .map(|p| p.pts.iter().map(|q| q[0]).fold(f64::MIN, f64::max))
            .fold(f64::INFINITY, f64::min)
    }

    fn outer_max_x(paths: &[PathSeg], layer: u32) -> f64 {
        paths
            .iter()
            .filter(|p| p.layer == layer && p.kind == PathKind::Outer)
            .map(|p| p.pts.iter().map(|q| q[0]).fold(f64::MIN, f64::max))
            .fold(f64::MIN, f64::max)
    }

    #[test]
    fn first_layer_ports_are_appended_and_disabled_by_default() {
        let inputs = K::GcodeContour.spec().inputs;
        let old = [
            "job",
            "walls",
            "order",
            "bottom_layers",
            "spacing",
            "inset",
            "pattern",
            "angle",
            "alternate",
            "top_layers",
            "density",
            "bottom_density",
        ];
        assert_eq!(inputs.len(), old.len() + 5);
        for (input, key) in inputs.iter().zip(old) {
            assert_eq!(input.key, key);
        }
        assert_eq!(inputs[12].key, "elephant_foot");
        assert_eq!(inputs[12].default, Some(0.));
        assert!(!inputs[12].integer);
        assert_eq!(inputs[13].key, "elephant_target");
        assert_eq!(inputs[13].default, Some(0.));
        assert!(inputs[13].integer);
        assert_eq!(inputs[14].key, "brim_width");
        assert_eq!(inputs[14].default, Some(0.));
        assert!(!inputs[14].integer);
        assert_eq!(inputs[15].key, "brim_gap");
        assert_eq!(inputs[15].default, Some(0.));
        assert!(!inputs[15].integer);
        assert_eq!(inputs[16].key, "skirt_gap");
        assert_eq!(inputs[16].default, Some(0.));
        assert!(!inputs[16].integer);
    }

    #[test]
    fn first_layer_default_is_identical_to_zero_settings() {
        let job = hollow_contour_job();
        let (plain, _) =
            contour_paths(&job, first_layer_contour_cfg(FirstLayer::default()), &never).unwrap();
        let (explicit_zero, _) = contour_paths(
            &job,
            first_layer_contour_cfg(FirstLayer {
                elephant: 0.,
                target: 2,
                ..FirstLayer::default()
            }),
            &never,
        )
        .unwrap();
        assert_eq!(plain, explicit_zero);
    }

    #[test]
    fn elephant_foot_outer_hole_and_both_targets_are_first_layer_only() {
        let job = hollow_contour_job();
        let (plain, _) =
            contour_paths(&job, first_layer_contour_cfg(FirstLayer::default()), &never).unwrap();
        let (outer, _) = contour_paths(
            &job,
            first_layer_contour_cfg(FirstLayer {
                elephant: 0.2,
                target: 0,
                ..FirstLayer::default()
            }),
            &never,
        )
        .unwrap();
        assert!((outer_max_x(&plain, 0) - outer_max_x(&outer, 0) - 0.2).abs() < 1e-6);
        assert!((path_max_x(&plain, 0) - path_max_x(&outer, 0)).abs() < 1e-9);
        assert!((outer_max_x(&plain, 1) - outer_max_x(&outer, 1)).abs() < 1e-9);

        let (holes, _) = contour_paths(
            &job,
            first_layer_contour_cfg(FirstLayer {
                elephant: 0.2,
                target: 1,
                ..FirstLayer::default()
            }),
            &never,
        )
        .unwrap();
        assert!((path_max_x(&holes, 0) - path_max_x(&plain, 0) - 0.2).abs() < 1e-6);
        assert!((outer_max_x(&plain, 0) - outer_max_x(&holes, 0)).abs() < 1e-9);
        assert!((path_max_x(&plain, 1) - path_max_x(&holes, 1)).abs() < 1e-9);

        let (both, _) = contour_paths(
            &job,
            first_layer_contour_cfg(FirstLayer {
                elephant: 0.2,
                target: 2,
                ..FirstLayer::default()
            }),
            &never,
        )
        .unwrap();
        assert!((outer_max_x(&plain, 0) - outer_max_x(&both, 0) - 0.2).abs() < 1e-6);
        assert!((path_max_x(&both, 0) - path_max_x(&plain, 0) - 0.2).abs() < 1e-6);
        assert!((outer_max_x(&plain, 1) - outer_max_x(&both, 1)).abs() < 1e-9);
        assert!((path_max_x(&plain, 1) - path_max_x(&both, 1)).abs() < 1e-9);
    }

    #[test]
    fn rejected_elephant_foot_collapse_matches_disabled_output() {
        let printer = Printer::from_preset(Preset::BambuA1MiniCorner);
        let mut job = GcodeJob::new(printer);
        job.profile.layer_h = 1.0;
        job.slices = vec![Slice {
            z_top: 1.0,
            loops: vec![vec![[0., 0.], [0.2, 0.], [0.2, 0.2], [0., 0.2]]],
        }];
        let disabled = ContourConfig {
            spacing: 0.05,
            ..first_layer_contour_cfg(FirstLayer::default())
        };
        assert!(contour_paths(&job, disabled, &never).is_err());
        let cfg = ContourConfig {
            spacing: 0.05,
            ..first_layer_contour_cfg(FirstLayer {
                elephant: 5.,
                target: 0,
                ..FirstLayer::default()
            })
        };
        // A rejected correction no longer relaxes the area cutoff, so asking for
        // it alone must not turn a dropped wall into an emitted one.
        assert!(contour_paths(&job, cfg, &never).is_err());
    }

    #[test]
    fn rejected_elephant_foot_loop_keeps_no_extra_wall() {
        let job = contour_job_with_loops(vec![
            rect_ring(0., 0., 20., 20.),
            rect_ring(30., 30., 30.2, 30.2),
        ]);
        let disabled_cfg = ContourConfig {
            spacing: 1.0,
            ..first_layer_contour_cfg(FirstLayer::default())
        };
        let disabled = contour_paths(&job, disabled_cfg, &never).unwrap().0;
        let cfg = ContourConfig {
            spacing: 1.0,
            ..first_layer_contour_cfg(FirstLayer {
                elephant: 0.5,
                target: 0,
                ..FirstLayer::default()
            })
        };
        let (enabled, notes) = contour_paths(&job, cfg, &never).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(notes[0].text.contains("補正"));
        assert_eq!(
            layer_wall_count(&disabled, 0),
            layer_wall_count(&enabled, 0)
        );
    }

    #[test]
    fn non_finite_elephant_foot_warns_and_leaves_output_unchanged() {
        let job = hollow_contour_job();
        let plain = contour_paths(&job, first_layer_contour_cfg(FirstLayer::default()), &never)
            .unwrap()
            .0;
        for elephant in [f64::NAN, f64::INFINITY] {
            let cfg = first_layer_contour_cfg(FirstLayer {
                elephant,
                target: 2,
                ..FirstLayer::default()
            });
            let (paths, notes) = contour_paths(&job, cfg, &never).unwrap();
            assert_eq!(paths, plain);
            assert_eq!(notes.len(), 1);
            assert!(!notes[0].error);
            assert!(notes[0].text.contains("有限"), "{}", notes[0].text);
        }
    }

    #[test]
    fn path_capacity_check_bounds_the_rollback() {
        use crate::gcode_job::MAX_PATHS;
        assert!(check_path_capacity(0, 0).is_ok());
        assert!(check_path_capacity(MAX_PATHS - 2, 1).is_ok());
        assert!(check_path_capacity(MAX_PATHS - 1, 1).is_err());
        assert!(check_path_capacity(usize::MAX, 1).is_err());
    }

    fn tolerance_graph_hole_x(hole_mm: f64, elephant: f64) -> (f64, f64) {
        let mut g = Graph::default();
        let source = g.add(K::Box, [0., 0.]).unwrap();
        g.bake_node(
            source,
            &Tree::single(Value::Mesh(Arc::new(hollow_box(0., 20., 5., 15.)))),
        )
        .unwrap();

        let tolerance = g.add(K::MeshTolerance, [200., 0.]).unwrap();
        g.node_mut(tolerance).unwrap().params.extend([
            ("sx".to_string(), 1.),
            ("sy".to_string(), 1.),
            ("sz".to_string(), 1.),
            ("offset".to_string(), 0.),
            ("hole".to_string(), hole_mm),
        ]);
        g.connect(source, tolerance, "mesh").unwrap();

        let printer = g.add(K::GcodePrinter, [0., 0.]).unwrap();
        let slice = g.add(K::GcodeSlice, [0., 0.]).unwrap();
        g.connect(tolerance, slice, "mesh").unwrap();
        g.connect(printer, slice, "job").unwrap();
        g.node_mut(slice)
            .unwrap()
            .params
            .insert("layer_height".into(), 2.);

        let contour = g.add(K::GcodeContour, [0., 0.]).unwrap();
        g.connect(slice, contour, "job").unwrap();
        g.node_mut(contour).unwrap().params.extend([
            ("walls".to_string(), 1.),
            ("bottom_layers".to_string(), 0.),
            ("spacing".to_string(), 1.),
            ("inset".to_string(), 0.),
            ("top_layers".to_string(), 0.),
            ("density".to_string(), 0.),
            ("bottom_density".to_string(), 0.),
            ("elephant_foot".to_string(), elephant),
            (
                "elephant_target".to_string(),
                if elephant > 0. { 1. } else { 0. },
            ),
        ]);

        let tree = eval(&g, contour).unwrap();
        let Some(Value::Gcode(job)) = tree.branches.values().flatten().next() else {
            panic!("no gcode job");
        };
        let hole_x = |layer: u32| {
            let xs: Vec<f64> = job
                .paths
                .iter()
                .filter(|p| p.layer == layer && p.kind == PathKind::Outer)
                .map(|p| p.pts.iter().map(|q| q[0]).fold(f64::MIN, f64::max))
                .collect();
            xs.iter().copied().fold(f64::INFINITY, f64::min)
        };
        let (first, second) = (hole_x(0), hole_x(1));
        assert!(
            first.is_finite() && second.is_finite(),
            "missing hole contours"
        );
        (first, second)
    }

    #[test]
    fn mesh_tolerance_hole_compensation_and_first_layer_apply_once() {
        let base = tolerance_graph_hole_x(0., 0.);
        let global = tolerance_graph_hole_x(0.2, 0.);
        let combined = tolerance_graph_hole_x(0.2, 0.1);

        // MeshTolerance.hole=0.2 changes the hole diameter by 0.2 mm
        // (0.1 mm per wall), on both layers.
        assert!(
            (global.0 - base.0 - 0.1).abs() < 0.02,
            "{base:?} {global:?}"
        );
        assert!(
            (global.1 - base.1 - 0.1).abs() < 0.02,
            "{base:?} {global:?}"
        );
        // The first-layer hole correction adds exactly one 0.1 mm wall shift on
        // layer 0, not a second copy of the global compensation.
        assert!(
            (combined.0 - global.0 - 0.1).abs() < 0.02,
            "{global:?} {combined:?}"
        );
        assert!(
            (combined.1 - global.1).abs() < 1e-9,
            "layer 1 must not receive the first-layer correction"
        );
    }

    fn contour_job_with_loops(loops: Vec<Vec<[f64; 2]>>) -> GcodeJob {
        let printer = Printer::from_preset(Preset::BambuA1MiniCorner);
        let mut job = GcodeJob::new(printer);
        job.profile.layer_h = 1.0;
        job.slices = vec![Slice { z_top: 1.0, loops }];
        job
    }

    fn rect_ring(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<[f64; 2]> {
        vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
    }

    fn wall_bounds(paths: &[PathSeg], layer: u32) -> (f64, f64, f64, f64) {
        let mut bounds = (
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
        );
        for path in paths
            .iter()
            .filter(|path| path.layer == layer && path.kind != PathKind::Infill)
        {
            for p in &path.pts {
                bounds.0 = bounds.0.min(p[0]);
                bounds.1 = bounds.1.max(p[0]);
                bounds.2 = bounds.2.min(p[1]);
                bounds.3 = bounds.3.max(p[1]);
            }
        }
        bounds
    }

    fn layer_wall_count(paths: &[PathSeg], layer: u32) -> usize {
        paths
            .iter()
            .filter(|path| path.layer == layer && path.kind != PathKind::Infill)
            .count()
    }

    #[test]
    fn over_inset_square_with_preserved_winding_warns_and_keeps_original_wall() {
        let ring = rect_ring(0., 0., 8., 8.);
        let flipped = offset_left(&ring, 5.).unwrap();
        assert!(gcode::signed_area(&ring) * gcode::signed_area(&flipped) > 0.0);
        assert!(!edges_follow(&ring, &flipped));
        let cancel = || false;
        let mut budget = CheckBudget::new(&cancel);
        assert!(matches!(
            first_layer_shift(&ring, false, 5., &mut budget).unwrap(),
            ShiftOutcome::Invalid
        ));

        let job = contour_job_with_loops(vec![ring]);
        let cfg = ContourConfig {
            spacing: 1.0,
            ..first_layer_contour_cfg(FirstLayer {
                elephant: 5.,
                target: 0,
                ..FirstLayer::default()
            })
        };
        let (paths, notes) = contour_paths(&job, cfg, &never).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(!notes[0].error);
        assert!(notes[0].text.contains("広がり補正"));
        let (min_x, max_x, min_y, max_y) = wall_bounds(&paths, 0);
        assert!((min_x - 0.).abs() < 1e-6, "{min_x}");
        assert!((max_x - 8.).abs() < 1e-6, "{max_x}");
        assert!((min_y - 0.).abs() < 1e-6, "{min_y}");
        assert!((max_y - 8.).abs() < 1e-6, "{max_y}");
    }

    #[test]
    fn self_intersecting_shift_is_rejected_and_original_wall_is_kept() {
        let notch = vec![
            [0., 0.],
            [10., 0.],
            [10., 10.],
            [6., 10.],
            [6., 1.],
            [4., 1.],
            [4., 10.],
            [0., 10.],
        ];
        let cancel = || false;
        let mut budget = CheckBudget::new(&cancel);
        let shifted = offset_left(&notch, 0.5).unwrap();
        assert!(edges_follow(&notch, &shifted));
        assert!(gcode::signed_area(&notch) * gcode::signed_area(&shifted) > 0.0);
        assert!(matches!(
            first_layer_shift(&notch, false, 0.5, &mut budget).unwrap(),
            ShiftOutcome::Invalid
        ));
        let job = contour_job_with_loops(vec![notch]);
        let cfg = ContourConfig {
            spacing: 1.0,
            ..first_layer_contour_cfg(FirstLayer {
                elephant: 0.5,
                target: 0,
                ..FirstLayer::default()
            })
        };
        let (paths, notes) = contour_paths(&job, cfg, &never).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(!notes[0].error);
        assert!(notes[0].text.contains("広がり補正"));
        let (min_x, max_x, min_y, max_y) = wall_bounds(&paths, 0);
        assert!((min_x - 0.).abs() < 1e-6, "{min_x}");
        assert!((max_x - 10.).abs() < 1e-6, "{max_x}");
        assert!((min_y - 0.).abs() < 1e-6, "{min_y}");
        assert!((max_y - 10.).abs() < 1e-6, "{max_y}");
    }

    #[test]
    fn nozzle_inset_loss_falls_back_to_original_wall_with_warning() {
        let job = contour_job_with_loops(vec![rect_ring(0., 0., 2.4, 2.4)]);
        let cfg = ContourConfig {
            spacing: 1.2,
            inset: true,
            ..first_layer_contour_cfg(FirstLayer {
                // The shifted ring stays above the 0.5 mm² cutoff; the inset wall then vanishes.
                elephant: 0.7,
                target: 0,
                ..FirstLayer::default()
            })
        };
        let (paths, notes) = contour_paths(&job, cfg, &never).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(!notes[0].error);
        assert!(notes[0].text.contains("壁が消える"));
        let (min_x, max_x, _, _) = wall_bounds(&paths, 0);
        assert!((min_x - 0.21).abs() < 1e-6, "{min_x}");
        assert!((max_x - 2.19).abs() < 1e-6, "{max_x}");
    }

    #[test]
    fn thin_wall_crossing_and_touch_revert_first_layer_with_warning() {
        let job = contour_job_with_loops(vec![
            rect_ring(0., 0., 30., 30.),
            rect_ring(5., 5., 25., 25.),
        ]);
        let plain_cfg = ContourConfig {
            spacing: 10.0,
            ..first_layer_contour_cfg(FirstLayer::default())
        };
        let plain = contour_paths(&job, plain_cfg, &never).unwrap().0;
        for first in [
            FirstLayer {
                elephant: 3.,
                target: 2,
                ..FirstLayer::default()
            },
            FirstLayer {
                elephant: 2.5,
                target: 2,
                ..FirstLayer::default()
            },
            FirstLayer {
                elephant: 5.,
                target: 0,
                ..FirstLayer::default()
            },
            FirstLayer {
                elephant: 5.,
                target: 1,
                ..FirstLayer::default()
            },
        ] {
            let cfg = ContourConfig {
                spacing: 10.0,
                ..first_layer_contour_cfg(first)
            };
            let (paths, notes) = contour_paths(&job, cfg, &never).unwrap();
            assert_eq!(notes.len(), 1, "{first:?}");
            assert!(!notes[0].error);
            assert!(notes[0].text.contains("広がり補正"), "{}", notes[0].text);
            assert!(notes[0].text.contains("取り消し"), "{}", notes[0].text);
            assert_eq!(paths, plain, "{first:?}");
        }
    }

    #[test]
    fn nesting_change_reverts_first_layer_even_without_boundary_crossing() {
        let job = contour_job_with_loops(vec![
            rect_ring(0., 0., 12., 12.),
            rect_ring(2., 2., 10., 10.),
        ]);
        let plain_cfg = ContourConfig {
            spacing: 4.0,
            ..first_layer_contour_cfg(FirstLayer::default())
        };
        let plain = contour_paths(&job, plain_cfg, &never).unwrap().0;
        let cfg = ContourConfig {
            spacing: 4.0,
            ..first_layer_contour_cfg(FirstLayer {
                elephant: 3.,
                target: 2,
                ..FirstLayer::default()
            })
        };
        let (paths, notes) = contour_paths(&job, cfg, &never).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(!notes[0].error);
        assert!(notes[0].text.contains("位置関係"));
        assert!(notes[0].text.contains("取り消し"));
        assert_eq!(paths, plain);
    }

    #[test]
    fn nearby_holes_touch_and_cross_revert_first_layer_with_warning() {
        let job = contour_job_with_loops(vec![
            rect_ring(0., 0., 50., 50.),
            rect_ring(6., 10., 18., 22.),
            rect_ring(26., 10., 38., 22.),
        ]);
        let plain_cfg = ContourConfig {
            spacing: 6.0,
            ..first_layer_contour_cfg(FirstLayer::default())
        };
        let plain = contour_paths(&job, plain_cfg, &never).unwrap().0;
        for elephant in [4.0, 4.5] {
            let cfg = ContourConfig {
                spacing: 6.0,
                ..first_layer_contour_cfg(FirstLayer {
                    elephant,
                    target: 1,
                    ..FirstLayer::default()
                })
            };
            let (paths, notes) = contour_paths(&job, cfg, &never).unwrap();
            assert_eq!(notes.len(), 1, "elephant {elephant}");
            assert!(!notes[0].error);
            assert!(notes[0].text.contains("広がり補正"));
            assert!(notes[0].text.contains("取り消し"));
            assert_eq!(paths, plain, "elephant {elephant}");
        }
    }

    #[test]
    fn normal_hollow_shape_corrects_without_warnings_and_keeps_valid_near_wall() {
        let job = hollow_contour_job();
        let cfg = ContourConfig {
            spacing: 5.0,
            ..first_layer_contour_cfg(FirstLayer {
                elephant: 0.2,
                target: 2,
                ..FirstLayer::default()
            })
        };
        let (paths, notes) = contour_paths(&job, cfg, &never).unwrap();
        assert!(notes.is_empty());
        let mut layer0_max_x: Vec<f64> = paths
            .iter()
            .filter(|p| p.layer == 0 && p.kind == PathKind::Outer)
            .map(|p| p.pts.iter().map(|q| q[0]).fold(f64::MIN, f64::max))
            .collect();
        layer0_max_x.sort_by(f64::total_cmp);
        assert_eq!(layer0_max_x.len(), 2);
        assert!((layer0_max_x[0] - 15.2).abs() < 1e-6, "{layer0_max_x:?}");
        assert!((layer0_max_x[1] - 19.8).abs() < 1e-6, "{layer0_max_x:?}");
        assert!((outer_max_x(&paths, 1) - 20.0).abs() < 1e-6);

        let near = ContourConfig {
            spacing: 5.0,
            ..first_layer_contour_cfg(FirstLayer {
                elephant: 2.4,
                target: 2,
                ..FirstLayer::default()
            })
        };
        let (near_paths, near_notes) = contour_paths(&job, near, &never).unwrap();
        assert!(near_notes.is_empty());
        let mut near_max_x: Vec<f64> = near_paths
            .iter()
            .filter(|p| p.layer == 0 && p.kind == PathKind::Outer)
            .map(|p| p.pts.iter().map(|q| q[0]).fold(f64::MIN, f64::max))
            .collect();
        near_max_x.sort_by(f64::total_cmp);
        assert_eq!(near_max_x.len(), 2);
        assert!((near_max_x[0] - 17.4).abs() < 1e-6, "{near_max_x:?}");
        assert!((near_max_x[1] - 17.6).abs() < 1e-6, "{near_max_x:?}");
    }

    #[test]
    fn zero_elephant_setting_adds_no_first_layer_checks() {
        let job = contour_job_with_loops(vec![rect_ring(0., 0., 20., 20.)]);
        let calls = std::cell::Cell::new(0usize);
        let cancel = || {
            calls.set(calls.get() + 1);
            false
        };
        let cfg = first_layer_contour_cfg(FirstLayer::default());
        let (paths, notes) = contour_paths(&job, cfg, &cancel).unwrap();
        assert!(!paths.is_empty());
        assert!(notes.is_empty());
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn first_layer_validation_honors_cancellation() {
        let job = contour_job_with_loops(vec![rect_ring(0., 0., 20., 20.)]);
        let calls = std::cell::Cell::new(0usize);
        let cancel = || {
            calls.set(calls.get() + 1);
            calls.get() >= 2
        };
        let cfg = first_layer_contour_cfg(FirstLayer {
            elephant: 0.1,
            target: 0,
            ..FirstLayer::default()
        });
        let error = contour_paths(&job, cfg, &cancel).unwrap_err();
        assert!(error.contains("計算を停止しました"), "{error}");
        assert!(calls.get() >= 2);
    }

    #[test]
    fn first_layer_check_budget_exhaustion_reverts_with_warning() {
        let cancel = || false;
        let mut limited = CheckBudget::with_limit(1, &cancel);
        assert!(matches!(
            first_layer_shift(&rect_ring(0., 0., 20., 20.), false, 0.1, &mut limited).unwrap(),
            ShiftOutcome::Unproven
        ));

        let job = contour_job_with_loops(vec![rect_ring(0., 0., 150., 150.)]);
        let cfg = ContourConfig {
            spacing: 0.2,
            ..first_layer_contour_cfg(FirstLayer {
                elephant: 0.1,
                target: 0,
                ..FirstLayer::default()
            })
        };
        let (paths, notes) = contour_paths(&job, cfg, &never).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(!notes[0].error);
        assert!(notes[0].text.contains("計算量上限"), "{}", notes[0].text);
        assert!(notes[0].text.contains("取り消し"), "{}", notes[0].text);
        let (min_x, max_x, _, _) = wall_bounds(&paths, 0);
        assert!((min_x - 0.).abs() < 1e-6, "{min_x}");
        assert!((max_x - 150.).abs() < 1e-6, "{max_x}");
    }

    #[test]
    fn wall_validation_reverts_nozzle_crossing_with_two_walls_and_inset() {
        let job = hollow_contour_job();
        let base_cfg = ContourConfig {
            walls: 2,
            inset: true,
            spacing: 5.0,
            ..first_layer_contour_cfg(FirstLayer::default())
        };
        let baseline = contour_paths(&job, base_cfg, &never).unwrap().0;
        assert_eq!(layer_wall_count(&baseline, 0), 4);
        let cfg = ContourConfig {
            first: FirstLayer {
                elephant: 2.4,
                target: 2,
                ..FirstLayer::default()
            },
            ..base_cfg
        };
        let (paths, notes) = contour_paths(&job, cfg, &never).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(!notes[0].error);
        assert!(notes[0].text.contains("壁"), "{}", notes[0].text);
        assert!(notes[0].text.contains("広がり補正"), "{}", notes[0].text);
        assert!(notes[0].text.contains("取り消し"), "{}", notes[0].text);
        assert_eq!(paths, baseline);
    }

    #[test]
    fn wall_validation_rollback_preserves_nonzero_infill() {
        let job = hollow_contour_job();
        let base_cfg = ContourConfig {
            walls: 2,
            inset: true,
            spacing: 5.0,
            bottom: 1,
            bottom_density: 100.,
            ..first_layer_contour_cfg(FirstLayer::default())
        };
        let baseline = contour_paths(&job, base_cfg, &never).unwrap().0;
        let baseline_infill = baseline
            .iter()
            .filter(|path| path.layer == 0 && path.kind == PathKind::Infill)
            .count();
        assert!(baseline_infill > 0, "fixture must generate real infill");
        let cfg = ContourConfig {
            first: FirstLayer {
                elephant: 2.4,
                target: 2,
                ..FirstLayer::default()
            },
            ..base_cfg
        };
        let (paths, notes) = contour_paths(&job, cfg, &never).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(!notes[0].error);
        assert!(notes[0].text.contains("壁"), "{}", notes[0].text);
        assert!(notes[0].text.contains("取り消し"), "{}", notes[0].text);
        assert_eq!(paths, baseline);
        let infill = paths
            .iter()
            .filter(|path| path.layer == 0 && path.kind == PathKind::Infill)
            .count();
        assert_eq!(infill, baseline_infill);
        assert!(infill > 0);
    }

    #[test]
    fn wall_validation_reverts_new_wall_crossing_and_keeps_baseline() {
        let job = contour_job_with_loops(vec![
            rect_ring(0., 0., 20., 20.),
            rect_ring(5., 4., 15., 14.),
        ]);
        let base_cfg = ContourConfig {
            spacing: 5.0,
            inset: true,
            ..first_layer_contour_cfg(FirstLayer::default())
        };
        let baseline = contour_paths(&job, base_cfg, &never).unwrap().0;
        let cfg = ContourConfig {
            first: FirstLayer {
                elephant: 1.8,
                target: 2,
                ..FirstLayer::default()
            },
            ..base_cfg
        };
        let (paths, notes) = contour_paths(&job, cfg, &never).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(!notes[0].error);
        assert!(notes[0].text.contains("交差"), "{}", notes[0].text);
        assert!(notes[0].text.contains("取り消し"), "{}", notes[0].text);
        assert_eq!(paths, baseline);
    }

    #[test]
    fn wall_validation_reverts_new_self_intersection_and_keeps_baseline() {
        let notch = vec![
            [0., 0.],
            [10., 0.],
            [10., 10.],
            [6., 10.],
            [6., 1.],
            [4., 1.],
            [4., 10.],
            [0., 10.],
        ];
        let job = contour_job_with_loops(vec![notch]);
        let base_cfg = ContourConfig {
            spacing: 1.0,
            walls: 2,
            inset: false,
            ..first_layer_contour_cfg(FirstLayer::default())
        };
        let baseline = contour_paths(&job, base_cfg, &never).unwrap().0;
        assert_eq!(layer_wall_count(&baseline, 0), 2);
        let cfg = ContourConfig {
            first: FirstLayer {
                elephant: 0.1,
                target: 0,
                ..FirstLayer::default()
            },
            ..base_cfg
        };
        let (paths, notes) = contour_paths(&job, cfg, &never).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(!notes[0].error);
        assert!(notes[0].text.contains("自己交差"), "{}", notes[0].text);
        assert!(notes[0].text.contains("取り消し"), "{}", notes[0].text);
        assert_eq!(paths, baseline);
    }

    #[test]
    fn wall_validation_reverts_lost_inner_wall_and_keeps_baseline() {
        let job = contour_job_with_loops(vec![rect_ring(0., 0., 3., 3.)]);
        let base_cfg = ContourConfig {
            spacing: 1.0,
            walls: 2,
            inset: false,
            ..first_layer_contour_cfg(FirstLayer::default())
        };
        let baseline = contour_paths(&job, base_cfg, &never).unwrap().0;
        assert_eq!(layer_wall_count(&baseline, 0), 2);
        let cfg = ContourConfig {
            first: FirstLayer {
                elephant: 0.8,
                target: 0,
                ..FirstLayer::default()
            },
            ..base_cfg
        };
        let (paths, notes) = contour_paths(&job, cfg, &never).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(!notes[0].error);
        assert!(notes[0].text.contains("欠落"), "{}", notes[0].text);
        assert!(notes[0].text.contains("取り消し"), "{}", notes[0].text);
        assert_eq!(paths, baseline);
    }

    #[test]
    fn wall_validation_rollback_rebuilds_brim_and_skirt_footprint() {
        let job = contour_job_with_loops(vec![
            rect_ring(70., 70., 90., 90.),
            rect_ring(75., 74., 85., 84.),
        ]);
        let base_first = FirstLayer {
            brim_width: 1.0,
            brim_gap: 0.5,
            skirt_gap: 1.5,
            ..FirstLayer::default()
        };
        let base_cfg = ContourConfig {
            spacing: 5.0,
            inset: true,
            ..first_layer_contour_cfg(base_first)
        };
        let baseline = contour_paths(&job, base_cfg, &never).unwrap().0;
        assert!(layer_wall_count(&baseline, 0) > 2);
        let cfg = ContourConfig {
            first: FirstLayer {
                elephant: 1.8,
                target: 2,
                ..base_first
            },
            ..base_cfg
        };
        let (paths, notes) = contour_paths(&job, cfg, &never).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(!notes[0].error);
        assert!(notes[0].text.contains("壁"), "{}", notes[0].text);
        assert!(notes[0].text.contains("取り消し"), "{}", notes[0].text);
        assert_eq!(paths, baseline);
    }

    #[test]
    fn wall_validation_rollback_preserves_island_brim_and_skirt_footprint() {
        let job = contour_job_with_loops(vec![
            rect_ring(70., 70., 90., 90.),
            rect_ring(75., 74., 85., 84.),
            rect_ring(77., 77., 83., 83.),
        ]);
        let base_first = FirstLayer {
            brim_width: 1.0,
            brim_gap: 0.5,
            skirt_gap: 1.5,
            ..FirstLayer::default()
        };
        let base_cfg = ContourConfig {
            spacing: 5.0,
            inset: true,
            ..first_layer_contour_cfg(base_first)
        };
        let baseline = contour_paths(&job, base_cfg, &never).unwrap().0;
        let w = job.profile.width;
        let lines = (base_first.brim_width / w).ceil();
        assert_eq!(layer_wall_count(&baseline, 0), 3 + 2 * (lines as usize + 1));
        let island_skirt_x =
            83.0 + base_first.brim_gap + lines * w + base_first.skirt_gap + 0.5 * w;
        let has_island_skirt = |paths: &[PathSeg]| {
            paths.iter().any(|path| {
                path.layer == 0
                    && path.closed
                    && (path.pts.iter().map(|p| p[0]).fold(f64::MIN, f64::max) - island_skirt_x)
                        .abs()
                        < 1e-6
            })
        };
        assert!(has_island_skirt(&baseline));
        let cfg = ContourConfig {
            first: FirstLayer {
                elephant: 1.8,
                target: 2,
                ..base_first
            },
            ..base_cfg
        };
        let (paths, notes) = contour_paths(&job, cfg, &never).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(!notes[0].error);
        assert!(notes[0].text.contains("壁"), "{}", notes[0].text);
        assert!(notes[0].text.contains("取り消し"), "{}", notes[0].text);
        assert!(has_island_skirt(&paths));
        assert_eq!(paths, baseline);
    }

    #[test]
    fn hole_expands_past_outer_and_reverts_to_baseline_with_warning() {
        let job = contour_job_with_loops(vec![
            rect_ring(0., 0., 20., 20.),
            rect_ring(5., 5., 15., 15.),
        ]);
        // The inward shift must stay well inside the sample spacing: a mitred corner
        // moves by the full shift, so a finer spacing makes it overtake its neighbour,
        // reverse an edge and reject that contour before the ring relationship is
        // checked. Here only the relationship (the hole overtaking the outer loop)
        // may fail, so the spacing is larger than the 3.0 mm shift.
        let base_cfg = ContourConfig {
            spacing: 5.0,
            inset: true,
            ..first_layer_contour_cfg(FirstLayer::default())
        };
        let baseline = contour_paths(&job, base_cfg, &never).unwrap().0;
        let cfg = ContourConfig {
            first: FirstLayer {
                elephant: 3.0,
                target: 2,
                ..FirstLayer::default()
            },
            ..base_cfg
        };
        let (paths, notes) = contour_paths(&job, cfg, &never).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(!notes[0].error);
        assert!(notes[0].text.contains("位置関係"), "{}", notes[0].text);
        assert!(notes[0].text.contains("取り消し"), "{}", notes[0].text);
        assert_eq!(paths, baseline);
    }

    #[test]
    fn elephant_wider_than_the_sample_spacing_rejects_only_the_inward_shift() {
        // An inward shift larger than the sample spacing makes each mitred corner
        // overtake its neighbour and reverse its edge, so that contour is emitted
        // uncorrected while the outward hole shift still applies.
        let job = contour_job_with_loops(vec![
            rect_ring(0., 0., 20., 20.),
            rect_ring(5., 5., 15., 15.),
        ]);
        let w = job.profile.width;
        let base_cfg = ContourConfig {
            spacing: 1.0,
            inset: true,
            ..first_layer_contour_cfg(FirstLayer::default())
        };
        let baseline = contour_paths(&job, base_cfg, &never).unwrap().0;
        let cfg = ContourConfig {
            first: FirstLayer {
                elephant: 3.0,
                target: 2,
                ..FirstLayer::default()
            },
            ..base_cfg
        };
        let (paths, notes) = contour_paths(&job, cfg, &never).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(!notes[0].error);
        assert!(notes[0].text.contains("広がり補正"), "{}", notes[0].text);
        assert!(notes[0].text.contains("補正せず"), "{}", notes[0].text);
        // The outer contour keeps the baseline wall position.
        assert!((wall_bounds(&paths, 0).0 - wall_bounds(&baseline, 0).0).abs() < 1e-9);
        // The hole, shifted outward by the whole elephant foot, keeps its correction.
        let hole_wall_top = |paths: &[PathSeg]| {
            paths
                .iter()
                .filter(|p| {
                    p.layer == 0
                        && p.kind != PathKind::Infill
                        && p.pts.iter().all(|q| q[0] < 19.0 && q[1] < 19.0)
                })
                .map(|p| p.pts.iter().map(|q| q[1]).fold(f64::MIN, f64::max))
                .fold(f64::NEG_INFINITY, f64::max)
        };
        let expected = 15.0 + 3.0 + 0.5 * w;
        assert!((hole_wall_top(&paths) - expected).abs() < 1e-6);
        assert!(hole_wall_top(&baseline) < expected - 1.0);
    }

    #[test]
    fn dumbbell_self_overlap_shift_reverts_to_baseline_with_warning() {
        let dumbbell = vec![
            [0., 0.],
            [10., 0.],
            [10., 4.5],
            [20., 4.5],
            [20., 0.],
            [30., 0.],
            [30., 10.],
            [20., 10.],
            [20., 5.5],
            [10., 5.5],
            [10., 10.],
            [0., 10.],
        ];
        let job = contour_job_with_loops(vec![dumbbell]);
        let base_cfg = ContourConfig {
            spacing: 0.5,
            ..first_layer_contour_cfg(FirstLayer::default())
        };
        let baseline = contour_paths(&job, base_cfg, &never).unwrap().0;
        let cfg = ContourConfig {
            first: FirstLayer {
                elephant: 0.6,
                target: 0,
                ..FirstLayer::default()
            },
            ..base_cfg
        };
        let (paths, notes) = contour_paths(&job, cfg, &never).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(!notes[0].error);
        assert!(notes[0].text.contains("広がり補正"), "{}", notes[0].text);
        assert!(
            notes[0].text.contains("補正せず") || notes[0].text.contains("取り消し"),
            "{}",
            notes[0].text
        );
        assert_eq!(paths, baseline);
    }

    #[test]
    fn first_layer_shift_cancel_after_budget_exhaustion_is_err() {
        let calls = std::cell::Cell::new(0usize);
        let cancel = || {
            calls.set(calls.get() + 1);
            calls.get() >= 2
        };
        let mut budget = CheckBudget::with_limit(1, &cancel);
        let error = match first_layer_shift(&rect_ring(0., 0., 10., 10.), false, 0.1, &mut budget) {
            Err(error) => error,
            Ok(_) => panic!("budget exhaustion must not hide a stop"),
        };
        assert!(error.contains("計算を停止しました"), "{error}");
        assert!(calls.get() >= 2);
    }

    #[test]
    fn first_layer_wall_validation_is_bounded_and_cancellable() {
        let wall = Wall {
            rank: 0,
            order_key: 0,
            loop_index: 0,
            wall_index: 0,
            kind: PathKind::Outer,
            ring: rect_ring(0., 0., 10., 10.),
        };
        let cancel = || false;
        let mut normal = CheckBudget::new(&cancel);
        assert_eq!(
            validate_first_layer_walls(
                std::slice::from_ref(&wall),
                std::slice::from_ref(&wall),
                &mut normal,
            )
            .unwrap(),
            CheckOutcome::Safe
        );
        let mut limited = CheckBudget::with_limit(0, &cancel);
        assert_eq!(
            validate_first_layer_walls(
                std::slice::from_ref(&wall),
                std::slice::from_ref(&wall),
                &mut limited,
            )
            .unwrap(),
            CheckOutcome::Unproven
        );
        let calls = std::cell::Cell::new(0usize);
        let stop = || {
            calls.set(calls.get() + 1);
            calls.get() >= 1
        };
        let mut cancelled_budget = CheckBudget::new(&stop);
        let error = validate_first_layer_walls(
            std::slice::from_ref(&wall),
            std::slice::from_ref(&wall),
            &mut cancelled_budget,
        )
        .unwrap_err();
        assert!(error.contains("計算を停止しました"), "{error}");
    }

    #[test]
    fn transform_node_spec_ranges_match_validation_constants() {
        let bounds = |kind: K, key: &str| {
            let input = spec(kind)
                .inputs
                .iter()
                .find(|input| input.key == key)
                .unwrap_or_else(|| panic!("missing {kind:?}.{key}"));
            (input.min, input.max)
        };
        assert_eq!(bounds(K::GcodeSplit, "max_len"), SPLIT_MAX_LEN_RANGE);
        assert_eq!(bounds(K::GcodeSplit, "corner_deg"), SPLIT_CORNER_RANGE_DEG);
        assert_eq!(
            bounds(K::GcodeNonplanar, "mode"),
            (0.0, f64::from(NONPLANAR_MODE_MAX))
        );
        assert_eq!(
            bounds(K::GcodeNonplanar, "amplitude"),
            NONPLANAR_AMPLITUDE_RANGE_MM
        );
        assert_eq!(
            bounds(K::GcodeNonplanar, "wavelength"),
            NONPLANAR_WAVELENGTH_RANGE_MM
        );
        assert_eq!(
            bounds(K::GcodeNonplanar, "phase"),
            NONPLANAR_PHASE_RANGE_DEG
        );
        assert_eq!(
            bounds(K::GcodeNonplanar, "start_layer"),
            (0.0, f64::from(NONPLANAR_LAYER_MAX))
        );
        assert_eq!(
            bounds(K::GcodeNonplanar, "fade_layers"),
            (1.0, f64::from(NONPLANAR_LAYER_MAX))
        );
        assert_eq!(
            bounds(K::GcodeTexture, "mode"),
            (0.0, f64::from(TEXTURE_MODE_MAX))
        );
        assert_eq!(
            bounds(K::GcodeTexture, "amplitude"),
            TEXTURE_AMPLITUDE_RANGE_MM
        );
        assert_eq!(
            bounds(K::GcodeTexture, "wavelength"),
            TEXTURE_WAVELENGTH_RANGE_MM
        );
        assert_eq!(
            bounds(K::GcodeTexture, "z_wavelength"),
            TEXTURE_Z_WAVELENGTH_RANGE_MM
        );
        assert_eq!(bounds(K::GcodeTexture, "twist"), TEXTURE_TWIST_RANGE_DEG);
    }

    #[test]
    fn mode_labels_follow_the_mode_maxima() {
        for (kind, max) in [
            (K::GcodeNonplanar, NONPLANAR_MODE_MAX),
            (K::GcodeTexture, TEXTURE_MODE_MAX),
        ] {
            let input = spec(kind)
                .inputs
                .iter()
                .find(|input| input.key == "mode")
                .unwrap_or_else(|| panic!("missing {kind:?}.mode"));
            assert_eq!(input.label, mode_label(max));
            assert_eq!(input.max, f64::from(max));
            assert!(
                input.label.contains(&format!("0〜{max}")),
                "{kind:?}: {}",
                input.label
            );
        }
    }

    #[test]
    fn transform_nodes_reject_out_of_range_parameters_and_accept_boundaries() {
        // `apply` is called directly here: through a graph, `node_inputs` already
        // refuses numeric values outside the spec ranges (checked against the
        // validation constants above) before the node runs. Non-finite values are
        // refused by `Value::number()`, and direct job tests cover them as well.
        let printer = Printer::from_preset(Preset::BambuA1MiniCorner);
        let mut source = GcodeJob::new(printer);
        let mesh = cube_mesh(20.0);
        let tree = Tree::single(Value::Mesh(Arc::new(mesh.clone())));
        let (slices, _) = slice_mesh(&tree, &mesh, &source, 10.0, true, &never).unwrap();
        source.slices = slices;
        source.profile.layer_h = 10.0;
        let contour_values = [
            1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
        ];
        let base = apply_node(K::GcodeContour, &source, &contour_values).unwrap();
        assert!(!base.paths.is_empty());

        type Case = (K, Vec<f64>, Vec<&'static str>);
        // Values are [max_len, corner_deg] for split, [mode, amplitude,
        // wavelength, phase, start_layer, fade_layers] for nonplanar and [mode,
        // amplitude, wavelength, z_wavelength, twist] for texture.
        let split = |max_len: f64, corner_deg: f64| vec![max_len, corner_deg];
        let nonplanar =
            |mode: f64, amplitude: f64, wavelength: f64, phase: f64, start: f64, fade: f64| {
                vec![mode, amplitude, wavelength, phase, start, fade]
            };
        let texture =
            |mode: f64, amplitude: f64, wavelength: f64, z_wavelength: f64, twist: f64| {
                vec![mode, amplitude, wavelength, z_wavelength, twist]
            };
        let cases: Vec<Case> = vec![
            (K::GcodeSplit, split(0.5, 0.0), vec!["最大長", "1〜1000"]),
            (K::GcodeSplit, split(1001.0, 0.0), vec!["最大長", "1〜1000"]),
            (
                K::GcodeSplit,
                split(50.0, -1.0),
                vec!["角で分ける角度", "0〜179"],
            ),
            (
                K::GcodeSplit,
                split(50.0, 180.0),
                vec!["角で分ける角度", "0〜179"],
            ),
            (
                K::GcodeNonplanar,
                nonplanar(4.0, 2.0, 30.0, 0.0, 3.0, 5.0),
                vec!["モード", "0〜3"],
            ),
            (
                K::GcodeNonplanar,
                nonplanar(-1.0, 2.0, 30.0, 0.0, 3.0, 5.0),
                vec!["モード", "0〜3"],
            ),
            (
                K::GcodeNonplanar,
                nonplanar(0.0, -20.1, 30.0, 0.0, 3.0, 5.0),
                vec!["振幅", "-20〜20"],
            ),
            (
                K::GcodeNonplanar,
                nonplanar(0.0, 20.5, 30.0, 0.0, 3.0, 5.0),
                vec!["振幅", "-20〜20"],
            ),
            (
                K::GcodeNonplanar,
                nonplanar(0.0, 2.0, 0.5, 0.0, 3.0, 5.0),
                vec!["波長", "1〜1000"],
            ),
            (
                K::GcodeNonplanar,
                nonplanar(0.0, 2.0, 1000.5, 0.0, 3.0, 5.0),
                vec!["波長", "1〜1000"],
            ),
            (
                K::GcodeNonplanar,
                nonplanar(0.0, 2.0, 30.0, 360.5, 3.0, 5.0),
                vec!["位相", "-360〜360"],
            ),
            (
                K::GcodeNonplanar,
                nonplanar(0.0, 2.0, 30.0, 0.0, 3001.0, 5.0),
                vec!["開始する層", "0〜3000"],
            ),
            (
                K::GcodeNonplanar,
                nonplanar(0.0, 2.0, 30.0, 0.0, 3.0, 0.0),
                vec!["フェード層数", "1〜3000"],
            ),
            (
                K::GcodeTexture,
                texture(3.0, 0.6, 12.0, 0.0, 0.0),
                vec!["モード", "0〜2"],
            ),
            (
                K::GcodeTexture,
                texture(0.0, -0.1, 12.0, 0.0, 0.0),
                vec!["振幅", "0〜20"],
            ),
            (
                K::GcodeTexture,
                texture(0.0, 20.5, 12.0, 0.0, 0.0),
                vec!["振幅", "0〜20"],
            ),
            (
                K::GcodeTexture,
                texture(0.0, 0.6, 0.5, 0.0, 0.0),
                vec!["波長", "1〜200"],
            ),
            (
                K::GcodeTexture,
                texture(0.0, 0.6, 200.5, 0.0, 0.0),
                vec!["波長", "1〜200"],
            ),
            (
                K::GcodeTexture,
                texture(0.0, 0.6, 12.0, -1.0, 0.0),
                vec!["縦の波長", "0〜500"],
            ),
            (
                K::GcodeTexture,
                texture(0.0, 0.6, 12.0, 500.5, 0.0),
                vec!["縦の波長", "0〜500"],
            ),
            (
                K::GcodeTexture,
                texture(0.0, 0.6, 12.0, 0.0, 361.0),
                vec!["ねじり", "-360〜360"],
            ),
            (
                K::GcodeTexture,
                texture(0.0, 0.6, 12.0, 0.0, -361.0),
                vec!["ねじり", "-360〜360"],
            ),
        ];
        for (kind, values, needles) in cases {
            let err = match apply_node(kind, &base, &values) {
                Ok(_) => panic!("expected an error for {kind:?} {values:?}"),
                Err(err) => err,
            };
            for needle in needles {
                assert!(err.contains(needle), "{kind:?} {values:?}: {err}");
            }
        }
        let (mut g, id) = graph_with_job_node(K::GcodeSplit);
        set_params(&mut g, id, &[("max_len", 1000.0), ("corner_deg", 179.0)]);
        assert!(eval(&g, id).is_ok());
        let (mut g, id) = graph_with_job_node(K::GcodeNonplanar);
        set_params(
            &mut g,
            id,
            &[
                ("mode", 3.0),
                ("amplitude", 20.0),
                ("wavelength", 1000.0),
                ("phase", -360.0),
                ("start_layer", 0.0),
                ("fade_layers", 3000.0),
            ],
        );
        assert!(eval(&g, id).is_ok());
        // Negative amplitudes stay valid: they invert the wave, and mode 3
        // cannot be reproduced by a phase shift. Both the lower boundary and a
        // small negative value pass the node input range check.
        for amplitude in [-20.0, -0.1] {
            set_params(&mut g, id, &[("amplitude", amplitude)]);
            assert!(eval(&g, id).is_ok(), "{amplitude}");
        }
        let (mut g, id) = graph_with_job_node(K::GcodeTexture);
        set_params(
            &mut g,
            id,
            &[
                ("mode", 2.0),
                ("amplitude", 20.0),
                ("wavelength", 200.0),
                ("z_wavelength", 500.0),
                ("twist", 360.0),
            ],
        );
        assert!(eval(&g, id).is_ok());
    }

    #[test]
    fn tiny_section_loops_are_warned_and_large_loops_are_kept() {
        // The helper keeps loops at exactly 1.0 mm² and drops smaller ones.
        let ring = |side: f64| vec![[0.0, 0.0], [side, 0.0], [side, side], [0.0, side]];
        let (kept, dropped) = gcode::filter_tiny_loops(vec![ring(0.9), ring(1.0), ring(1.1)]);
        assert_eq!((kept.len(), dropped), (2, 1));

        let job = GcodeJob::new(Printer::from_preset(Preset::BambuA1MiniCorner));

        // Only a loop below 1 mm²: the error explains the minimum area.
        let tiny = cube_mesh(0.8);
        let tiny_tree = Tree::single(Value::Mesh(Arc::new(tiny.clone())));
        let err = slice_mesh(&tiny_tree, &tiny, &job, 0.5, false, &never).unwrap_err();
        assert!(err.contains("断面が得られません"), "{err}");
        assert!(err.contains("最小面積 1.0 mm²"), "{err}");
        assert!(err.contains("1 個"), "{err}");

        // Just below and at the 1.0 mm² boundary (no bed offset, so area is exact).
        let below = cube_mesh(0.9999);
        let below_tree = Tree::single(Value::Mesh(Arc::new(below.clone())));
        let err = slice_mesh(&below_tree, &below, &job, 0.5, false, &never).unwrap_err();
        assert!(err.contains("最小面積 1.0 mm²"), "{err}");
        let at = cube_mesh(1.0);
        let at_tree = Tree::single(Value::Mesh(Arc::new(at.clone())));
        let (slices, notes) = slice_mesh(&at_tree, &at, &job, 0.5, false, &never).unwrap();
        assert_eq!(slices.len(), 2);
        assert!(slices.iter().all(|s| s.loops.len() == 1));
        assert!(
            slices
                .iter()
                .flat_map(|s| s.loops.iter())
                .all(|l| (gcode::signed_area(l).abs() - 1.0).abs() < 1e-9)
        );
        assert!(notes.is_empty());
        let above = cube_mesh(1.001);
        let above_tree = Tree::single(Value::Mesh(Arc::new(above.clone())));
        let (slices, notes) = slice_mesh(&above_tree, &above, &job, 0.5, false, &never).unwrap();
        assert_eq!(slices.len(), 2);
        assert!(notes.is_empty());

        // Mixed: a 20 mm square plus a 0.8 mm square. Only the tiny loop is dropped,
        // the large loop is untouched, and a non-fatal note explains the drop.
        let mixed = combined_boxes(20.0, 0.8, 2.0);
        let tree = Tree::single(Value::Mesh(Arc::new(mixed.clone())));
        assert!(
            crate::persistence::mesh_stats(std::slice::from_ref(&tree))
                .unwrap()
                .is_closed()
        );
        let (slices, notes) = slice_mesh(&tree, &mixed, &job, 1.0, false, &never).unwrap();
        assert_eq!(slices.len(), 2);
        for slice in &slices {
            assert_eq!(slice.loops.len(), 1);
            let area = gcode::signed_area(&slice.loops[0]).abs();
            assert!((area - 400.0).abs() < 1e-6, "{area}");
        }
        assert_eq!(notes.len(), 1);
        assert!(!notes[0].error);
        assert!(
            notes[0].text.contains("最小面積 1.0 mm²"),
            "{}",
            notes[0].text
        );
        assert!(notes[0].text.contains("2 個（2 層）"), "{}", notes[0].text);

        // The warning survives the slice → contour / spiral → safety chain.
        let inputs = [
            tree.clone(),
            Tree::single(Value::Gcode(Arc::new(job.clone()))),
            Tree::single(Value::Number(1.0)),
            Tree::single(Value::Number(0.0)),
        ];
        let sliced_tree = slice(&inputs, &never).unwrap();
        let Some(Value::Gcode(sliced)) = sliced_tree.branches.values().flatten().next() else {
            panic!("no job");
        };
        let sliced = (**sliced).clone();
        assert!(
            sliced
                .notes
                .iter()
                .any(|n| n.text.starts_with(TINY_LOOP_NOTE_PREFIX))
        );
        let contour_values = [
            2.0, 0.0, 2.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 100.0, 0.0, 0.0, 0.0, 0.0, 0.0,
        ];
        let contoured = apply_node(K::GcodeContour, &sliced, &contour_values).unwrap();
        assert!(
            contoured
                .notes
                .iter()
                .any(|n| n.text.starts_with(TINY_LOOP_NOTE_PREFIX)),
            "{:?}",
            contoured.notes
        );
        let spiraled = apply_node(K::GcodeSpiral, &sliced, &[1.0, 1.0, 1.0]).unwrap();
        assert!(
            spiraled
                .notes
                .iter()
                .any(|n| n.text.starts_with(TINY_LOOP_NOTE_PREFIX)),
            "{:?}",
            spiraled.notes
        );
        let checked = apply_node(K::GcodeSafety, &contoured, &[0.0]).unwrap();
        assert!(
            checked
                .notes
                .iter()
                .any(|n| n.text.starts_with(TINY_LOOP_NOTE_PREFIX)),
            "{:?}",
            checked.notes
        );
    }

    #[test]
    fn join_keeps_the_tiny_loop_warning_without_duplicates_or_other_notes() {
        // Slice a 20 mm box plus a 0.8 mm box: the tiny loop is dropped and 輪切り
        // leaves one non-fatal warning.
        let job = GcodeJob::new(Printer::from_preset(Preset::BambuA1MiniCorner));
        let mixed = combined_boxes(20.0, 0.8, 2.0);
        let tree = Tree::single(Value::Mesh(Arc::new(mixed.clone())));
        let inputs = [
            tree,
            Tree::single(Value::Gcode(Arc::new(job))),
            Tree::single(Value::Number(1.0)),
            Tree::single(Value::Number(0.0)),
        ];
        let sliced_tree = slice(&inputs, &never).unwrap();
        let Some(Value::Gcode(sliced)) = sliced_tree.branches.values().flatten().next() else {
            panic!("no sliced job");
        };
        let mut sliced = (**sliced).clone();
        let warning = sliced
            .notes
            .iter()
            .find(|note| is_tiny_loop_note(note))
            .expect("the slice should warn about the tiny loop")
            .clone();
        assert!(!warning.error);
        assert!(
            warning.text.contains("最小面積 1.0 mm²"),
            "{}",
            warning.text
        );
        // An unrelated non-fatal note must not be carried through join.
        sliced.notes.push(Issue {
            error: false,
            text: "関係のない注意".into(),
        });
        let a = Tree::single(Value::Gcode(Arc::new(sliced)));

        // The same job on both inputs still yields exactly one warning.
        let joined = join(&[a.clone(), a]).unwrap();
        let Some(Value::Gcode(joined)) = joined.branches.values().flatten().next() else {
            panic!("no joined job");
        };
        assert_eq!(joined.notes, vec![warning]);
    }
}
