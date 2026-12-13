//! Offline help: a node dictionary built from each node's spec plus short usage tips.
//!
//! Tips live in a lookup table (not an exhaustive `match`) so node kinds added later
//! still get a page; they fall back to [`FALLBACK_TIP`] until someone writes one.
use crate::{theme, ui_polish};
use eframe::egui::{self, Align, Layout, RichText};
use nodes::model::{DataType, InputSpec, NodeKind};
use nodes::multi_port::{OutputPort, PRIMARY_PORT, declared_outputs};

pub const FALLBACK_TIP: &str = "このノードの個別の使い方のヒントはまだ登録されていません。上の説明と入出力の一覧を確認してください。";

const TIPS: &[(NodeKind, &str)] = &[
    (
        NodeKind::MeshContactPairs,
        "2つのメッシュを接続して接触する面の組数を調べます。0件でも一方が他方に完全に含まれていることがあります。",
    ),
    (
        NodeKind::MeshExactContactPairs,
        "三角形同士の点・辺・共面の接触を認証された符号で判定します。許容差を使う近似版とは異なり、わずかな隙間でも接触とはみなしません。入力の測定誤差、包含、交線、ブーリアン演算は判定しません。",
    ),
    (
        NodeKind::MeshOrthogonalUnion,
        "箱や直交する面だけからなる閉じたメッシュ同士の和を求めます。斜面や曲面の三角形は非対応です。AとBを接続してください。空結果は形状なし。辺や点だけでつながる非多様体結果はエラーになります。",
    ),
    (
        NodeKind::MeshOrthogonalDifference,
        "箱や直交する面だけからなる閉じたメッシュ同士の差を求めます。斜面や曲面の三角形は非対応です。AとBを接続してください。空結果は形状なし。辺や点だけでつながる非多様体結果はエラーになります。",
    ),
    (
        NodeKind::MeshOrthogonalIntersection,
        "箱や直交する面だけからなる閉じたメッシュ同士の積を求めます。斜面や曲面の三角形は非対応です。AとBを接続してください。空結果は形状なし。辺や点だけでつながる非多様体結果はエラーになります。",
    ),
    (
        NodeKind::MeshSplitPlane,
        "点で平面の位置と法線XYZ（例: 0,0,1）を指定します。蓋1は閉じた単一輪郭の横断切断用、0は開いた面にも使用できます。側0は両側、1は法線側、2は反対側。頂点上を通る場合は平面を少し動かしてください。",
    ),
    (
        NodeKind::Number,
        "同じ値を複数の入力につなぐと、まとめて調整できます。花器の高さと押し出しの高さを 1 つの数値で揃える、などに使います。",
    ),
    (
        NodeKind::Add,
        "A に数列（リスト）をつなぐと、全部の値に B を足したリストになります。位置を少しずつずらすときに便利です。",
    ),
    (
        NodeKind::Multiply,
        "倍率をかけるときに使います。数列 × 2 で間隔を 2 倍に、角度の数列 × 個数などで回転量を作れます。",
    ),
    (
        NodeKind::Divide,
        "B を 0 にするとエラーになります。全体の角度 ÷ 個数 のように「1 つ分」を求めるときに使います。",
    ),
    (
        NodeKind::Subtract,
        "A − B。順番に注意してください。リストどうしは同じ番号どうしで引き算します。",
    ),
    (
        NodeKind::Power,
        "指数 2 で二乗、0.5 で平方根。山の形や加速する変化を作るときに使います。",
    ),
    (
        NodeKind::Abs,
        "マイナスを取り除きます。三角関数の結果につなぐと、波が全部上向きの「はねる」形になります。",
    ),
    (
        NodeKind::Min,
        "上限を決めたいときは B に上限値を入れて「最小」を使います（大きすぎる値を抑える）。",
    ),
    (
        NodeKind::Max,
        "下限を決めたいときは B に下限値を入れて「最大」を使います（小さすぎる値を持ち上げる）。",
    ),
    (
        NodeKind::Modulo,
        "数列を剰余でくり返しパターンにできます。例: 0,1,2,3,4,5 を 3 で割った余り → 0,1,2,0,1,2。",
    ),
    (
        NodeKind::Sine,
        "周波数 1 のとき、入力に「範囲」(0〜1) をつなぐと 1 周期分の波のリストになります。高さや半径にずらして使うと波打つ形が作れます。",
    ),
    (
        NodeKind::Series,
        "「開始・間隔・個数」で等間隔のリストを作ります。移動の X につなぐと形が横に並びます。",
    ),
    (
        NodeKind::Range,
        "「開始〜終了」を等分します。0〜1 を作って三角関数や倍率に使うのが定番です。",
    ),
    (
        NodeKind::Point,
        "X・Y・Z に数列をつなぐと点のリストになります。",
    ),
    (
        NodeKind::Circle,
        "押し出し・ロフト・回転配列の断面として使います。分割数を上げるほど滑らかですが重くなります。",
    ),
    (
        NodeKind::Polygon,
        "辺の数 6 で六角形。押し出すと角柱、ロフトの断面にも使えます。",
    ),
    (
        NodeKind::Star,
        "内半径を外半径に近づけると丸みのある花形、遠ざけるとトゲの強い星になります。",
    ),
    (
        NodeKind::Rectangle,
        "押し出すと板や柱になります。中心が原点なので、移動で位置を決めます。",
    ),
    (
        NodeKind::Helix,
        "らせんは開いた曲線です。点列としてプレビューしたり、変形で動かしたりして使います。",
    ),
    (
        NodeKind::Extrude,
        "断面には閉じた曲線（円・多角形・星形・長方形）をつなぎます。縦の分割を増やすと、後でねじり・波打つがきれいにかかります。",
    ),
    (
        NodeKind::Loft,
        "1 つの枝に 2 本以上、同じ点数の曲線が必要です。移動に数列をつないで高さの違う円を作り、そのままロフトにつなぐのが簡単です。",
    ),
    (
        NodeKind::Revolve,
        "断面は XZ 平面（X > 0 側）に置きます。点や曲線を移動・回転して作った輪郭を回すと器の形になります。",
    ),
    (
        NodeKind::Vase,
        "これだけで 3D プリントできる花器になります。ねじり・波打つを後ろにつなぐと表情が変わります。",
    ),
    (
        NodeKind::Sphere,
        "分割を減らすとカクカクしたローポリ風になります。",
    ),
    (
        NodeKind::Box,
        "底面が Z=0 なので、積み重ねるときは移動の Z に高さを足します。",
    ),
    (
        NodeKind::Cylinder,
        "周の分割を 6 にすると六角柱になります。",
    ),
    (
        NodeKind::Cone,
        "周の分割 3 で三角錐、4 で四角錐。屋根や尖った飾りに使います。",
    ),
    (
        NodeKind::Torus,
        "副半径は主半径より小さくします。円形配列と組み合わせると鎖のような形も作れます。",
    ),
    (
        NodeKind::Plane,
        "開いた面なので、そのままでは 3D プリント用には閉じていません。波打つで地形のような面を作る練習に向いています。",
    ),
    (
        NodeKind::Move,
        "「形状」が未接続なら、まず箱や円などの出力をつなぎます。X・Y・Z に数列をつなぐと照合方式に従って複数配置できます。",
    ),
    (
        NodeKind::Rotate,
        "回転の中心は原点です。先に回転してから移動すると、その場で向きを変えられます。",
    ),
    (
        NodeKind::Scale,
        "中心は原点です。倍率に数列をつなぐと大きさ違いの形がまとめて作れます。",
    ),
    (
        NodeKind::ScaleXyz,
        "Z 倍率だけ変えると高さだけ伸び縮みします。球を楕円体にするときにも使います。",
    ),
    (
        NodeKind::Mirror,
        "「元も残す」を 1 にすると左右対称の形が 1 つにまとまります。",
    ),
    (
        NodeKind::Twist,
        "形に縦の分割が少ないと、ねじりが角ばって見えます。前のノードの分割数を増やしてください。",
    ),
    (
        NodeKind::Wave,
        "細かく分割した形（平面や分割の多い押し出し）に使います。波長を短くすると細かい波になります。",
    ),
    (
        NodeKind::LinearArray,
        "個数には元の形も含まれます。間隔の X・Y・Z を組み合わせると斜めにも並べられます。",
    ),
    (
        NodeKind::RadialArray,
        "原点の周りに並ぶので、先に「移動」で中心から離しておくと輪のように並びます。",
    ),
    (
        NodeKind::Merge,
        "同じ枝のメッシュを 1 つにまとめます。重なった部分は削られません（ブーリアンではありません）。",
    ),
    (
        NodeKind::Flatten,
        "データツリー（複数のブランチ）を 1 本のリストにフラット化します。ロフトやまとめる前に枝を揃えたいときに使います。",
    ),
    (
        NodeKind::Graft,
        "各要素を別々のブランチに分けます（グラフト）。リストどうしを「全部の組み合わせ」ではなく枝ごとに処理したいときに使います。",
    ),
    (
        NodeKind::Output,
        "完成形につなぎます。複数の出力があるときはすべて確認してください。STL はメッシュなど対応する形状が必要で、計算エラーがあれば原因を直してから書き出します。",
    ),
    (
        NodeKind::Script,
        "Rhai の短いスクリプトで数値・点・メッシュを作れます。実行時間とメモリには上限があり、ファイルやネットにはアクセスできません。",
    ),
    (
        NodeKind::Cluster,
        "複数のノードを 1 つの部品にしたものです。右下の設定から中身の確認や .morphpart への書き出しができます。",
    ),
    (
        NodeKind::ArcCurve,
        "開始角度と終了角度は度で指定します。分割数を増やすほど円弧がなめらかになります。円にしたいときは、終了角度を 360 度ずらしてください。",
    ),
    (
        NodeKind::Polyline,
        "点のリストを順につなぎます。「閉じる」を 1 にすると最後の点と最初の点もつながり、閉じた輪郭になります（3 点以上が必要）。",
    ),
    (
        NodeKind::SmoothCurve,
        "点を通るなめらかな曲線です。サンプル数を増やすほど細かくなります。角のある輪郭には「点をつなぐ線」を使うと、角をそのまま残せます。",
    ),
    (
        NodeKind::OffsetCurve,
        "閉じた輪郭を外へ広げ（+）、内へ縮めます（−）。角の上限を超える角は面取りされます。ずらした結果が自分と交わるとエラーになるので、距離を小さくしてください。",
    ),
    (
        NodeKind::PointOnCurve,
        "曲線の長さに沿った位置です。0 が始点、1 が終点で、曲線の形に関係なく長さの割合で決まります。",
    ),
    (
        NodeKind::DivideCurve,
        "曲線を長さで等分した点を作ります。点の X・Y を取り出せば、等間隔の柱や穴の位置決めに使えます。",
    ),
    (
        NodeKind::Pipe,
        "曲線に沿って円い管を通します。太さが曲がりの半径に近いと内側がつぶれるので、太さを小さくするか、曲線を緩やかにしてください。",
    ),
    (
        NodeKind::Sweep,
        "閉じた断面（XY 平面の形）を、パスに沿って動かします。断面の大きさは XY の座標そのものです。両端は開いたままです。",
    ),
    (
        NodeKind::SmoothMesh,
        "角を丸めます。強さと回数を増やすほど形が丸くなります。テイコフ方式は、なめらかにしても小さくなりにくい方式です。細かく分割したメッシュに使うと効果が分かりやすくなります。",
    ),
    (
        NodeKind::Subdivide,
        "三角形を 4 つに分けて面を細かくします。1 段階で面は 4 倍になり、3 段階までです。細かくしてから「なめらかにする」や「ノイズ変形」を使うと効果的です。",
    ),
    (
        NodeKind::WeldMesh,
        "許容差より近い頂点をまとめます。STL を読み込んだあと、面どうしがつながっていないときに使います。許容差を大きくしすぎると形が崩れます。",
    ),
    (
        NodeKind::UnifyNormals,
        "隣り合う面の向きをそろえ、閉じた形は外向きにします。書き出し検査で向きの不一致が出たときに試してください。",
    ),
    (
        NodeKind::MeshInfo,
        "頂点数・三角形数・体積・表面積を数値で返します。値を見る表で確認でき、印刷の目安にも使えます。体積は閉じた形でのみ意味があります。",
    ),
    (
        NodeKind::TaperScale,
        "低いところと高いところの倍率で、X・Y を Z に沿って変えます。上の倍率を 0.5 にすると上がすぼまり、1 より大きいと広がります。",
    ),
    (
        NodeKind::Bend,
        "指定した軸のまわりに曲げます。角度を大きくすると急に曲がり、形の長さが小さな半径の円弧になります。曲げ角が大きすぎるとエラーになります。",
    ),
    (
        NodeKind::GridArray3d,
        "X・Y・Z の個数と間隔で格子状に並べます。個数の積は 512 までです。配列の結果は出力すると多くの形になるので、個数を確認してください。",
    ),
    (
        NodeKind::Gyroid,
        "箱の中の網目構造（ジャイロイド）です。単位の大きさを小さくすると網目が細かくなり、壁の太さを増やすと隙間が減ります。分解能を上げると細かくなりますが、計算に時間がかかります。",
    ),
    (
        NodeKind::SurfaceReverseUv,
        "平面か非周期NURBSを接続します。UまたはVの片方だけを1にすると法線も反転し、両方を1にすると法線は元の向きです。閉曲面やB-repは無理に変換しません。",
    ),
    (
        NodeKind::SurfaceReparameterize,
        "曲面のネイティブ節点を0〜1に正規化します。形状・重みは維持します。節点が数値精度で区別できない場合はエラーになります。",
    ),
    (
        NodeKind::RevolvePoints,
        "点のリストを輪郭として Z 軸のまわりに回します。輪郭の両端を Z 軸上（X・Y が 0）に置くと、閉じた器になります。",
    ),
];

