//! A goal is a framed list of native immutable values: a small versioned
//! header, the subject geometry, then scalar settings and optional targets.
//! This preserves exact curves, Arc sharing, weight limits and old projects.
//! No persistent registry or pointer IDs. Revalidate after every list edit.
use super::*;
use crate::goal_solver::{Goal, Rule, Settings, solve};
use crate::mesh_tools::Stop;
use crate::model::{InputSpec, MAX_ITEMS, Tree};

const SHAPE: InputSpec = g("shape", "点列・折れ線・メッシュ", D::Geometry);
const PATH: InputSpec = g("shape", "点列または折れ線", D::Geometry);
const STRENGTH: InputSpec = n("strength", "強さ", 1., 1e-8, 1e9, 0.1);
const RESULT: InputSpec = g("result", "ソルバーの結果", D::Any);
const HEADER: &str = "NODES.goal/1 ";
const BAD: &str = "ゴールが壊れています。ゴールを結合して、そのままソルバーに接続してください。";
const INFO: &str = "ソルバーの結果をそのまま接続してください。";
const WARN: &str = "未収束";

macro_rules! goal {
    ($label:literal,$hint:literal,$keywords:literal,[$($input:expr),*])=>{
        spec!("物理",$label,$hint,$keywords,Any,[$($input,)*STRENGTH])
    }
}

