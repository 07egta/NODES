//! Plane stress / plane strain elasticity on T6 elements, as graph nodes.
//! Units: mm, N, MPa. A linear estimate, not a strength certification.
//! SPDX-License-Identifier: MIT OR Apache-2.0

pub mod solver;

use crate::continuum::{Material, Mode, constitutive};
use crate::engine::cancelled;
use crate::model::{DataType, InputSpec, Mesh, NodeKind as K, NodeSpec, Value, g, i, n};
use std::collections::BTreeMap;
use std::sync::Arc;

const MAX_CURVE_SEGMENTS: usize = 20_000;

const MESH: InputSpec = g("mesh", "平面メッシュ (XY, mm)", DataType::Mesh);
const FIXED: InputSpec = g("fixed", "固定する線", DataType::Curve);
const LOAD: InputSpec = g("load", "荷重をかける線", DataType::Curve);
const FX: InputSpec = n("fx", "荷重の合計 X (N)", 0., -1e9, 1e9, 1.);
const FY: InputSpec = n("fy", "荷重の合計 Y (N)", -10., -1e9, 1e9, 1.);
const YOUNG: InputSpec = n("young", "ヤング率 (MPa)", 3500., 1e-3, 1e7, 100.);
const POISSON: InputSpec = n("poisson", "ポアソン比", 0.35, -0.99, 0.499, 0.01);
const THICKNESS: InputSpec = n("thickness", "厚さ (mm)", 3., 1e-3, 1e5, 0.5);
const STRAIN: InputSpec = i("strain", "0: 平面応力 / 1: 平面ひずみ", 0., 0., 1.);
const REFINE: InputSpec = i("refine", "細分割の回数", 1., 0., 4.);
const TOLERANCE: InputSpec = n("tolerance", "線を拾う距離 (mm)", 0.01, 0., 1e3, 0.01);

static SHAPE: NodeSpec = NodeSpec {
    label: "平面FEA（変形形状）",
    category: "物理",
    description: "XY平面の三角形メッシュを6節点三角形で線形弾性解析し、変形後のメッシュを出力します（単位 mm・N・MPa）。固定する線と荷重をかける線は外周の辺に重ねます。線形の推定値で、強度は保証しません。",
    keywords: "FEA finite element plane stress strain 有限要素 応力 たわみ 変形 強度 解析",
    inputs: &[
        MESH,
        FIXED,
        LOAD,
        FX,
        FY,
        YOUNG,
        POISSON,
        THICKNESS,
        STRAIN,
        REFINE,
        TOLERANCE,
        n("scale", "変形の表示倍率", 1., 0., 1e6, 1.),
    ],
    output: DataType::Mesh,
};

static VALUES: NodeSpec = NodeSpec {
    label: "平面FEA（変位・応力）",
    category: "物理",
    description: "線形弾性解析の数値。順番: 最大変位 mm、最大ミーゼス応力 MPa、推定誤差 %（大きいときは細分割を増やす。実際の誤差より小さく出ることがあります）。「節点応力」が1なら続けて変形形状の頂点順のミーゼス応力。固定端の角では応力が分割とともに増え続けます。線形の推定値で、強度は保証しません。",
    keywords: "FEA finite element von mises 有限要素 ミーゼス 応力 変位 誤差 強度 解析",
    inputs: &[
        MESH,
        FIXED,
        LOAD,
        FX,
        FY,
        YOUNG,
        POISSON,
        THICKNESS,
        STRAIN,
        REFINE,
        TOLERANCE,
        i("nodal", "節点応力も出す (0/1)", 0., 0., 1.),
    ],
    output: DataType::Number,
};

pub fn is_kind(kind: K) -> bool {
    matches!(kind, K::FeaPlaneShape | K::FeaPlaneValues)
}

/// The curve inputs take every curve of a branch.
pub fn input_is_list(index: usize) -> bool {
    matches!(index, 1 | 2)
}

pub fn spec(kind: K) -> &'static NodeSpec {
    if kind == K::FeaPlaneShape {
        &SHAPE
    } else {
        &VALUES
    }
}