pub fn tip(kind: NodeKind) -> &'static str {
    TIPS.iter()
        .find(|(k, _)| *k == kind)
        .map(|(_, t)| *t)
        .unwrap_or(FALLBACK_TIP)
}

const CATEGORY_ORDER: [&str; 9] = [
    "立体",
    "精密曲面",
    "曲線",
    "変形",
    "配列",
    "物理",
    "数値",
    "データ",
    "出力",
];

fn type_hint(kind: DataType) -> &'static str {
    match kind {
        DataType::Number => "数値",
        DataType::Point => "点",
        DataType::Curve => "曲線",
        DataType::Mesh => "メッシュ",
        DataType::Geometry => "形状（点・曲線・メッシュ）",
        DataType::Any => "データ（種類は処理による）",
        DataType::Surface => "数学曲面（メッシュとは別）",
        DataType::Solid => "閉じたB-rep立体",
        DataType::DisplayGeometry => "表示可能な形状（出力）",
        DataType::Brep => "厳密な B-rep（NURBS 面の立体・面）",
        DataType::Cage => "SubD / T-spline の制御ケージ",
        DataType::Gcode => "Gコード（機種・設定・経路）",
        DataType::Plane => "平面（原点と X・Y 軸）",
    }
}

fn trim_number(v: f64) -> String {
    // Do not round small tolerances to zero or lose the sign of negative zero.
    v.to_string()
}

