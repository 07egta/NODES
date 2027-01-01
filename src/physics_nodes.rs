//! Nodes for mesh physics (`physics`) and mesh editing tools (`mesh_tools`).
//! Grasshopper-plugin style names are search keywords only; labels are Japanese.
//! Independent implementation: no GPL/LGPL code was used or read.
use crate::engine::{as_curve, as_mesh, cancelled, num};
use crate::mesh_tools as mt;
use crate::model::{DataType as D, Mesh, NodeKind as K, NodeSpec, Value, g, i, n};
use crate::physics::{self, Config, rigid_drop};

pub const KINDS: &[K] = &[
    K::PhysSpringRelax,
    K::PhysHang,
    K::PhysSoapFilm,
    K::PhysDrape,
    K::PhysSphereDrop,
    K::PhysMinimalSurface,
    K::PhysXpbdCloth,
    K::NetRelax,
    K::NetForces,
    K::NetForceDensity,
    K::PanelPlanarize,
    K::MeshShrinkWrap,
    K::MeshLoop,
    K::MeshSplitFaces,
    K::MeshTaubin,
    K::MeshRemesh,
    K::MeshFillHoles,
    K::ManifoldMeshBoolean,
    K::MeshThicken,
    K::MeshOffset,
];

pub fn is_kind(kind: K) -> bool {
    KINDS.contains(&kind) || goals::is_goal(kind)
}
/// Physics nodes take whole lists: meshes, anchor points and an optional collider.
pub fn is_list_kind(kind: K) -> bool {
    if goals::is_goal(kind) {
        return true;
    }
    matches!(
        kind,
        K::PhysSpringRelax
            | K::PhysHang
            | K::PhysSoapFilm
            | K::PhysDrape
            | K::PhysXpbdCloth
            | K::NetRelax
            | K::NetForces
            | K::NetForceDensity
            | K::PanelPlanarize
            | K::MeshShrinkWrap
    )
}
pub fn is_item_kind(kind: K) -> bool {
    is_kind(kind) && !is_list_kind(kind)
}
/// Whether input `index` of a physics node is a list (not a first-item setting).
pub fn input_is_list(kind: K, index: usize) -> bool {
    match kind {
        k if goals::is_goal(k) => index == 0 || k == K::GoalCombine,
        K::PhysSpringRelax | K::PhysHang | K::PhysSoapFilm | K::PhysXpbdCloth => index <= 1,
        K::PhysDrape => index <= 2,
        K::NetRelax | K::NetForces => matches!(index, 0 | 1 | 3 | 4),
        K::NetForceDensity => matches!(index, 0 | 1 | 3),
        K::PanelPlanarize => index <= 1,
        K::MeshShrinkWrap => index == 0,
        _ => false,
    }
}

const MESH: crate::model::InputSpec = g("mesh", "メッシュ", D::Mesh);
const ANCHORS: crate::model::InputSpec = g("anchors", "固定点", D::Point);

macro_rules! spec {
    ($cat:literal,$label:literal,$description:literal,$keywords:literal,$out:ident,[$($input:expr),* $(,)?]) => {{
        static SPEC: NodeSpec = NodeSpec {
            label: $label,
            category: $cat,
            description: $description,
            keywords: $keywords,
            inputs: &[$($input),*],
            output: D::$out,
        };
        &SPEC
    }};
}

mod goals;
pub(crate) use goals::warning as solver_warning;