pub(super) fn spec(k: K) -> &'static NodeSpec {
    match k {
        K::GoalAnchor => goal!(
            "ゴール・固定点",
            "固定は移動量を加えた位置に厳密に固定。固定を0にすると強さに応じて引き戻します。",
            "anchor pin goal solver 固定点 拘束",
            [
                SHAPE,
                i("hard", "固定（1）・ばね（0）", 1., 0., 1.),
                n("dx", "移動 X", 0., -1e9, 1e9, 1.),
                n("dy", "移動 Y", 0., -1e9, 1e9, 1.),
                n("dz", "移動 Z", 0., -1e9, 1e9, 1.)
            ]
        ),
        K::GoalLength => goal!(
            "ゴール・長さとばね",
            "各辺を指定長または範囲に引き戻すばね。長さ−1は元の長さ、上限−1は指定長。弾性を1にすると伸びを許し、力の釣り合いで判定します。",
            "goal spring length range elastic 長さ ばね 範囲",
            [
                SHAPE,
                n("length", "長さ・下限", -1., -1., 1e9, 0.1),
                n("max", "上限", -1., -1., 1e9, 0.1),
                i("elastic", "弾性を許す（0/1）", 0., 0., 1.)
            ]
        ),
        K::GoalAngle => goal!(
            "ゴール・角度",
            "3点の中央の角度を指定値に近づけます。",
            "goal angle 角度",
            [PATH, n("angle", "角度（度）", 90., 0., 180., 1.)]
        ),
        K::GoalHinge => goal!(
            "ゴール・折り角",
            "先頭2点を軸に、3点目から4点目への符号付き角度を近づけます。平らな板は±180度。",
            "goal hinge fold dihedral 折り角 ヒンジ",
            [PATH, n("angle", "折り角（度）", 90., -180., 180., 1.)]
        ),
        K::GoalCoplanar => goal!(
            "ゴール・同一平面",
            "点列または折れ線ごとの頂点を近似平面に近づけます。",
            "goal coplanar 同一平面",
            [PATH]
        ),
        K::GoalCocircular => goal!(
            "ゴール・同一円",
            "点列または折れ線ごとの頂点を近似円の円周に近づけます。",
            "goal cocircular 同一円 円周",
            [PATH]
        ),
        K::GoalEqualLength => goal!(
            "ゴール・等長",
            "入力全体で辺の長さをそろえます。",
            "goal equal length 等長",
            [SHAPE]
        ),
        K::GoalOnCurve => goal!(
            "ゴール・曲線上",
            "各点を指定した曲線の最近点に近づけます。",
            "goal on curve 曲線上",
            [SHAPE, g("target", "目標曲線", D::Curve)]
        ),
        K::GoalOnPlane => goal!(
            "ゴール・平面上",
            "各点を指定した平面に近づけます。",
            "goal on plane 平面上",
            [SHAPE, g("target", "目標平面", D::Plane)]
        ),
        K::GoalOnMesh => goal!(
            "ゴール・メッシュ上",
            "各点を指定したメッシュの表面に近づけます。",
            "goal on mesh メッシュ上",
            [SHAPE, g("target", "目標メッシュ", D::Mesh)]
        ),
        K::GoalLoad => goal!(
            "ゴール・荷重",
            "各点に指定方向の力を加えます。成分に強さを掛けます。",
            "goal load force gravity 荷重 重力",
            [
                SHAPE,
                n("x", "力 X", 0., -1e9, 1e9, 0.1),
                n("y", "力 Y", 0., -1e9, 1e9, 0.1),
                n("z", "力 Z", -1., -1e9, 1e9, 0.1)
            ]
        ),
        K::GoalPressure => goal!(
            "ゴール・圧力",
            "変形後の各三角形の法線方向に、面積×圧力×強さの力を加えます。",
            "goal pressure inflate 圧力",
            [MESH, n("pressure", "面圧", 1., -1e9, 1e9, 0.1)]
        ),
        K::GoalSmooth => goal!(
            "ゴール・平滑化",
            "各頂点を両隣の中点に近づけます。開いた線の端に条件を置くには固定点を追加します。",
            "goal smooth laplacian 平滑化",
            [PATH]
        ),
        K::GoalSpheres => goal!(
            "ゴール・球の衝突",
            "各点を中心とする同じ半径の球を、互いに重ならないよう離します。",
            "goal sphere collision packing 球 衝突 充填",
            [SHAPE, n("radius", "半径", 1., 1e-9, 1e9, 0.1)]
        ),
        K::GoalFloor => goal!(
            "ゴール・床",
            "指定の高さより低い点を引き上げます。球には中心が取れる最低高さを指定します。",
            "goal floor ground 床",
            [SHAPE, n("z", "最低高さ", 0., -1e9, 1e9, 0.1)]
        ),
        K::GoalBox => goal!(
            "ゴール・箱の内側",
            "点を直方体の中に戻します。球には中心が取れる範囲を指定します。",
            "goal boundary box 境界 箱",
            [
                SHAPE,
                n("xmin", "最小 X", -10., -1e9, 1e9, 1.),
                n("ymin", "最小 Y", -10., -1e9, 1e9, 1.),
                n("zmin", "最小 Z", 0., -1e9, 1e9, 1.),
                n("xmax", "最大 X", 10., -1e9, 1e9, 1.),
                n("ymax", "最大 Y", 10., -1e9, 1e9, 1.),
                n("zmax", "最大 Z", 10., -1e9, 1e9, 1.)
            ]
        ),
        K::GoalPlanarQuad => goal!(
            "ゴール・四角形の平面化",
            "四隅を近似平面に近づけます。共有する角はソルバーで結合します。",
            "goal planar quad panel facade 平面化 四角形",
            [PATH]
        ),
        K::GoalDevelopable => goal!(
            "ゴール・可展頂点",
            "中心点、周囲の点を巡回順に入力。中心の角度の和を360度に近づける局所条件です。",
            "goal developable angle defect 可展 頂点",
            [PATH]
        ),
        K::GoalCombine => spec!(
            "物理",
            "ゴールを結合",
            "同じ枝のゴールを順にまとめます。さらに結合してソルバーにつなげます。",
            "goal combine merge 結合",
            Any,
            [g("a", "ゴール A", D::Any), g("b", "ゴール B", D::Any)]
        ),
        K::GoalSolver => spec!(
            "物理",
            "ソルバー",
            "同じ枝のゴールを同時に解きます。固定以外は強さ付き。結果を「解の点」「解の残差」などにつなぎます。",
            "goal solver constraint projective dynamics kangaroo 物理 制約 形状探索 ソルバー",
            Any,
            [
                g("goals", "ゴール（結合可）", D::Any),
                i("iterations", "反復の上限", 500., 1., 5000.),
                n("tolerance", "許容差", 1e-5, 1e-10, 1e3, 1e-5),
                n("weld", "点の結合距離", 1e-6, 0., 1e6, 1e-6)
            ]
        ),
        K::SolverPoints => spec!(
            "物理",
            "解の点",
            "結合後の点を初出順に返します。",
            "solver points 解 点",
            Point,
            [RESULT]
        ),
        K::SolverCurves => spec!(
            "物理",
            "解の曲線",
            "解いた折れ線を返します。",
            "solver curves 解 曲線",
            Curve,
            [RESULT]
        ),
        K::SolverMeshes => spec!(
            "物理",
            "解のメッシュ",
            "入力の三角形の接続を保った解のメッシュです。",
            "solver mesh 解 メッシュ",
            Mesh,
            [RESULT]
        ),
        K::SolverResiduals => spec!(
            "物理",
            "解の残差",
            "ゴールごとの最大のずれを結合順に返します。角度はラジアン、荷重と圧力は力の不釣り合い。",
            "solver residual error 解 残差",
            Number,
            [RESULT]
        ),
        K::SolverIterations => spec!(
            "物理",
            "解の反復数",
            "実際に更新した回数です。",
            "solver iterations 反復 回数",
            Number,
            [RESULT]
        ),
        K::SolverConverged => spec!(
            "物理",
            "解の収束",
            "許容差を満たせば1、満たさなければ0です。",
            "solver convergence 収束",
            Number,
            [RESULT]
        ),
        K::SolverReport => spec!(
            "物理",
            "解の診断",
            "収束状況、力の不釣り合い、未収束なら残差の大きいゴールを表示します。",
            "solver warning report 診断 警告",
            Text,
            [RESULT]
        ),
        _ => unreachable!(),
    }
}