fn matches(kind: NodeKind, query: &str) -> bool {
    if ui_polish::query_score(kind, query).is_some() {
        return true;
    }
    // The dictionary can also search explanations, beyond palette aliases.
    let q = ui_polish::normalize(query);
    let description = ui_polish::normalize(kind.spec().description);
    q.split_whitespace().all(|word| description.contains(word))
}

// Units are presentation metadata only. InputSpec has no unit field: use
// explicit annotations first and only a small, source-verified set of exceptions.
// A numeric port without a documented unit is not necessarily dimensionless.
const UNKNOWN_UNIT: &str = "記載なし";
const NON_NUMERIC_UNIT: &str = "—（数値以外）";

fn input_unit(kind: NodeKind, input: &InputSpec) -> &'static str {
    if input.kind == DataType::Any {
        return UNKNOWN_UNIT;
    }
    if input.kind != DataType::Number {
        return NON_NUMERIC_UNIT;
    }
    let annotation = input
        .label
        .strip_suffix(')')
        .or_else(|| input.label.strip_suffix('）'))
        .and_then(|label| label.rsplit_once(['(', '（']))
        .map(|(_, unit)| unit);
    match annotation {
        Some("rad" | "ラジアン") => return "rad（ラジアン）",
        Some("deg" | "度") => return "度（°）",
        Some("mm" | "ミリメートル") => return "mm",
        _ => {}
    }
    use NodeKind::*;
    // Point's spec explicitly documents mm; the basic geometry operations use
    // the same model coordinates (README's sphere dimension example is in mm).
    // Angle exceptions follow the evaluator's degree-to-radian conversions.
    match (kind, input.key) {
        (Point | Move, "x" | "y" | "z")
        | (Box, "width" | "depth" | "height")
        | (Circle | Sphere, "radius") => "mm（モデル座標）",
        (Rotate | Twist | Revolve | RadialArray, "angle")
        | (Sine | Wave, "phase")
        | (Radians, "x") => "度（°）",
        (Degrees, "x") => "rad（ラジアン）",
        (Scale, "factor") | (ScaleXyz, "sx" | "sy" | "sz") => "なし（倍率）",
        (Rotate, "axis") => "なし（選択番号）",
        (Circle, "segments") | (RadialArray, "count") => "個",
        _ => UNKNOWN_UNIT,
    }
}

fn input_detail(kind: NodeKind, input: &InputSpec) -> String {
    let settings = match input.default {
        Some(value) => format!(
            "既定値: {}  /  設定範囲: {} 〜 {}{}",
            trim_number(value),
            trim_number(input.min),
            trim_number(input.max),
            if input.integer { "（整数）" } else { "" }
        ),
        None => "既定値なし（接続・設定を確認）".to_owned(),
    };
    format!(
        "型: {}  /  単位: {}  /  {}",
        type_hint(input.kind),
        input_unit(kind, input),
        settings
    )
}