pub fn spec(kind: K) -> &'static NodeSpec {
    match kind {
        k if goals::is_goal(k) => goals::spec(k),
        K::PhysSpringRelax => spec!(
            "物理",
            "ばね緩和",
            "メッシュの辺をばねとして、固定点を残して形を落ち着かせます（ばね質点）。重力を入れると垂れ下がり、自然長の倍率を変えると縮んだり張ったりします。固定点は最も近い頂点に付き、その位置へ動きます。",
            "kangaroo spring relax physics 緩和 ばね 質点 重力 固定点",
            Mesh,
            [
                MESH,
                ANCHORS,
                i("iterations", "反復", 300., 1., 5000.),
                n("stiffness", "ばね剛性", 1., 0.01, 100., 0.1),
                n("rest_scale", "自然長の倍率", 1., 0., 2., 0.05),
                n("gravity", "重力（下向きの力）", 0., -1000., 1000., 0.1),
                i("pin_boundary", "境界を固定（0/1）", 0., 0., 1.),
                i("tension_only", "引張のみ（0/1）", 0., 0., 1.)
            ]
        ),
        K::NetRelax => spec!(
            "物理",
            "ケーブル網の形状探索",
            "線でつないだ網を、固定点から吊って力が釣り合う形にします。線ごとに剛性と自然長を変えられます。固定点は線の端に置いてください。釣り合わないときは残った力の大きさを知らせます。",
            "kangaroo cable net form finding tension length anchor load goal ケーブル ネット 吊り 形状探索 張力",
            Curve,
            [
                g("lines", "線（リスト）", D::Curve),
                ANCHORS,
                n("load", "節点ごとの下向き荷重", 1., -1e6, 1e6, 0.1),
                n("stiffness", "軸剛性（線ごと）", 1000., 1e-6, 1e12, 10.),
                n("rest_scale", "自然長の倍率（線ごと）", 1., 0.01, 10., 0.01),
                i("tension_only", "引張のみ（0/1）", 1., 0., 1.),
                i("iterations", "反復の上限", 2000., 1., 5000.),
                n(
                    "tolerance",
                    "許す不釣り合い（最大の力との比）",
                    1e-4,
                    1e-9,
                    0.1,
                    1e-5
                ),
                n("weld", "端点をつなぐ距離", 0.01, 1e-9, 1e3, 0.01)
            ]
        ),
        K::NetForces => spec!(
            "物理",
            "ケーブル網の軸力",
            "「ケーブル網の形状探索」と同じ計算をして、線ごとの軸力を返します。折れ線は辺ごとに 1 つずつです（正が引張、負が圧縮、0 がゆるみ）。力の単位は荷重と同じです。",
            "axial force tension compression cable net 軸力 張力 反力 ケーブル",
            Number,
            [
                g("lines", "線（リスト）", D::Curve),
                ANCHORS,
                n("load", "節点ごとの下向き荷重", 1., -1e6, 1e6, 0.1),
                n("stiffness", "軸剛性（線ごと）", 1000., 1e-6, 1e12, 10.),
                n("rest_scale", "自然長の倍率（線ごと）", 1., 0.01, 10., 0.01),
                i("tension_only", "引張のみ（0/1）", 1., 0., 1.),
                i("iterations", "反復の上限", 2000., 1., 5000.),
                n(
                    "tolerance",
                    "許す不釣り合い（最大の力との比）",
                    1e-4,
                    1e-9,
                    0.1,
                    1e-5
                ),
                n("weld", "端点をつなぐ距離", 0.01, 1e-9, 1e3, 0.01)
            ]
        ),
        K::NetForceDensity => spec!(
            "物理",
            "力密度法",
            "線ごとの力密度（軸力÷長さ）から、釣り合う形を反復なしで直接求めます（Schek 1974）。力密度を大きくした線ほど短く張ります。",
            "force density method fdm schek form finding tension 力密度 張力構造 膜 ケーブル",
            Curve,
            [
                g("lines", "線（リスト）", D::Curve),
                ANCHORS,
                n("load", "節点ごとの下向き荷重", 1., -1e6, 1e6, 0.1),
                n("density", "力密度（線ごと）", 1., 1e-6, 1e9, 0.1),
                n("weld", "端点をつなぐ距離", 0.01, 1e-9, 1e3, 0.01)
            ]
        ),
        K::PanelPlanarize => spec!(
            "物理",
            "パネルの平面化",
            "閉じた折れ線のパネルを、角を共有したまま、なるべく元の形を保って平らにします（Shape-Up 法）。平らな板から切り出せる外装パネルに使います。許すずれに届かないときは、残ったずれの大きさを知らせます。",
            "planarize panel pq mesh shape-up kangaroo coplanar facade 平面化 平ら パネル ファサード",
            Curve,
            [
                g("panels", "パネルの輪郭（リスト）", D::Curve),
                ANCHORS,
                n("closeness", "元の形に引き戻す強さ", 0., 0., 1e3, 0.001),
                n("smoothness", "動きのなめらかさ", 0., 0., 1e3, 0.001),
                i("iterations", "反復の上限", 1000., 1., 5000.),
                n("tolerance", "許す平面からのずれ", 0.01, 1e-9, 1e3, 0.01),
                n("weld", "角をつなぐ距離", 0.01, 1e-9, 1e3, 0.01)
            ]
        ),
        K::MeshShrinkWrap => spec!(
            "メッシュ",
            "シュリンクラップ",
            "穴や重なりのあるメッシュをまとめて包み、閉じたメッシュを作ります。解像度より細かい形は丸まります。",
            "shrinkwrap wrap watertight repair remesh 包む 水密 修復 穴埋め",
            Mesh,
            [
                g("meshes", "メッシュ（リスト）", D::Mesh),
                i("resolution", "解像度", 48., 16., 64.),
                n("closing", "ふさぐ隙間の半径", 0., 0., 1e3, 0.1),
                n("offset", "外側へのオフセット", 0., -1e3, 1e3, 0.1)
            ]
        ),
        K::PhysHang => spec!(
            "物理",
            "逆吊り形状探索",
            "ネットを重力で吊り下げて、張力だけの形（懸垂線・テンション構造）を探します。「上下反転」を1にすると、圧縮だけで立つシェル（ガウディの逆さ吊り）になります。たるみは 荷重÷剛性 に比例します。",
            "hanging chain form finding catenary inverse hang tension 逆吊り 吊り 懸垂線 形状探索",
            Mesh,
            [
                MESH,
                ANCHORS,
                i("iterations", "反復", 800., 1., 5000.),
                n("load", "荷重", 1., 0., 1000., 0.1),
                n("stiffness", "ばね剛性", 1., 0.01, 100., 0.1),
                n("rest_scale", "自然長の倍率", 0., 0., 2., 0.05),
                i("pin_boundary", "境界を固定（0/1）", 1., 0., 1.),
                i("flip", "上下反転（0/1）", 1., 0., 1.)
            ]
        ),
        K::PhysSoapFilm => spec!(
            "物理",
            "ソープフィルム",
            "固定した縁（または固定点）を保ったまま面積が最小になる形に落ち着かせます（石けん膜）。「膨らみ」を正にすると法線方向に膨らむシャボン玉風になります。",
            "soap film minimal area surface bubble 石けん 面積最小 シャボン",
            Mesh,
            [
                MESH,
                ANCHORS,
                i("iterations", "反復", 300., 1., 5000.),
                n("strength", "1回の強さ", 0.5, 0.05, 1., 0.05),
                n("pressure", "膨らみ", 0., -5., 5., 0.01),
                i("pin_boundary", "境界を固定（0/1）", 1., 0., 1.)
            ]
        ),
        K::PhysSphereDrop => spec!(
            "物理",
            "剛体球の落下軌道",
            "球が重力で落ち、水平な床で跳ねるときの中心を折れ線で出力します。開始点は球の中心です。",
            "rapier parry rigid body sphere drop bounce 軌跡 球 落下 跳ね返り",
            Curve,
            [
                g("start", "開始点", D::Point),
                n("radius", "球半径 (mm)", 40., 1., 10000., 1.),
                n("floor_z", "床のZ (mm)", 0., -100000., 100000., 1.),
                n("speed_x", "X初速 (mm/s)", 300., -100000., 100000., 10.),
                n("restitution", "反発係数", 0.65, 0., 1., 0.05),
                n("duration", "計算時間 (秒)", 2., 0.05, 5., 0.05)
            ]
        ),
        K::PhysDrape => spec!(
            "物理",
            "衝突・布かぶせ",
            "布のようなメッシュを重力で落として、静止メッシュや床に被せます。頂点を球として移動経路を連続判定します。面や辺の自己衝突、初期貫通の解消、構造安全性は保証しません。",
            "collision drape cloth collide floor 衝突 布 かぶせ 床",
            Mesh,
            [
                MESH,
                ANCHORS,
                g("collider", "衝突形状", D::Mesh),
                i("iterations", "反復", 400., 1., 5000.),
                n("stiffness", "ばね剛性", 1., 0.01, 100., 0.1),
                n("rest_scale", "自然長の倍率", 1., 0., 2., 0.05),
                n("gravity", "重力（下向きの力）", 0.5, 0., 1000., 0.1),
                n("margin", "すき間", 0.2, 0.001, 100., 0.05),
                i("floor_on", "床を使う（0/1）", 0., 0., 1.),
                n("floor_z", "床の高さ", 0., -1e5, 1e5, 1.),
                i("pin_boundary", "境界を固定（0/1）", 0., 0., 1.)
            ]
        ),
        K::PhysMinimalSurface => spec!(
            "物理",
            "最小曲面",
            "閉じた曲線を縁にして、面積が最小の面（石けん膜の形）を作ります。曲線に張る円盤を作ってからソープフィルムで落ち着かせます。",
            "minimal surface plateau soap boundary 最小曲面 境界曲線 面積最小",
            Mesh,
            [
                g("curve", "境界曲線", D::Curve),
                i("rings", "分割の段数", 12., 2., 64.),
                i("iterations", "反復", 400., 1., 5000.),
                n("strength", "1回の強さ", 0.5, 0.05, 1., 0.05)
            ]
        ),
        K::PhysXpbdCloth => spec!(
            "物理",
            "XPBD 布・膜",
            "三角形メッシュの辺長と面積を拘束し、固定点・重力・床で形状を探索します。入力から指定フレームまで再計算します。曲げ剛性と自己衝突は未対応です。",
            "xpbd pbd cloth membrane kangaroo form finding 布 膜 張力 拘束",
            Mesh,
            [
                MESH,
                ANCHORS,
                i("frames", "フレーム数", 60., 1., 300.),
                i("iterations", "フレーム内反復", 12., 1., 128.),
                n("dt", "時間刻み（秒）", 0.01, 0.00001, 0.1, 0.001),
                n("gravity", "重力加速度（下向き）", 9.81, -1000., 1000., 0.1),
                n("damping", "減衰", 0.02, 0., 1., 0.01),
                n("stretch", "辺のコンプライアンス", 0.0001, 0., 1., 0.0001),
                n("area", "面積のコンプライアンス", 0.0001, 0., 1., 0.0001),
                i("pin_boundary", "境界を固定（0/1）", 0., 0., 1.),
                i("tension_only", "辺は引張のみ（0/1）", 0., 0., 1.),
                i("floor_enabled", "床を有効（0/1）", 0., 0., 1.),
                n("floor_z", "床の高さ", 0., -1e6, 1e6, 0.1),
                n("friction", "床の摩擦", 0.2, 0., 1., 0.01)
            ]
        ),
        K::MeshLoop => spec!(
            "立体",
            "Loop 細分化",
            "三角形メッシュをLoop法でなめらかに細分化します（1面が4面になります）。縁や折り目の辺は形を保ちます。",
            "weaverbird loop subdivision smooth subdivide 細分化 ループ",
            Mesh,
            [MESH, i("levels", "段数", 1., 1., 4.)]
        ),
        K::MeshSplitFaces => spec!(
            "立体",
            "面分割",
            "面を細かく割ります。モード0は各面を重心で3分割、モード1は長い辺を二分割して最大辺長以下にします（T字の継ぎ目は出ません）。形は変えません。",
            "weaverbird split faces centroid refine 面分割 重心 細かく",
            Mesh,
            [
                MESH,
                i("mode", "モード（0=重心 1=長い辺）", 0., 0., 1.),
                i("levels", "段数（モード0）", 1., 1., 4.),
                n("max_len", "最大辺長（モード1）", 10., 0.001, 1e5, 0.5)
            ]
        ),
        K::MeshTaubin => spec!(
            "立体",
            "平滑化（縮まない）",
            "Taubin法の平滑化。ならしと戻しを交互に行うので、普通の平滑化のように縮みません。縁を固定できます。",
            "taubin smooth shrink free 平滑化 スムース 縮まない",
            Mesh,
            [
                MESH,
                i("iterations", "反復", 10., 1., 200.),
                n("strength", "強さ", 0.5, 0.05, 0.9, 0.05),
                i("fix_boundary", "縁を固定（0/1）", 1., 0., 1.)
            ]
        ),
        K::MeshRemesh => spec!(
            "立体",
            "再メッシュ",
            "辺の長さがそろった三角形に作り直します（分割・縮約・辺の入れ替え・平滑化）。縁の頂点は動かさず、元の面に沿わせます。長さ0は今の平均を使います。",
            "remesh isotropic uniform quad remesher 再メッシュ 均一 三角形",
            Mesh,
            [
                MESH,
                n("edge_length", "目標の辺長（0=自動）", 0., 0., 1e5, 0.5),
                i("iterations", "反復", 5., 1., 10.)
            ]
        ),
        K::MeshFillHoles => spec!(
            "立体",
            "穴埋め",
            "単純な平面境界の穴を三角形でふさぎます。凹形状にも対応。大きい境界は残し、非平面・分岐・退化などはエラー。交差や意図した開口は未判定。",
            "fill holes cap close boundary 穴埋め 穴 ふさぐ",
            Mesh,
            [MESH, i("max_edges", "穴の最大辺数", 100., 3., 300.)]
        ),
        K::ManifoldMeshBoolean => spec!(
            "メッシュ",
            "閉メッシュのブーリアン",
            "閉メッシュ2個の和、差（AからBを引く）、積を作ります。面の向きをそろえてください。",
            "manifold mesh boolean union difference intersection 閉メッシュ 和 差 積",
            Mesh,
            [
                g("a", "メッシュA", D::Mesh),
                g("b", "メッシュB", D::Mesh),
                i("operation", "演算 (0:和 1:差 2:積)", 0., 0., 2.)
            ]
        ),
        K::MeshThicken => spec!(
            "立体",
            "厚み付け（シェル）",
            "面に厚みをつけて立体にします。縁には側面が付き、閉じたメッシュは中空のシェルになります。法線が外向きの面を想定し、急な曲がりでは自己交差に注意してください。",
            "thicken shell solidify thickness 厚み シェル 肉厚 中空",
            Mesh,
            [
                MESH,
                n("thickness", "厚み", 2., 0.001, 1000., 0.5),
                i("side", "向き（0=外 1=内 2=両側）", 2., 0., 2.)
            ]
        ),
        K::MeshOffset => spec!(
            "立体",
            "メッシュオフセット",
            "各頂点を法線方向に動かして面をずらします。正で外側、負で内側です。",
            "offset mesh inflate shrink オフセット 膨らませる",
            Mesh,
            [MESH, n("distance", "距離", 1., -1000., 1000., 0.1)]
        ),
        _ => spec!(
            "物理",
            "物理",
            "物理ノードではありません。",
            "physics",
            Mesh,
            [MESH]
        ),
    }
}