pub(super) fn is_goal(k: K) -> bool {
    KINDS.contains(&k)
}
pub(super) const KINDS: &[K] = &[
    K::GoalAnchor,
    K::GoalLength,
    K::GoalAngle,
    K::GoalHinge,
    K::GoalCoplanar,
    K::GoalCocircular,
    K::GoalEqualLength,
    K::GoalOnCurve,
    K::GoalOnPlane,
    K::GoalOnMesh,
    K::GoalLoad,
    K::GoalPressure,
    K::GoalSmooth,
    K::GoalSpheres,
    K::GoalFloor,
    K::GoalBox,
    K::GoalPlanarQuad,
    K::GoalDevelopable,
    K::GoalCombine,
    K::GoalSolver,
    K::SolverPoints,
    K::SolverCurves,
    K::SolverMeshes,
    K::SolverResiduals,
    K::SolverIterations,
    K::SolverConverged,
    K::SolverReport,
];

fn check(k: K, index: usize, v: &Value) -> Result<(), String> {
    let spec = &spec(k).inputs[index];
    if !spec.kind.accepts(v.kind()) {
        return Err(format!("「{}」の種類が違います。", spec.label));
    }
    if spec.kind == D::Number {
        let x = v.number()?;
        if !(spec.min..=spec.max).contains(&x) || (spec.integer && x.fract() != 0.) {
            return Err(format!("「{}」の値が範囲外です。", spec.label));
        }
    }
    Ok(())
}