fn output_unit(kind: NodeKind, port: &OutputPort) -> &'static str {
    // Do not extrapolate units from another port, e.g. the Point representation
    // also backs vectors whose components need not be lengths.
    match (kind, port.id, port.kind) {
        (NodeKind::Point, _, _) => "mm（座標）",
        (NodeKind::Degrees, PRIMARY_PORT, DataType::Number) => "度（°）",
        (NodeKind::Radians, PRIMARY_PORT, DataType::Number) => "rad（ラジアン）",
        (_, _, DataType::Number | DataType::Any) => UNKNOWN_UNIT,
        _ => NON_NUMERIC_UNIT,
    }
}

fn output_detail(kind: NodeKind, port: &OutputPort) -> String {
    format!(
        "{}（{}）  /  型: {}  /  単位: {}",
        port.label,
        if port.id == PRIMARY_PORT {
            "主出力"
        } else {
            "補助出力"
        },
        type_hint(port.kind),
        output_unit(kind, port)
    )
}

fn worked_example(kind: NodeKind) -> Option<&'static str> {
    match kind {
        NodeKind::Box => {
            Some("幅・奥行・高さを 40 にする。出力: 40 × 40 × 40 mm の直方体メッシュ。底は Z = 0。")
        }
        NodeKind::Move => Some(
            "箱の出力を「形状」につなぐ。X = 20 mm、Y = Z = 0。出力: X 方向に 20 mm 移動した箱。大きさは変わりません。",
        ),
        NodeKind::Output => Some(
            "移動の出力を「形状」につなぐ。出力: 完成形。STL ファイルは別途、書き出し画面から保存します。",
        ),
        NodeKind::Point => Some("X = 10、Y = 20、Z = 0 mm にする。出力: 点 (10, 20, 0)。"),
        NodeKind::Add => Some("A = 2、B = 3 にする。出力: 数値 5。"),
        _ => None,
    }
}

/// Worked examples are explicitly authored; everything else is a setup guide
/// from the registered inputs, never a promise that the defaults can evaluate.
pub fn example(kind: NodeKind) -> String {
    if let Some(text) = worked_example(kind) {
        return text.into();
    }
    let spec = kind.spec();
    let mut wired: Vec<&str> = Vec::new();
    let mut set: Vec<String> = Vec::new();
    for input in spec.inputs {
        match input.default {
            Some(d) => {
                set.push(format!("{} = {}", input.label, trim_number(d)));
            }
            None => wired.push(input.label),
        }
    }
    let mut text = String::new();
    if spec.inputs.is_empty() {
        text.push_str("登録上の入力はありません。ノード固有の設定が必要な場合があります。");
    } else {
        if !wired.is_empty() {
            text.push_str(&format!("既定値がない入力: {}。", wired.join("・")));
        }
        if !set.is_empty() {
            text.push_str(&format!("登録済みの既定値: {}。", set.join("、")));
        }
    }
    text.push_str(" 出力の型は上の登録情報を参照してください。個別の実行例は未登録です。");
    text
}

/// A curated navigation hint, not a claim that the node occurs in that file.
/// These paths refer only to checked-in, editable .morph examples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ExampleGuide {
    path: &'static str,
    title: &'static str,
    focus: &'static str,
}

fn guided_example(kind: NodeKind) -> Option<ExampleGuide> {
    use NodeKind::*;
    let (path, title, focus) = match kind {
        Box | LinearArray | Wave => (
            "examples/05.morph",
            "波打つブロック",
            "配列の間隔・個数と波の振幅",
        ),
        Star | Extrude => (
            "examples/03.morph",
            "星のトーテム",
            "頂点数と押し出しの高さ",
        ),
        Helix => ("examples/04.morph", "螺旋のスケッチ", "半径・巻数・高さ"),
        Circle | Loft | Series => (
            "examples/06.morph",
            "輪郭からロフト",
            "円の半径と高さの数列",
        ),
        Sine | Range | Cylinder => (
            "examples/07.morph",
            "サイン波の塔",
            "範囲と波の振幅・周波数・位相",
        ),
        Power | Cone | Mirror => (
            "examples/08.morph",
            "べき乗の山脈",
            "指数・円錐の分割数とミラー軸",
        ),
        NoiseDeform | Shell | Twist => {
            ("examples/09.morph", "ノイズの花器", "ノイズ・ねじり・厚み")
        }
        Populate | Remap => (
            "examples/10.morph",
            "引力点のパターン",
            "点の個数と再マップ範囲",
        ),
        Pipe => (
            "examples/11.morph",
            "パイプのらせんランプ",
            "管の半径と周の分割",
        ),
        Vase => ("examples/01.morph", "ねじれの花器", "半径・高さ・ねじり角"),
        Sphere | RadialArray | Move => (
            "examples/02.morph",
            "光のリング",
            "球の大きさ・移動量・円形配列",
        ),
        _ => return None,
    };
    Some(ExampleGuide { path, title, focus })
}

/// Explicitly distinguishes documented registration from verified execution.
/// No blanket supported/compatible claim is made for unverified node kinds.
fn basic_steps(kind: NodeKind) -> String {
    let spec = kind.spec();
    let required: Vec<_> = spec
        .inputs
        .iter()
        .filter(|input| input.default.is_none())
        .map(|input| input.label)
        .collect();
    if kind == NodeKind::Cluster {
        return "既存の部品定義を選び、実際の入出力を確認してください。部品ごとにポート構成が異なります。".into();
    }
    if spec.inputs.is_empty() {
        return "登録上の入力ポートはありません。ノード固有の設定・実行条件は別途確認してください。".into();
    }
    if required.is_empty() {
        "登録された入力の初期値を確認し、必要に応じて変更・接続します。ノード固有の設定が必要な場合もあります。出力の結果を確認してください。".into()
    } else {
        format!(
            "まず「{}」の入力またはノード固有の設定を確認します。出力を接続し、結果を確認してください。既定値なしは動作保証を意味しません。",
            required.join("・")
        )
    }
}