fn mesh<'a>(a: &[&'a Value], index: usize) -> Result<&'a Mesh, String> {
    match a.get(index) {
        Some(Value::Mesh(m)) => Ok(m),
        _ => Err("メッシュを接続してください。".into()),
    }
}
fn mesh_out(m: Mesh, stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    as_mesh(m, stop)
}

/// Item-wise nodes (mesh tools and the minimal surface).
pub fn run_item(kind: K, a: &[&Value], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    match kind {
        K::MeshLoop => mesh_out(
            mt::loop_subdivide(mesh(a, 0)?, num(a, 1)? as usize, stop)?,
            stop,
        ),
        K::MeshSplitFaces => {
            let m = mesh(a, 0)?;
            if num(a, 1)? >= 0.5 {
                mesh_out(mt::split_long_edges(m, num(a, 3)?, stop)?, stop)
            } else {
                mesh_out(mt::split_centroid(m, num(a, 2)? as usize, stop)?, stop)
            }
        }
        K::MeshTaubin => mesh_out(
            mt::taubin(
                mesh(a, 0)?,
                num(a, 1)? as usize,
                num(a, 2)?,
                num(a, 3)? != 0.,
                stop,
            )?,
            stop,
        ),
        K::MeshRemesh => mesh_out(
            mt::remesh(mesh(a, 0)?, num(a, 1)?, num(a, 2)? as usize, stop)?,
            stop,
        ),
        K::MeshFillHoles => mesh_out(
            mt::fill_holes(mesh(a, 0)?, num(a, 1)? as usize, stop)?,
            stop,
        ),
        K::ManifoldMeshBoolean => mesh_out(
            mt::manifold_boolean::apply(mesh(a, 0)?, mesh(a, 1)?, num(a, 2)?, stop)?,
            stop,
        ),
        K::MeshThicken => {
            let t = num(a, 1)?;
            let (outer, inner) = match num(a, 2)? as i64 {
                0 => (t, 0.),
                1 => (0., -t),
                _ => (t / 2., -t / 2.),
            };
            mesh_out(mt::thicken(mesh(a, 0)?, outer, inner, stop)?, stop)
        }
        K::MeshOffset => mesh_out(mt::offset(mesh(a, 0)?, num(a, 1)?, stop)?, stop),
        K::PhysSphereDrop => {
            let Some(Value::Point(start)) = a.first() else {
                return Err("球の中心の開始点を接続してください。".into());
            };
            let setup = rigid_drop::SphereDrop {
                start: *start,
                radius: num(a, 1)?,
                floor_z: num(a, 2)?,
                speed_x: num(a, 3)?,
                restitution: num(a, 4)?,
                duration: num(a, 5)?,
            };
            as_curve(rigid_drop::trajectory(setup, stop)?, false)
        }
        K::PhysMinimalSurface => {
            let Some(Value::Curve(c)) = a.first() else {
                return Err("閉じた曲線を接続してください。".into());
            };
            let disk = physics::disk_from_curve(&c.points, num(a, 1)? as usize, stop)?;
            mesh_out(
                physics::soap_film(&disk, &[], num(a, 2)? as usize, num(a, 3)?, 0., true, stop)?,
                stop,
            )
        }
        _ => Err("このノードはリスト評価が必要です。".into()),
    }
}