fn build(k: K, shape: &[Value], args: &[Value], stop: Stop) -> Result<Goal, String> {
    if shape.is_empty() || args.len() + 1 != spec(k).inputs.len() {
        return Err(BAD.into());
    }
    for (j, v) in args.iter().enumerate() {
        check(k, j + 1, v)?;
    }
    let number = |j: usize| args.get(j).ok_or(BAD)?.number();
    let vector =
        |j: usize| -> Result<_, String> { Ok([number(j)?, number(j + 1)?, number(j + 2)?]) };
    let rule = match k {
        K::GoalAnchor => Rule::Anchor {
            hard: number(0)? == 1.,
            offset: vector(1)?,
        },
        K::GoalLength => Rule::Length {
            min: number(0)?,
            max: if number(1)? == -1. {
                number(0)?
            } else {
                number(1)?
            },
            elastic: number(2)? == 1.,
        },
        K::GoalAngle => Rule::Angle(number(0)?),
        K::GoalHinge => Rule::Hinge(number(0)?),
        K::GoalCoplanar => Rule::Coplanar,
        K::GoalCocircular => Rule::Cocircular,
        K::GoalEqualLength => Rule::EqualLength,
        K::GoalOnCurve => {
            let Value::Curve(c) = &args[0] else {
                return Err(BAD.into());
            };
            Rule::OnCurve(c.clone())
        }
        K::GoalOnPlane => {
            let Value::Plane(p) = args[0] else {
                return Err(BAD.into());
            };
            Rule::OnPlane(p)
        }
        K::GoalOnMesh => {
            let Value::Mesh(m) = &args[0] else {
                return Err(BAD.into());
            };
            Rule::OnMesh(m.clone())
        }
        K::GoalLoad => Rule::Load(vector(0)?),
        K::GoalPressure => Rule::Pressure(number(0)?),
        K::GoalSmooth => Rule::Smooth,
        K::GoalSpheres => Rule::Spheres(number(0)?),
        K::GoalFloor => Rule::Floor(number(0)?),
        K::GoalBox => Rule::Box {
            min: vector(0)?,
            max: vector(3)?,
        },
        K::GoalPlanarQuad => Rule::PlanarQuad,
        K::GoalDevelopable => Rule::Developable,
        _ => return Err(BAD.into()),
    };
    let mut goal = Goal {
        rule,
        strength: args.last().ok_or(BAD)?.number()?,
        points: vec![],
        paths: vec![],
        triangles: vec![],
    };
    for (j, v) in shape.iter().enumerate() {
        mt::tick(j, stop)?;
        check(k, 0, v)?;
        if v.kind() != shape[0].kind() {
            return Err("ゴールごとに入力形状の種類をそろえてください。".into());
        }
        match v {
            Value::Point(p) => goal.points.push(*p),
            Value::Curve(_) => {
                let p = corners(v)?;
                let start = goal.points.len();
                goal.points.extend(p);
                goal.paths.push((start..goal.points.len()).collect());
            }
            Value::Mesh(m) if shape.len() == 1 => {
                mt::raw_check(m, stop)?;
                goal.points.clone_from(&m.vertices);
                goal.triangles.clone_from(&m.triangles);
            }
            _ => return Err("点列、折れ線のリスト、またはメッシュ1個を接続してください。".into()),
        }
        if goal.points.len() > 160_000 {
            return Err("ゴールの頂点数が多すぎます。".into());
        }
    }
    goal.validate(stop)?;
    Ok(goal)
}

fn decode(mut data: &[Value], stop: Stop) -> Result<Vec<Goal>, String> {
    let mut goals = Vec::new();
    while !data.is_empty() {
        cancelled(stop)?;
        let Some(Value::Text(h)) = data.first() else {
            return Err(BAD.into());
        };
        let (kind, n): (K, usize) =
            serde_json::from_str(h.strip_prefix(HEADER).ok_or(BAD)?).map_err(|_| BAD)?;
        if !is_goal(kind) || n == 0 || n > MAX_ITEMS {
            return Err(BAD.into());
        }
        let end = n + spec(kind).inputs.len();
        let packet = data.get(1..end).ok_or(BAD)?;
        let (shape, args) = packet.split_at(n);
        goals.push(build(kind, shape, args, stop)?);
        data = &data[end..];
    }
    if goals.is_empty() {
        return Err(BAD.into());
    }
    Ok(goals)
}