fn number(lists: &[&[Value]], index: usize, spec: &InputSpec) -> Result<f64, String> {
    let value = lists
        .get(index)
        .and_then(|v| v.first())
        .ok_or_else(|| format!("{}がありません。", spec.label))?
        .number()?;
    if !value.is_finite() || value < spec.min || value > spec.max {
        return Err(format!(
            "{}は {} 以上 {} 以下にしてください。",
            spec.label, spec.min, spec.max
        ));
    }
    if spec.integer && value.fract() != 0. {
        return Err(format!("{}は整数にしてください。", spec.label));
    }
    Ok(value)
}

struct Planar {
    points: Vec<[f64; 2]>,
    triangles: Vec<[usize; 3]>,
    z: f64,
}

/// Project a flat mesh to XY, merging coincident vertices and dropping unused
/// ones so that neighbouring triangles really share their edges.
fn planar(mesh: &Mesh, stop: &dyn Fn() -> bool) -> Result<Planar, String> {
    if mesh.triangles.is_empty() {
        return Err("解析するメッシュが空です。".into());
    }
    if mesh.triangles.len() > solver::MAX_ELEMENTS {
        return Err(format!(
            "三角形が多すぎます（上限 {}）。",
            solver::MAX_ELEMENTS
        ));
    }
    let mut ids = BTreeMap::new();
    let mut points = Vec::new();
    let mut triangles = Vec::with_capacity(mesh.triangles.len());
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for (t, triangle) in mesh.triangles.iter().enumerate() {
        if t & 511 == 0 {
            cancelled(stop)?;
        }
        let mut out = [0; 3];
        for (slot, &v) in out.iter_mut().zip(triangle) {
            let p = mesh
                .vertices
                .get(v as usize)
                .ok_or("三角形の頂点番号が範囲外です。")?;
            if p.iter().any(|x| !x.is_finite()) {
                return Err("メッシュに非有限の座標があります。".into());
            }
            low = std::array::from_fn(|k| low[k].min(p[k]));
            high = std::array::from_fn(|k| high[k].max(p[k]));
            // Adding zero turns -0 into +0.
            let key = [(p[0] + 0.).to_bits(), (p[1] + 0.).to_bits()];
            *slot = *ids.entry(key).or_insert_with(|| {
                points.push([p[0], p[1]]);
                points.len() - 1
            });
        }
        triangles.push(out);
    }
    let size = (high[0] - low[0]).max(high[1] - low[1]);
    if high[2] - low[2] > 1e-6 * size {
        return Err("メッシュは XY 平面に平行な平らな形にしてください。".into());
    }
    Ok(Planar {
        points,
        triangles,
        z: 0.5 * (low[2] + high[2]),
    })
}

fn segments(values: &[Value], what: &str) -> Result<Vec<[[f64; 2]; 2]>, String> {
    let mut out = Vec::new();
    for value in values {
        let Value::Curve(curve) = value else {
            return Err(format!("{what}には線（曲線）を接続してください。"));
        };
        let points = &curve.points;
        let close = usize::from(curve.closed && points.len() > 2);
        for k in 0..(points.len() + close).saturating_sub(1) {
            if out.len() >= MAX_CURVE_SEGMENTS {
                return Err(format!("{what}の分割が多すぎます。"));
            }
            let (a, b) = (points[k], points[(k + 1) % points.len()]);
            if a.iter().chain(&b).any(|v| !v.is_finite()) {
                return Err(format!("{what}に非有限の座標があります。"));
            }
            out.push([[a[0], a[1]], [b[0], b[1]]]);
        }
    }
    Ok(out)
}

fn near(p: [f64; 2], [a, b]: [[f64; 2]; 2], tolerance: f64) -> bool {
    let d = [b[0] - a[0], b[1] - a[1]];
    let length = d[0] * d[0] + d[1] * d[1];
    let t = if length > 0. {
        (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / length).clamp(0., 1.)
    } else {
        0.
    };
    (p[0] - a[0] - t * d[0]).hypot(p[1] - a[1] - t * d[1]) <= tolerance
}