fn points(list: &[Value]) -> Vec<mt::P> {
    list.iter()
        .filter_map(|v| match v {
            Value::Point(p) => Some(*p),
            _ => None,
        })
        .collect()
}
fn setting(lists: &[&[Value]], index: usize) -> Result<f64, String> {
    lists
        .get(index)
        .and_then(|l| l.first())
        .ok_or("設定値がありません。")?
        .number()
}

/// Item `index` of a list whose last value repeats.
fn repeated(lists: &[&[Value]], list: usize, index: usize) -> Result<f64, String> {
    let values = lists.get(list).copied().unwrap_or(&[]);
    values
        .get(index)
        .or(values.last())
        .ok_or("設定値がありません。")?
        .number()
}

/// The corners of a straight line or polyline.
fn corners(value: &Value) -> Result<Vec<[f64; 3]>, String> {
    let Value::Curve(curve) = value else {
        return Err("線を接続してください。".into());
    };
    let mut points = match &curve.geometry {
        None => curve.points.clone(),
        Some(geometry) if geometry.as_nurbs().is_some_and(|c| c.degree() == 1) => geometry
            .breaks()
            .into_iter()
            .map(|t| geometry.point(t))
            .collect::<Result<_, _>>()?,
        Some(_) => return Err("直線か折れ線を接続してください。曲線は先に分割します。".into()),
    };
    if curve.closed && points.first() != points.last() {
        points.extend(points.first().copied());
    }
    Ok(points)
}