fn read(k: K, values: &[Value]) -> Result<Vec<Value>, String> {
    let [
        items @ ..,
        Value::Number(iter),
        Value::Number(ok),
        Value::Text(msg),
    ] = values
    else {
        return Err(INFO.into());
    };
    if !msg.starts_with(WARN) && !msg.starts_with("収束（") {
        return Err(INFO.into());
    }
    Ok(match k {
        K::SolverIterations => vec![Value::Number(*iter)],
        K::SolverConverged => vec![Value::Number(*ok)],
        K::SolverReport => vec![Value::Text(msg.clone())],
        _ => items
            .iter()
            .filter(|v| v.kind() == spec(k).output)
            .cloned()
            .collect(),
    })
}

pub(super) fn run(k: K, lists: &[&[Value]], stop: Stop) -> Result<Vec<Value>, String> {
    if lists.len() != spec(k).inputs.len() {
        return Err(BAD.into());
    }
    let data = lists[0];
    match k {
        K::GoalCombine => {
            if data.len() + lists[1].len() > MAX_ITEMS {
                return Err("ゴールが多すぎます。".into());
            }
            for list in lists {
                if !matches!(list.first(),Some(Value::Text(s)) if s.starts_with(HEADER)) {
                    return Err(BAD.into());
                }
            }
            Ok(lists.concat())
        }
        K::GoalSolver => {
            for (j, list) in lists.iter().enumerate().skip(1) {
                check(k, j, list.first().ok_or(BAD)?)?;
            }
            let settings = Settings {
                iterations: setting(lists, 1)? as usize,
                tolerance: setting(lists, 2)?,
                weld: setting(lists, 3)?,
            };
            let s = solve(&decode(data, stop)?, settings, stop)?;
            let mut out: Vec<_> = s.points.iter().copied().map(Value::Point).collect();
            for path in s.paths {
                cancelled(stop)?;
                let closed = path.first() == path.last();
                out.extend(as_curve(
                    path[..path.len() - usize::from(closed)]
                        .iter()
                        .map(|&i| s.points[i])
                        .collect(),
                    closed,
                )?);
            }
            for mesh in s.meshes {
                out.extend(as_mesh(mesh, stop)?);
            }
            out.extend(s.residuals.into_iter().map(Value::Number));
            out.push(Value::Number(s.iterations as f64));
            out.push(Value::Number(if s.converged { 1. } else { 0. }));
            let report = s.warning.unwrap_or_else(|| {
                format!(
                    "収束（{}回、力の不釣り合い {:.3e}）",
                    s.iterations, s.imbalance
                )
            });
            out.push(Value::Text(report.into()));
            Ok(out)
        }
        K::SolverPoints
        | K::SolverCurves
        | K::SolverMeshes
        | K::SolverResiduals
        | K::SolverIterations
        | K::SolverConverged
        | K::SolverReport => read(k, data),
        _ => {
            let args: Vec<_> = lists[1..]
                .iter()
                .map(|l| l.first().cloned().ok_or(BAD))
                .collect::<Result<_, _>>()?;
            build(k, data, &args, stop)?;
            let json = serde_json::to_string(&(k, data.len())).map_err(|_| BAD)?;
            let mut out = vec![Value::Text(format!("{HEADER}{json}").into())];
            out.extend_from_slice(data);
            out.extend(args);
            Ok(out)
        }
    }
}

pub(crate) fn warning(tree: &Tree) -> Option<String> {
    tree.branches.values().find_map(|v| match v.last() {
        Some(Value::Text(s)) if s.starts_with(WARN) => Some(s.to_string()),
        _ => None,
    })
}