/// The help page of one node kind, built from its spec.
pub fn node_page(ui: &mut egui::Ui, kind: NodeKind) {
    let spec = kind.spec();
    ui.horizontal_wrapped(|ui| {
        theme::pill(ui, spec.category, theme::category_color(spec.category));
        ui.label(RichText::new(spec.label).strong().size(17.));
    });
    ui.add_space(4.);
    ui.label(RichText::new("説明").strong());
    ui.label(spec.description);
    ui.add_space(6.);
    ui.label(RichText::new("基本操作").strong());
    ui.label(theme::small(basic_steps(kind)));
    ui.label(theme::small(
        "以下は登録済みの入出力仕様です。ノードの計算成功や他製品との互換性を保証するものではありません。",
    ));
    ui.add_space(8.);
    ui.label(RichText::new("入力").strong());
    if kind == NodeKind::Cluster {
        ui.label(theme::small(
            "登録上の入力枠です。実際の入力は部品の定義ごとに異なります。",
        ));
    }
    if spec.inputs.is_empty() {
        ui.label(theme::small("登録上の入力はありません。"));
    } else {
        // A wrapped per-port layout avoids a wide grid for long Japanese labels,
        // access descriptions, precise numeric bounds and small help windows.
        for (index, input) in spec.inputs.iter().enumerate() {
            ui.push_id(("help_input", index), |ui| {
                ui.label(RichText::new(input.label).strong().size(12.));
                ui.label(theme::small(input_detail(kind, input)));
                if let Some(access) = nodes::node_access::for_input(kind, index) {
                    ui.label(theme::small(format!(
                        "処理: {} — {}",
                        access.label(),
                        access.description()
                    )));
                }
            });
            ui.add_space(3.);
        }
        ui.label(theme::small(
            "既定値がある数値入力は、線をつながないときにノード上の値を使います。設定範囲は登録上の値です。",
        ));
    }
    ui.add_space(8.);
    ui.label(RichText::new("出力").strong());
    let ports = declared_outputs(kind);
    for port in &ports {
        ui.label(theme::small(output_detail(kind, port)));
    }
    if ports.len() > 1 {
        ui.label(theme::small(
            "補助出力は登録されたポートです。接続・表示方法は対応するポート編集画面の仕様に従います。",
        ));
    }
    ui.label(theme::small(
        "単位「記載なし」は単位不明を表し、無次元とは限りません。登録情報は実行成功や他製品との完全互換を保証しません。",
    ));
    ui.add_space(8.);
    let example_heading = if worked_example(kind).is_some() {
        "小さな実習"
    } else {
        "入出力の手がかり（実行例ではありません）"
    };
    ui.label(RichText::new(example_heading).strong());
    ui.label(theme::small(example(kind)));
    ui.add_space(8.);
    ui.add_space(8.);
    ui.label(RichText::new("既存の作品例").strong());
    if let Some(guide) = guided_example(kind) {
        ui.label(theme::small(format!(
            "{} — {}（着目点: {}）",
            guide.path, guide.title, guide.focus
        )));
        ui.label(theme::small(
            "上部の「作品例」または「開く」から該当する .morph を開き、ノードと接続を確認してください。作例の案内は、このノードの実行成功や全機能の対応を保証しません。",
        ));
    } else {
        ui.label(theme::small(
            "このノードに対応づけた作例は未登録です。作品例一覧から近い題材を探してください。対応・動作確認済みとは限りません。",
        ));
    }
    egui::Frame::new()
        .fill(theme::card_bg())
        .corner_radius(8)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.label(RichText::new("使い方のヒント").strong().size(12.));
            ui.label(RichText::new(tip(kind)).size(12.));
        });
}

/// The data-shape explanation shown at the top of the dictionary.
fn shapes_page(ui: &mut egui::Ui) {
    ui.label(RichText::new("データの形（1 個・リスト・ツリー）").strong());
    for (head, body) in [
        ("細い線 · 「1」", "値が 1 個だけ流れています。"),
        (
            "二重の太い線 · 「12」",
            "1 本のリストに 12 個の値。数列・範囲・配列などから出ます。",
        ),
        (
            "点線 · 「{3}×12」",
            "ツリー: 3 本の枝に合計 12 個。枝を分ける・ロフトの前などで出ます。困ったら「フラット化」で 1 本のリストに戻せます。",
        ),
        (
            "灰色 · 「0」",
            "空。無効にしたノードや、値が流れていない線です。",
        ),
    ] {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(head).size(11.).color(theme::teal()));
            ui.label(RichText::new(body).size(11.));
        });
    }
    ui.label(theme::small(
        "Item 入力の照合方式はノードと設定によって異なります。Longest は短い側の末尾を使い、Shortest は短い側の長さまで、Cross は組み合わせを扱います。List・Tree 入力には別の規則があります。値はノードを選んで「値を見る」で確認できます。",
    ));
}

#[derive(Default)]
pub struct HelpWindow {
    pub open: bool,
    pub kind: Option<NodeKind>,
    search: String,
}

impl HelpWindow {
    pub fn open_for(&mut self, kind: NodeKind) {
        self.open = true;
        self.kind = Some(kind);
        // A stale filter must not hide the node requested by contextual help.
        self.search.clear();
    }
    pub fn open_index(&mut self) {
        self.open = true;
        self.kind = None;
    }
    // A temporary search (including IME edits) must not destroy the
    // contextual page, but it also must not leave a hidden Add target.
    fn visible_kind(&self) -> Option<NodeKind> {
        self.kind.filter(|kind| matches(*kind, &self.search))
    }