fn run_net(kind: K, lists: &[&[Value]], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    use crate::cable_net::{self as net, Member, Net, Settings};
    let curves = lists.first().copied().unwrap_or(&[]);
    let anchors = points(lists.get(1).copied().unwrap_or(&[]));
    if curves.is_empty() {
        return Ok(Vec::new());
    }
    let mut segments = Vec::new();
    let mut owner = Vec::new();
    for (index, value) in curves.iter().enumerate() {
        cancelled(stop)?;
        let line = corners(value)?;
        if line.len() < 2 {
            return Err(format!("{index} 番目の線に長さがありません。"));
        }
        for pair in line.windows(2) {
            segments.push((pair[0], pair[1]));
            owner.push(index);
        }
    }
    let direct = kind == K::NetForceDensity;
    let tolerance = setting(lists, if direct { 4 } else { 8 })?;
    let (vertices, ends) = net::weld(&segments, tolerance, stop)?;
    let missing = "固定点が線の端にありません。線の端点と同じ位置に置いてください。";
    let fixed = hold(&vertices, &anchors, tolerance, missing, stop)?;
    let load = [0., 0., -setting(lists, 2)?];
    let placed = if direct {
        let density = owner
            .iter()
            .map(|index| repeated(lists, 3, *index))
            .collect::<Result<Vec<_>, _>>()?;
        net::force_density(&vertices, &ends, &density, &fixed, load, stop)?
    } else {
        let members = ends
            .iter()
            .zip(&owner)
            .map(|(&(a, b), &index)| {
                let (p, q) = (vertices[a], vertices[b]);
                let length =
                    ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt();
                Ok(Member {
                    a,
                    b,
                    stiffness: repeated(lists, 3, index)?,
                    rest: length * repeated(lists, 4, index)?,
                })
            })
            .collect::<Result<_, String>>()?;
        let settings = Settings {
            load,
            tension_only: setting(lists, 5)? != 0.,
            iterations: setting(lists, 6)? as usize,
            tolerance: setting(lists, 7)?,
        };
        let points = vertices.clone();
        let solution = net::solve(&Net { points, members }, &fixed, &settings, stop)?;
        if !solution.converged {
            return Err(format!(
                "{} 回の反復では釣り合いませんでした（残った力 {:.3e}）。反復の上限を増やすか、荷重・剛性・固定点を見直してください。",
                solution.iterations, solution.residual
            ));
        }
        if kind == K::NetForces {
            return Ok(solution.forces.into_iter().map(Value::Number).collect());
        }
        solution.points
    };
    // One result per input curve, with the same corners.
    let mut out = Vec::with_capacity(curves.len());
    let mut start = 0;
    while start < ends.len() {
        cancelled(stop)?;
        let end = start + owner[start..].partition_point(|index| *index == owner[start]);
        let mut line = vec![placed[ends[start].0]];
        line.extend(ends[start..end].iter().map(|(_, b)| placed[*b]));
        let closed = matches!(&curves[owner[start]], Value::Curve(curve) if curve.closed);
        if closed {
            line.pop();
        }
        out.extend(as_curve(line, closed)?);
        start = end;
    }
    Ok(out)
}