/// Outline edges whose two ends and midpoint all lie on the given curves.
fn edges_on(
    mesh: &solver::Mesh6,
    lines: &[[[f64; 2]; 2]],
    tolerance: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<[usize; 3]>, String> {
    let mut out = Vec::new();
    for (k, &edge) in mesh.boundary.iter().enumerate() {
        if k & 63 == 0 {
            cancelled(stop)?;
        }
        if edge
            .iter()
            .all(|&v| lines.iter().any(|&s| near(mesh.points[v], s, tolerance)))
        {
            out.push(edge);
        }
    }
    Ok(out)
}

pub fn run(kind: K, lists: &[&[Value]], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    let spec = spec(kind);
    let at = |index: usize| number(lists, index, &spec.inputs[index]);
    let Some(Value::Mesh(source)) = lists.first().and_then(|v| v.first()) else {
        return Err("平面メッシュを接続してください。".into());
    };
    let fixed_lines = segments(lists.get(1).copied().unwrap_or(&[]), "固定する線")?;
    let load_lines = segments(lists.get(2).copied().unwrap_or(&[]), "荷重をかける線")?;
    let load = [at(3)?, at(4)?];
    let material = Material {
        young: at(5)?,
        poisson: at(6)?,
        thickness: at(7)?,
    };
    let mode = if at(8)? == 0. {
        Mode::PlaneStress
    } else {
        Mode::PlaneStrain
    };
    let refine = at(9)? as u32;
    let tolerance = at(10)?;
    let option = at(11)?;
    let d = constitutive(material, mode).map_err(|e| e.to_string())?;

    let Planar {
        mut points,
        mut triangles,
        z,
    } = planar(source, stop)?;
    solver::subdivide(&mut points, &mut triangles, refine, stop)?;
    let mesh = solver::build(&points, &triangles, stop)?;
    let dofs = 2 * mesh.points.len();
    let mut fixed = vec![None; dofs];
    let held = edges_on(&mesh, &fixed_lines, tolerance, stop)?;
    if held.is_empty() {
        return Err("固定する線がメッシュの外周の辺に重なっていません。".into());
    }
    for node in held.into_iter().flatten() {
        fixed[2 * node] = Some(0.);
        fixed[2 * node + 1] = Some(0.);
    }
    let mut force = vec![0.; dofs];
    if load != [0., 0.] {
        let loaded = edges_on(&mesh, &load_lines, tolerance, stop)?;
        let length = |edge: &[usize; 3]| {
            let (a, b) = (mesh.points[edge[0]], mesh.points[edge[2]]);
            (a[0] - b[0]).hypot(a[1] - b[1])
        };
        let total: f64 = loaded.iter().map(length).sum();
        if total <= 0. {
            return Err("荷重をかける線がメッシュの外周の辺に重なっていません。".into());
        }
        for edge in &loaded {
            let share = length(edge) / total;
            solver::add_edge_load(&mut force, *edge, load.map(|f| f * share));
        }
    }
    let solution = solver::solve(
        &solver::Model {
            mesh: &mesh,
            d,
            sigma_z: if mode == Mode::PlaneStrain {
                material.poisson
            } else {
                0.
            },
            thickness: material.thickness,
            fixed: &fixed,
            force: &force,
        },
        stop,
    )?;
    if kind == K::FeaPlaneShape {
        let vertices = mesh
            .points
            .iter()
            .zip(&solution.displacement)
            .map(|(p, u)| [p[0] + option * u[0], p[1] + option * u[1], z])
            .collect();
        let id = |v: usize| v as u32;
        let triangles = mesh
            .elements
            .iter()
            .flat_map(|&[a, b, c, ab, bc, ca]| {
                [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]].map(|t| t.map(id))
            })
            .collect();
        return Ok(vec![Value::Mesh(Arc::new(Mesh {
            vertices,
            triangles,
        }))]);
    }
    let max_displacement = solution
        .displacement
        .iter()
        .fold(0f64, |m, u| m.max(u[0].hypot(u[1])));
    let max_stress = solution.von_mises.iter().fold(0f64, |m, &s| m.max(s));
    let mut values = vec![max_displacement, max_stress, solution.error_percent];
    if option == 1. {
        if values.len() + solution.von_mises.len() > crate::model::MAX_ITEMS {
            return Err(
                "節点が多すぎて節点応力を出力できません。細分割を減らしてください。".into(),
            );
        }
        values.extend(solution.von_mises);
    }
    Ok(values.into_iter().map(Value::Number).collect())
}