    /// CAD-only workspaces can browse and search without an Add action.
    pub fn show(&mut self, ctx: &egui::Context, can_add: bool) -> Option<NodeKind> {
        if !self.open {
            return None;
        }
        let mut open = true;
        let mut add = None;
        egui::Window::new("ヘルプ · ノード辞典")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([760., 540.])
            .max_size(
                (ctx.content_rect().size() - egui::vec2(32., 72.)).max(egui::vec2(320., 180.)),
            )
            .show(ctx, |ui| {
                let search_changed = ui
                    .horizontal(|ui| {
                        let search_width = (ui.available_width() - 330.).clamp(100., 220.);
                        let changed = ui
                            .add(
                                egui::TextEdit::singleline(&mut self.search)
                                    .hint_text("さがす: 円 / twist / 並べる")
                                    .desired_width(search_width),
                            )
                            .changed();
                        if ui.small_button("データの形について").clicked() {
                            self.kind = None;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            // Keep Add next to the search, before the long
                            // index in Tab order, not below a scrolled page.
                            if !can_add {
                                // No focusable action in the CAD-only workspace.
                                ui.add(
                                    egui::Label::new(theme::small("通常CAD：閲覧のみ")).truncate(),
                                );
                            } else if let Some(kind) =
                                self.visible_kind().filter(|k| *k != NodeKind::Cluster)
                            {
                                ui.push_id(("help_add", kind as usize), |ui| {
                                    let name = kind.spec().label;
                                    let response = ui
                                        .add(
                                            egui::Button::new(format!("＋ 追加 · {name}"))
                                                .truncate(),
                                        )
                                        .on_hover_text(format!("「{name}」をキャンバスに追加"));
                                    if add_activated(ui, &response) {
                                        add = Some(kind);
                                    }
                                });
                            } else {
                                ui.add(
                                    egui::Label::new(theme::small("オフラインで読めます · F1"))
                                        .truncate(),
                                );
                            }
                        });
                        changed
                    })
                    .inner;
                if !can_add {
                    ui.label(theme::small(
                        "追加するには、画面上部で「ノード」か「混合」を選んでください。",
                    ));
                }
                ui.separator();
                ui.horizontal_top(|ui| {
                    let results = ui.vertical(|ui| {
                        ui.set_width(200.);
                        let mut index = egui::ScrollArea::vertical()
                            .id_salt("help_index")
                            .max_height(440.)
                            .auto_shrink([false, false]);
                        if search_changed {
                            index = index.vertical_scroll_offset(0.);
                        }
                        index.show(ui, |ui| self.index(ui)).inner
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        let page = self.visible_kind();
                        egui::ScrollArea::vertical()
                            .id_salt(("help_page", page.map(|kind| kind as usize)))
                            .max_height(440.)
                            .auto_shrink([false, false])
                            .show(ui, |ui| match page {
                                Some(kind) => node_page(ui, kind),
                                None if self.kind.is_some() => {
                                    ui.label(if results.inner == 0 {
                                        "別の言葉で検索してください。"
                                    } else {
                                        "検索結果からノードを選んでください。"
                                    });
                                }
                                None => shapes_page(ui),
                            });
                    });
                });
            });
        self.open = open;
        add
    }
    fn index(&mut self, ui: &mut egui::Ui) -> usize {
        let mut kinds: Vec<NodeKind> = NodeKind::library()
            .iter()
            .copied()
            .filter(|k| matches(*k, &self.search))
            .collect();
        kinds.sort_by_key(|k| {
            CATEGORY_ORDER
                .iter()
                .position(|c| *c == k.spec().category)
                .unwrap_or(CATEGORY_ORDER.len())
        });
        if kinds.is_empty() {
            ui.label(theme::small("見つかりません。"));
        }
        let mut last = "";
        for &kind in &kinds {
            let spec = kind.spec();
            if spec.category != last {
                ui.add_space(6.);
                ui.label(theme::small(spec.category));
                last = spec.category;
            }
            let chosen = self.kind == Some(kind);
            if ui
                .selectable_label(
                    chosen,
                    RichText::new(spec.label)
                        .size(12.)
                        .color(theme::category_color(spec.category)),
                )
                .clicked()
            {
                self.kind = Some(kind);
            }
        }
        kinds.len()
    }
}