/// Marks the vertex under each anchor as fixed.
fn hold(
    vertices: &[[f64; 3]],
    anchors: &[[f64; 3]],
    tolerance: f64,
    missing: &str,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<bool>, String> {
    let mut fixed = vec![false; vertices.len()];
    for anchor in anchors {
        cancelled(stop)?;
        let distance = |p: &[f64; 3]| {
            ((p[0] - anchor[0]).powi(2) + (p[1] - anchor[1]).powi(2) + (p[2] - anchor[2]).powi(2))
                .sqrt()
        };
        let nearest = (0..vertices.len())
            .min_by(|a, b| distance(&vertices[*a]).total_cmp(&distance(&vertices[*b])))
            .filter(|index| distance(&vertices[*index]) <= tolerance.max(1e-6))
            .ok_or(missing)?;
        fixed[nearest] = true;
    }
    Ok(fixed)
}

fn planarize(lists: &[&[Value]], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    use crate::shape_up::{Settings, planarize};
    let panels = lists.first().copied().unwrap_or(&[]);
    if panels.is_empty() {
        return Ok(Vec::new());
    }
    let mut sides = Vec::new();
    let mut counts = Vec::with_capacity(panels.len());
    for (index, value) in panels.iter().enumerate() {
        cancelled(stop)?;
        let outline = corners(value)?;
        if outline.len() < 4 || outline.first() != outline.last() {
            return Err(format!(
                "パネル {index} が閉じていません。閉じた折れ線を接続してください。"
            ));
        }
        sides.extend(outline.windows(2).map(|pair| (pair[0], pair[1])));
        counts.push(outline.len() - 1);
    }
    let tolerance = setting(lists, 6)?;
    let (vertices, ends) = crate::cable_net::weld(&sides, tolerance, stop)?;
    let mut faces = Vec::with_capacity(counts.len());
    let mut start = 0;
    for count in counts {
        faces.push(
            ends[start..start + count]
                .iter()
                .map(|(a, _)| *a as u32)
                .collect::<Vec<_>>(),
        );
        start += count;
    }
    let anchors = points(lists.get(1).copied().unwrap_or(&[]));
    let missing = "固定点がパネルの角にありません。角と同じ位置に置いてください。";
    let fixed = hold(&vertices, &anchors, tolerance, missing, stop)?;
    let settings = Settings {
        planarity: 1.,
        closeness: setting(lists, 2)?,
        smoothness: setting(lists, 3)?,
        iterations: setting(lists, 4)? as usize,
        tolerance: setting(lists, 5)?,
    };
    let solution = planarize(&vertices, &faces, &fixed, &settings, stop)?;
    if !solution.converged {
        return Err(format!(
            "{} 回の反復では平らになりませんでした（ずれ {:.3e} → {:.3e}）。「元の形に引き戻す強さ」を下げるか、反復の上限か許すずれを増やしてください。",
            solution.iterations, solution.before, solution.after
        ));
    }
    let mut out = Vec::with_capacity(faces.len());
    for face in &faces {
        cancelled(stop)?;
        let outline = face.iter().map(|v| solution.points[*v as usize]).collect();
        out.extend(as_curve(outline, true)?);
    }
    Ok(out)
}

fn shrink_wrap(lists: &[&[Value]], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    use crate::implicit::shrink_wrap::{WrapOptions, shrink_wrap};
    let meshes = lists
        .first()
        .copied()
        .unwrap_or(&[])
        .iter()
        .map(|value| match value {
            Value::Mesh(mesh) => Ok(mesh.as_ref()),
            _ => Err("メッシュを接続してください。".to_owned()),
        })
        .collect::<Result<Vec<_>, _>>()?;
    if meshes.is_empty() {
        return Ok(Vec::new());
    }
    let options = WrapOptions {
        resolution: setting(lists, 1)? as usize,
        closing_radius: setting(lists, 2)?,
        offset: setting(lists, 3)?,
        ..WrapOptions::default()
    };
    as_mesh(shrink_wrap(&meshes, &[], options, stop)?.mesh, stop)
}

/// List-wise physics nodes: every mesh of the first list is relaxed with the same anchors.
pub fn run_list(
    kind: K,
    lists: &[&[Value]],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    match kind {
        k if goals::is_goal(k) => return goals::run(k, lists, stop),
        K::NetRelax | K::NetForces | K::NetForceDensity => return run_net(kind, lists, stop),
        K::PanelPlanarize => return planarize(lists, stop),
        K::MeshShrinkWrap => return shrink_wrap(lists, stop),
        _ => {}
    }
    let meshes = lists.first().copied().unwrap_or(&[]);
    let anchors = points(lists.get(1).copied().unwrap_or(&[]));
    let collider = match lists.get(2).and_then(|l| l.first()) {
        Some(Value::Mesh(m)) if kind == K::PhysDrape => Some(m.as_ref()),
        _ => None,
    };
    let mut out = Vec::new();
    for value in meshes {
        cancelled(stop)?;
        let Value::Mesh(m) = value else {
            return Err("メッシュを接続してください。".into());
        };
        let result = match kind {
            K::PhysSpringRelax => {
                let cfg = Config {
                    iterations: setting(lists, 2)? as usize,
                    stiffness: setting(lists, 3)?,
                    rest_scale: setting(lists, 4)?,
                    gravity: setting(lists, 5)?,
                    tension_only: setting(lists, 7)? != 0.,
                    pin_boundary: setting(lists, 6)? != 0.,
                    floor: None,
                    margin: 0.,
                };
                physics::relax(m, &anchors, &cfg, None, stop)?
            }
            K::PhysHang => {
                let pin = setting(lists, 6)? != 0.;
                if anchors.is_empty() && !pin {
                    return Err("固定点を接続するか「境界を固定」を1にしてください。".into());
                }
                let cfg = Config {
                    iterations: setting(lists, 2)? as usize,
                    stiffness: setting(lists, 4)?,
                    rest_scale: setting(lists, 5)?,
                    gravity: setting(lists, 3)?,
                    tension_only: true,
                    pin_boundary: pin,
                    floor: None,
                    margin: 0.,
                };
                let hung = physics::relax(m, &anchors, &cfg, None, stop)?;
                if setting(lists, 7)? != 0. {
                    let top = physics::support_height(m, &anchors, pin, stop)?;
                    physics::mirror_z(&hung, top)
                } else {
                    hung
                }
            }
            K::PhysSoapFilm => physics::soap_film(
                m,
                &anchors,
                setting(lists, 2)? as usize,
                setting(lists, 3)?,
                setting(lists, 4)?,
                setting(lists, 5)? != 0.,
                stop,
            )?,
            K::PhysXpbdCloth => {
                let cfg = physics::cloth::ClothConfig {
                    frames: setting(lists, 2)? as usize,
                    settings: crate::xpbd::Settings {
                        iterations: setting(lists, 3)? as usize,
                        dt: setting(lists, 4)?,
                        gravity: [0.0, 0.0, -setting(lists, 5)?],
                        damping: setting(lists, 6)?,
                        floor: (setting(lists, 11)? != 0.).then_some(setting(lists, 12)?),
                        friction: setting(lists, 13)?,
                    },
                    stretch_compliance: setting(lists, 7)?,
                    area_compliance: setting(lists, 8)?,
                    pin_boundary: setting(lists, 9)? != 0.,
                    tension_only: setting(lists, 10)? != 0.,
                };
                physics::cloth::simulate(m, &anchors, cfg, stop)?
            }
            K::PhysDrape => {
                let cfg = Config {
                    iterations: setting(lists, 3)? as usize,
                    stiffness: setting(lists, 4)?,
                    rest_scale: setting(lists, 5)?,
                    gravity: setting(lists, 6)?,
                    tension_only: false,
                    pin_boundary: setting(lists, 10)? != 0.,
                    floor: (setting(lists, 8)? != 0.).then_some(setting(lists, 9)?),
                    margin: setting(lists, 7)?,
                };
                physics::relax(m, &anchors, &cfg, collider, stop)?
            }
            _ => return Err("物理ノードではありません。".into()),
        };
        out.extend(mesh_out(result, stop)?);
    }
    Ok(out)
}