fn add_activated(ui: &egui::Ui, response: &egui::Response) -> bool {
    if !response.clicked() || !ui.clip_rect().contains_rect(response.rect) {
        return false;
    }
    if response.clicked_by(egui::PointerButton::Primary) {
        // egui hit-tests the previous layout; resizing during a press can
        // move the action before the release.
        return ui.input(|i| {
            i.events
                .iter()
                .rev()
                .find_map(|event| match event {
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        ..
                    } => Some(response.interact_rect.contains(*pos)),
                    _ => None,
                })
                .unwrap_or(false)
        });
    }
    !ui.input(|i| {
        i.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::Key {
                    key: egui::Key::Enter | egui::Key::Space,
                    pressed: true,
                    repeat: true,
                    ..
                }
            )
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    struct IndexFixture {
        ctx: egui::Context,
        help: HelpWindow,
    }

    impl IndexFixture {
        fn new() -> Self {
            let ctx = egui::Context::default();
            theme::configure(&ctx, theme::Mode::Melt);
            let mut help = HelpWindow::default();
            help.open_index();
            Self { ctx, help }
        }
        fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200., 800.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    assert!(self.help.show(ctx, true).is_none());
                },
            )
        }
        fn steady(&mut self) -> egui::FullOutput {
            for _ in 0..25 {
                self.frame(vec![]);
            }
            self.frame(vec![])
        }
        fn click(&mut self, pos: egui::Pos2) {
            self.frame(vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                self.frame(vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }]);
            }
        }
        fn search_position(&mut self) -> egui::Pos2 {
            let frame = self.steady();
            find_text(&frame, "さがす: 円 / twist / 並べる", None)
                .expect("actual dictionary search field")
        }
        fn scroll_index(&mut self, search: egui::Pos2) {
            self.frame(vec![egui::Event::PointerMoved(
                search + egui::vec2(0., 160.),
            )]);
            self.frame(vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0., -2600.),
                modifiers: egui::Modifiers::NONE,
            }]);
            self.steady();
        }
    }

    fn find_text(
        output: &egui::FullOutput,
        label: &str,
        font_size: Option<f32>,
    ) -> Option<egui::Pos2> {
        fn in_shape(
            shape: &egui::Shape,
            clip: egui::Rect,
            label: &str,
            size: Option<f32>,
        ) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t)
                    if t.galley.text() == label
                        && size.is_none_or(|size| {
                            t.galley
                                .job
                                .sections
                                .first()
                                .is_some_and(|s| s.format.font_id.size == size)
                        }) =>
                {
                    let pos = t.visual_bounding_rect().center();
                    clip.contains(pos).then_some(pos)
                }
                egui::Shape::Vec(items) => {
                    items.iter().find_map(|s| in_shape(s, clip, label, size))
                }
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|s| in_shape(&s.shape, s.clip_rect, label, font_size))
    }

    fn first_match(query: &str) -> NodeKind {
        NodeKind::all()
            .iter()
            .copied()
            .filter(|k| matches(*k, query))
            .min_by_key(|k| {
                CATEGORY_ORDER
                    .iter()
                    .position(|c| *c == k.spec().category)
                    .unwrap_or(CATEGORY_ORDER.len())
            })
            .expect("test query must return nodes")
    }

    #[test]
    fn typing_a_common_japanese_search_reveals_first_matching_dictionary_row() {
        let mut h = IndexFixture::new();
        let search = h.search_position();
        let first = first_match("").spec().label;
        assert!(find_text(&h.steady(), first, Some(12.)).is_some());
        h.scroll_index(search);
        assert!(
            find_text(&h.steady(), first, Some(12.)).is_none(),
            "idle frame must keep index scroll"
        );

        let query = "形";
        assert!(
            NodeKind::all()
                .iter()
                .filter(|k| matches(**k, query))
                .count()
                > 40
        );
        let kind = first_match(query);
        h.click(search);
        h.frame(vec![egui::Event::Paste(query.into())]);
        assert_eq!(h.help.search, query);
        let pos = find_text(&h.steady(), kind.spec().label, Some(12.))
            .expect("a changed search must show its first result, not an old scroll location");
        h.click(pos);
        assert_eq!(h.help.kind, Some(kind));
    }

    #[test]
    fn clearing_a_long_result_list_by_keyboard_returns_to_start() {
        let mut h = IndexFixture::new();
        let search = h.search_position();
        h.click(search);
        h.frame(vec![egui::Event::Paste("形".into())]);
        assert_eq!(h.help.search, "形");
        h.scroll_index(search);
        let first = first_match("").spec().label;
        assert!(find_text(&h.steady(), first, Some(12.)).is_none());

        h.click(search);
        h.frame(vec![
            egui::Event::Key {
                key: egui::Key::A,
                physical_key: Some(egui::Key::A),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND | egui::Modifiers::CTRL,
            },
            egui::Event::Key {
                key: egui::Key::Backspace,
                physical_key: Some(egui::Key::Backspace),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        assert!(h.help.search.is_empty());
        assert!(
            find_text(&h.steady(), first, Some(12.)).is_some(),
            "clearing must return to first dictionary row"
        );
    }

    #[test]
    fn every_listed_kind_has_a_page_and_a_tip() {
        for kind in NodeKind::all() {
            assert!(!kind.spec().label.is_empty());
            assert!(!tip(*kind).is_empty());
        }
        assert_eq!(trim_number(2.5), "2.5");
        assert_eq!(trim_number(64.), "64");
        assert_eq!(trim_number(0.000001), "0.000001");
        assert_eq!(trim_number(-0.), "-0");
        assert!(matches(NodeKind::Twist, "twist"));
        assert!(matches(NodeKind::Box, "ハコ"));
        assert!(matches(NodeKind::Move, "形をずらしたい"));
        assert!(matches(NodeKind::Output, "ＳＴＬ に書き出したい"));
    }
    #[test]
    fn compact_contextual_add_requires_a_visible_match_and_fresh_enter() {
        let ctx = egui::Context::default();
        theme::configure(&ctx, theme::Mode::Melt);
        theme::set_reduce_motion(&ctx, true);
        ctx.set_zoom_factor(1.35);
        let mut help = HelpWindow::default();
        help.open_for(NodeKind::Number);
        let mut frame = |events| {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800., 540.) / 1.35,
                )),
                events,
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(2.);
            let mut add = None;
            let out = ctx.run(input, |ctx| add = help.show(ctx, true));
            (out, add)
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let key = |key, pressed| egui::Event::Key {
            key,
            pressed,
            physical_key: None,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let tab = || vec![key(egui::Key::Tab, true), key(egui::Key::Tab, false)];
        for _ in 0..3 {
            frame(vec![]);
        }
        let search = find_text(&frame(vec![]).0, "さがす: 円 / twist / 並べる", None).unwrap();
        frame(vec![egui::Event::PointerMoved(search)]);
        frame(vec![button(search, true)]);
        frame(vec![button(search, false)]);
        let (empty, added) = frame(vec![egui::Event::Paste("一致しない項目zzzz".into())]);
        assert_eq!(added, None);
        assert!(find_text(&empty, "見つかりません。", None).is_some());
        assert!(find_text(&empty, "別の言葉で検索してください。", None).is_some());
        assert!(find_text(&empty, "検索結果からノードを選んでください。", None).is_none());
        // This used to reach the old page's off-screen Add button.
        for _ in 0..3 {
            frame(tab());
        }
        let enter = || key(egui::Key::Enter, true);
        assert_eq!(frame(vec![enter()]).1, None);
        frame(vec![key(egui::Key::Enter, false)]);

        frame(vec![egui::Event::PointerMoved(search)]);
        frame(vec![button(search, true)]);
        frame(vec![button(search, false)]);
        frame(vec![egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        }]);
        frame(vec![key(egui::Key::Backspace, true)]);
        let restored = frame(vec![]).0;
        let target = find_text(&restored, "＋ 追加 · 数値", None).unwrap();
        frame(tab());
        frame(tab());
        let id = ctx.memory(|memory| memory.focused()).unwrap();
        assert!(
            ctx.read_response(id)
                .unwrap()
                .interact_rect
                .contains(target)
        );
        assert_eq!(frame(vec![enter()]).1, Some(NodeKind::Number));
        assert_eq!(
            frame(vec![enter()]).1,
            None,
            "held Return must not add twice"
        );
    }

    #[test]
    fn cad_dictionary_is_read_only_even_when_workspace_changes_mid_press() {
        let ctx = egui::Context::default();
        theme::configure(&ctx, theme::Mode::HighContrast);
        ctx.set_zoom_factor(1.35);
        let mut help = HelpWindow::default();
        help.open_for(NodeKind::Number);
        help.search = "数値".into();
        let mut frame = |can_add, events| {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800., 540.) / 1.35,
                )),
                events,
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(2.);
            let mut add = None;
            let output = ctx.run(input, |ctx| add = help.show(ctx, can_add));
            (output, add)
        };
        for _ in 0..3 {
            frame(true, vec![]);
        }
        let label = "＋ 追加 · 数値";
        let pos = find_text(&frame(true, vec![]).0, label, None).unwrap();
        let button = |pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        frame(true, vec![egui::Event::PointerMoved(pos)]);
        frame(true, vec![button(true)]);
        let (cad, add) = frame(false, vec![button(false)]);
        assert_eq!(add, None);
        assert!(find_text(&cad, label, None).is_none());
        assert!(find_text(&cad, "通常CAD：閲覧のみ", None).is_some());
        assert!(
            find_text(
                &cad,
                "追加するには、画面上部で「ノード」か「混合」を選んでください。",
                None
            )
            .is_some()
        );
        frame(false, vec![button(true)]);
        assert_eq!(frame(false, vec![button(false)]).1, None);
        let normal = frame(true, vec![]).0;
        assert!(find_text(&normal, label, None).is_some());
        frame(true, vec![button(true)]);
        assert_eq!(frame(true, vec![button(false)]).1, Some(NodeKind::Number));
    }

    #[test]
    fn contextual_help_clears_an_unrelated_search() {
        let mut help = HelpWindow {
            search: "twist".into(),
            ..HelpWindow::default()
        };
        help.open_for(NodeKind::Box);
        assert!(help.open);
        assert_eq!(help.kind, Some(NodeKind::Box));
        assert!(help.search.is_empty());
    }

    #[test]
    fn curated_guides_reference_checked_in_examples_only() {
        // Independent expected fixture: labels and file paths from examples/README.md.
        let expectations = [
            (NodeKind::Box, "examples/05.morph", "波打つブロック"),
            (NodeKind::Star, "examples/03.morph", "星のトーテム"),
            (NodeKind::Helix, "examples/04.morph", "螺旋のスケッチ"),
            (NodeKind::Loft, "examples/06.morph", "輪郭からロフト"),
            (NodeKind::Sine, "examples/07.morph", "サイン波の塔"),
            (NodeKind::Power, "examples/08.morph", "べき乗の山脈"),
            (NodeKind::Twist, "examples/09.morph", "ノイズの花器"),
            (NodeKind::Populate, "examples/10.morph", "引力点のパターン"),
            (NodeKind::Pipe, "examples/11.morph", "パイプのらせんランプ"),
            (NodeKind::Vase, "examples/01.morph", "ねじれの花器"),
            (NodeKind::Sphere, "examples/02.morph", "光のリング"),
        ];
        let index = include_str!("../examples/README.md");
        for (kind, path, title) in expectations {
            let guide = guided_example(kind).expect("curated node");
            assert_eq!(guide.path, path);
            assert_eq!(guide.title, title);
            assert!(index.contains(&format!(r#"`{}`"#, path.trim_start_matches("examples/"))));
            assert!(index.contains(title));
        }
        for kind in NodeKind::all() {
            if let Some(guide) = guided_example(*kind) {
                assert!(guide.path.starts_with("examples/"));
                assert!(guide.path.ends_with(".morph"));
                assert!(std::path::Path::new(guide.path).is_file(), "{guide:?}");
                assert!(!guide.focus.is_empty());
            }
        }
        assert_eq!(guided_example(NodeKind::Cluster), None);
        assert_eq!(guided_example(NodeKind::RemoteReceive), None);
    }

    #[test]
    fn render_shows_basic_steps_and_curated_example_without_claiming_success() {
        let ctx = egui::Context::default();
        theme::configure(&ctx, theme::Mode::Melt);
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1800., 1600.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    node_page(ui, NodeKind::Box);
                });
            },
        );
        let mut strings = Vec::new();
        fn collect(shape: &egui::Shape, strings: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => strings.push(t.galley.text().to_owned()),
                egui::Shape::Vec(children) => {
                    for child in children {
                        collect(child, strings);
                    }
                }
                _ => {}
            }
        }
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut strings);
        }
        assert!(strings.iter().any(|s| s == "基本操作"));
        assert!(strings.iter().any(|s| s == "既存の作品例"));
        assert!(strings.iter().any(|s| s.contains("examples/05.morph")));
        assert!(strings.iter().any(|s| s.contains("登録済みの入出力仕様")));
        assert!(strings.iter().any(|s| s.contains("実行成功")));
    }

    #[test]
    fn guidance_does_not_invent_required_inputs_or_claim_execution() {
        let required = NodeKind::Move
            .spec()
            .inputs
            .iter()
            .filter(|input| input.default.is_none())
            .map(|input| input.label)
            .collect::<Vec<_>>();
        let steps = basic_steps(NodeKind::Move);
        for label in required {
            assert!(steps.contains(label));
        }
        assert!(steps.contains("既定値なし"));
        assert!(basic_steps(NodeKind::Cluster).contains("部品ごと"));
        assert!(basic_steps(NodeKind::RemoteReceive).contains("ノード固有の設定"));
        for kind in NodeKind::all() {
            let text = basic_steps(*kind);
            assert!(!text.contains("実装済み"));
            assert!(!text.contains("動作確認済み"));
            assert!(!text.trim().is_empty());
        }
    }

    #[test]
    fn every_kind_has_a_short_example() {
        for kind in NodeKind::all() {
            let text = example(*kind);
            assert!(text.contains("出力"), "{kind:?}");
        }
    }
}

#[cfg(test)]
#[path = "help_display_tests.rs"]
mod display_tests;
