//! Implicit fields: graded TPMS lattices and signed-distance blends, polygonised with
//! the same marching tetrahedra as the gyroid node.
//! Formulas are the standard textbook trigonometric level-set approximations written
//! from the mathematics; no external code or published implementation was used.
use crate::engine::{as_mesh, cancelled, finite_point, num};
use crate::model::{DataType, MAX_TRIANGLES, MAX_VERTICES, Mesh, NodeKind, NodeSpec, Value, i, n};
use crate::nodes_shape::{CUBE_CORNERS, CUBE_TETS, Lattice, march_tet, scalar_grid::ScalarGridAxes};
use std::collections::HashMap;
use std::f64::consts::TAU;

const MAX_RES: usize = 64;

static TPMS_LATTICE: NodeSpec = NodeSpec {
    label: "TPMS 格子（傾斜）",
    category: "立体",
    description: "三重周期極小曲面（0:ジャイロイド 1:シュワルツP 2:ダイヤモンド 3:ノイビウス 4:IWP）の壁を、箱または円柱の中に閉じた立体として作ります。壁の太さを下面から上面へ変えて密度を傾斜させられます。箱は XY の中心が原点、底面 Z=0。",
    keywords: "tpms implicit field lattice graded gradient schwarz diamond neovius iwp 陰関数 格子 傾斜 密度 極小曲面 インフィル",
    inputs: &[
        i("kind", "種類 (0〜4)", 0., 0., 4.),
        i("envelope", "外形 (0:箱 1:円柱)", 0., 0., 1.),
        n("width", "幅 (X)", 40., 1., 400., 1.),
        n("depth", "奥行 (Y)", 40., 1., 400., 1.),
        n("height", "高さ (Z)", 40., 1., 400., 1.),
        n("cell", "単位の大きさ", 12., 1., 200., 0.5),
        n("thickness_bottom", "下面の壁の太さ", 0.2, 0.02, 1., 0.01),
        n("thickness_top", "上面の壁の太さ", 0.5, 0.02, 1., 0.01),
        i("resolution", "分解能（最大 64）", 40., 8., 64.),
    ],
    output: DataType::Mesh,
};

static IMPLICIT_BLEND: NodeSpec = NodeSpec {
    label: "陰関数ブレンド",
    category: "立体",
    description: "2 つの基本形（0:球 1:箱 2:トーラス 3:円柱）を距離場で合成して滑らかなメッシュにします。演算は 0:和 1:なめらかな和 2:差 3:共通 4:なめらかな差。「共通を丸める」を 1 にすると演算 3 の角が内側になめらかになります。B は A からずらした位置に置きます。",
    keywords: "implicit sdf signed distance blend smooth union rounded intersection metaball boolean 陰関数 距離場 ブレンド なめらか 合成 メタボール",
    inputs: &[
        i("shape_a", "A の形 (0〜3)", 0., 0., 3.),
        n("size_a", "A の大きさ", 20., 1., 200., 1.),
        i("shape_b", "B の形 (0〜3)", 0., 0., 3.),
        n("size_b", "B の大きさ", 15., 1., 200., 1.),
        n("offset_x", "B のずれ X", 22., -300., 300., 1.),
        n("offset_y", "B のずれ Y", 0., -300., 300., 1.),
        n("offset_z", "B のずれ Z", 0., -300., 300., 1.),
        i("operation", "演算 (0〜4)", 1., 0., 4.),
        n("blend", "なめらかさ", 8., 0.1, 100., 0.5),
        i("resolution", "分解能（最大 64）", 40., 12., 64.),
        i("round_intersection", "共通を丸める (0/1)", 0., 0., 1.),
    ],
    output: DataType::Mesh,
};

pub(crate) fn is_kind(kind: NodeKind) -> bool {
    matches!(kind, NodeKind::TpmsLattice | NodeKind::ImplicitBlend)
}

pub(crate) fn spec(kind: NodeKind) -> &'static NodeSpec {
    match kind {
        NodeKind::TpmsLattice => &TPMS_LATTICE,
        _ => &IMPLICIT_BLEND,
    }
}

pub(crate) fn estimate(kind: NodeKind, args: &[&Value]) -> Result<(usize, usize), String> {
    let res = num(args, if kind == NodeKind::TpmsLattice { 8 } else { 9 })?;
    let r = (res.max(0.) as usize).min(MAX_RES + 8).saturating_add(2);
    Ok((r.saturating_mul(r).saturating_mul(r), 1))
}

pub(crate) fn run(
    kind: NodeKind,
    a: &[&Value],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(cancel)?;
    let mesh = match kind {
        NodeKind::TpmsLattice => tpms_lattice(a, cancel)?,
        _ => implicit_blend(a, cancel)?,
    };
    as_mesh(mesh, cancel)
}

fn positive(x: f64) -> bool {
    x.is_finite() && x > 0.
}

fn resolution(value: f64, low: usize) -> Result<usize, String> {
    let r = value.round();
    if !r.is_finite() || r < low as f64 || r > MAX_RES as f64 {
        return Err(format!("分解能は {low} 〜 {MAX_RES} にしてください。"));
    }
    Ok(r as usize)
}

/// Normalised TPMS level-set value; roughly within [-1, 1].
pub(crate) fn tpms_value(kind: u8, x: f64, y: f64, z: f64) -> f64 {
    let (sx, sy, sz) = (x.sin(), y.sin(), z.sin());
    let (cx, cy, cz) = (x.cos(), y.cos(), z.cos());
    match kind {
        0 => (sx * cy + sy * cz + sz * cx) / 1.5,
        1 => (cx + cy + cz) / 3.,
        2 => (sx * sy * sz + sx * cy * cz + cx * sy * cz + cx * cy * sz) / 1.5,
        3 => (3. * (cx + cy + cz) + 4. * cx * cy * cz) / 13.,
        _ => {
            (2. * (cx * cy + cy * cz + cz * cx)
                - ((2. * x).cos() + (2. * y).cos() + (2. * z).cos()))
                / 3.
        }
    }
}

fn tpms_lattice(a: &[&Value], cancel: &dyn Fn() -> bool) -> Result<Mesh, String> {
    let tpms = num(a, 0)?.round().clamp(0., 4.) as u8;
    let cylinder = num(a, 1)? >= 0.5;
    let size = [num(a, 2)?, num(a, 3)?, num(a, 4)?];
    let cell = num(a, 5)?;
    let (t0, t1) = (num(a, 6)?, num(a, 7)?);
    let res = resolution(num(a, 8)?, 8)?;
    if size.iter().any(|s| !positive(*s)) || !positive(cell) {
        return Err("寸法と単位の大きさは正の数にしてください。".into());
    }
    let k = TAU / cell;
    let half = [size[0] / 2., size[1] / 2., size[2] / 2.];
    let radius = half[0].min(half[1]);
    let field = move |p: [f64; 3]| -> f64 {
        let f = tpms_value(tpms, k * p[0], k * p[1], k * p[2]);
        let s = (p[2] / size[2]).clamp(0., 1.);
        let t = t0 + (t1 - t0) * s;
        let outside = if cylinder {
            (p[0].hypot(p[1]) - radius).max((p[2] - half[2]).abs() - half[2])
        } else {
            (p[0].abs() - half[0])
                .max(p[1].abs() - half[1])
                .max((p[2] - half[2]).abs() - half[2])
        };
        (f.abs() - t).max(outside)
    };
    let mesh = polygonise([-half[0], -half[1], 0.], size, res, field, cancel)?;
    if mesh.triangles.is_empty() {
        return Err("壁が見つかりません。太さや単位の大きさを変えてください。".into());
    }
    Ok(mesh)
}

/// Signed distance to a primitive of the given kind and size, centred on the origin.
pub(crate) fn sdf(shape: u8, size: f64, p: [f64; 3]) -> f64 {
    match shape {
        0 => (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt() - size,
        1 => {
            let q = [p[0].abs() - size, p[1].abs() - size, p[2].abs() - size];
            let outer = (q[0].max(0.).powi(2) + q[1].max(0.).powi(2) + q[2].max(0.).powi(2)).sqrt();
            outer + q[0].max(q[1]).max(q[2]).min(0.)
        }
        2 => {
            let ring = p[0].hypot(p[1]) - size;
            ring.hypot(p[2]) - size * 0.3
        }
        _ => {
            let dx = p[0].hypot(p[1]) - size;
            let dz = p[2].abs() - size;
            dx.max(dz).min(0.) + dx.max(0.).hypot(dz.max(0.))
        }
    }
}

/// Half extent of the cube that contains a primitive.
fn reach(shape: u8, size: f64) -> f64 {
    if shape == 2 { size * 1.3 } else { size }
}

fn smooth_min(a: f64, b: f64, k: f64) -> f64 {
    let h = (k - (a - b).abs()).max(0.) / k;
    a.min(b) - h * h * k / 4.
}

fn implicit_blend(a: &[&Value], cancel: &dyn Fn() -> bool) -> Result<Mesh, String> {
    let shape_a = num(a, 0)?.round().clamp(0., 3.) as u8;
    let size_a = num(a, 1)?;
    let shape_b = num(a, 2)?.round().clamp(0., 3.) as u8;
    let size_b = num(a, 3)?;
    let off = [num(a, 4)?, num(a, 5)?, num(a, 6)?];
    let op = num(a, 7)?.round().clamp(0., 4.) as u8;
    // Appended opt-in keeps the numeric operation selector and old graphs stable.
    let round_intersection = op == 3 && a.len() > 10 && num(a, 10)? >= 0.5;
    let blend = num(a, 8)?;
    let res = resolution(num(a, 9)?, 12)?;
    if !positive(size_a) || !positive(size_b) || !positive(blend) {
        return Err("大きさとなめらかさは正の数にしてください。".into());
    }
    let (ra, rb) = (reach(shape_a, size_a), reach(shape_b, size_b));
    let pad = blend + 0.1 * (ra + rb);
    let mut lo = [0.; 3];
    let mut size = [0.; 3];
    for c in 0..3 {
        let min = (-ra).min(off[c] - rb) - pad;
        let max = ra.max(off[c] + rb) + pad;
        lo[c] = min;
        size[c] = max - min;
    }
    let field = move |p: [f64; 3]| -> f64 {
        let da = sdf(shape_a, size_a, p);
        let db = sdf(
            shape_b,
            size_b,
            [p[0] - off[0], p[1] - off[1], p[2] - off[2]],
        );
        match op {
            0 => da.min(db),
            1 => smooth_min(da, db, blend),
            2 => da.max(-db),
            3 if round_intersection => -smooth_min(-da, -db, blend),
            3 => da.max(db),
            _ => -smooth_min(-da, db, blend),
        }
    };
    let mesh = polygonise(lo, size, res, field, cancel)?;
    if mesh.triangles.is_empty() {
        return Err("結果が空です。形の大きさやずれを変えてください。".into());
    }
    Ok(mesh)
}

/// Marching tetrahedra of `field` (negative inside) over the box `[lo, lo + size]`.
/// The field must be positive on the box faces for the result to be closed.
pub(crate) fn polygonise(
    lo: [f64; 3],
    size: [f64; 3],
    res: usize,
    field: impl Fn([f64; 3]) -> f64,
    cancel: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    if size.iter().any(|s| !s.is_finite() || *s <= 0.) {
        return Err("範囲が無効です。".into());
    }
    // Bound dimensions before clamp, multiplication or allocation.
    if !(1..=MAX_RES).contains(&res) {
        return Err(format!("分解能は 1 〜 {MAX_RES} にしてください。"));
    }
    let largest = size[0].max(size[1]).max(size[2]);
    let target = largest / res as f64;
    let counts: [usize; 3] = size.map(|s| ((s / target).ceil() as usize).clamp(1, res));
    let step: [f64; 3] = std::array::from_fn(|c| size[c] / counts[c] as f64);
    let dims = [counts[0] + 2, counts[1] + 2, counts[2] + 2];
    let mut lattice = Lattice {
        origin: lo,
        step,
        dims,
        values: Vec::with_capacity(dims[0] * dims[1] * dims[2]),
    };
    let axes = ScalarGridAxes::new(&lattice)?;
    for l in 0..dims[2] {
        cancelled(cancel)?;
        for j in 0..dims[1] {
            for p in axes.row(j, l) {
                let g = field(p);
                if !g.is_finite() {
                    return Err("距離場の値が無効です。".into());
                }
                lattice.values.push(if g.abs() < 1e-9 { 1e-9 } else { g });
            }
        }
    }
    let mut mesh = Mesh::default();
    let mut ids: HashMap<(usize, usize), u32> = HashMap::new();
    for l in 0..dims[2] - 1 {
        cancelled(cancel)?;
        for j in 0..dims[1] - 1 {
            for ii in 0..dims[0] - 1 {
                let corners = CUBE_CORNERS.map(|c| lattice.index(ii + c[0], j + c[1], l + c[2]));
                for tet in CUBE_TETS {
                    march_tet(&lattice, &mut mesh, &mut ids, tet.map(|c| corners[c]))?;
                }
            }
            if mesh.triangles.len() > MAX_TRIANGLES || mesh.vertices.len() > MAX_VERTICES {
                return Err("形が大きすぎます。分解能か単位の大きさを変えてください。".into());
            }
        }
    }
    if mesh.vertices.iter().any(|p| !finite_point(*p)) {
        return Err("メッシュの座標が無効です。".into());
    }
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dense_scalar_grid_keeps_rectangular_order_and_bounds() {
        let lo = [-7.5, 3., 11.];
        let next = std::cell::Cell::new(0usize);
        let mesh = polygonise(
            lo,
            [8., 4., 2.],
            8,
            |p| {
                let id = next.get();
                let expected = [
                    lo[0] + (id % 10) as f64 - 0.5,
                    lo[1] + ((id / 10) % 6) as f64 - 0.5,
                    lo[2] + (id / 60) as f64 - 0.5,
                ];
                assert_eq!(p.map(f64::to_bits), expected.map(f64::to_bits));
                next.set(id + 1);
                1.
            },
            &|| false,
        )
        .unwrap();
        assert_eq!(next.get(), 10 * 6 * 4);
        assert!(mesh.triangles.is_empty());

        for res in [0, 65, usize::MAX] {
            assert!(
                polygonise(lo, [8., 4., 2.], res, |_| panic!("sampled"), &|| false).is_err()
            );
        }
    }

    fn volume(m: &Mesh) -> f64 {
        m.triangles
            .iter()
            .map(|t| {
                let p = |k: usize| m.vertices[t[k] as usize];
                let (a, b, c) = (p(0), p(1), p(2));
                (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                    + a[2] * (b[0] * c[1] - b[1] * c[0]))
                    / 6.
            })
            .sum()
    }

    fn closed(m: &Mesh) -> bool {
        let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
        for t in &m.triangles {
            for e in 0..3 {
                let (a, b) = (t[e], t[(e + 1) % 3]);
                *edges.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
        edges.values().all(|c| *c == 2)
    }

    fn nums(values: &[f64]) -> Vec<Value> {
        values.iter().map(|v| Value::Number(*v)).collect()
    }

    #[test]
    fn sdf_sphere_blend_matches_the_sphere_volume() {
        let args = nums(&[0., 20., 0., 5., 100., 0., 0., 0., 1., 48.]);
        let refs: Vec<&Value> = args.iter().collect();
        let mesh = implicit_blend(&refs, &|| false).unwrap();
        assert!(closed(&mesh));
        let exact = 4. / 3. * std::f64::consts::PI * 8000.;
        let v = volume(&mesh);
        assert!((v - exact).abs() / exact < 0.08, "volume {v}");
    }

    #[test]
    fn smooth_union_adds_material_to_a_plain_union() {
        let plain = nums(&[0., 15., 0., 15., 20., 0., 0., 0., 6., 40.]);
        let smooth = nums(&[0., 15., 0., 15., 20., 0., 0., 1., 6., 40.]);
        let vol = |args: &[Value]| {
            let refs: Vec<&Value> = args.iter().collect();
            volume(&implicit_blend(&refs, &|| false).unwrap())
        };
        assert!(vol(&smooth) > vol(&plain));
    }

    #[test]
    fn rounded_intersection_keeps_only_the_overlap_of_two_boxes() {
        // The sharp intersection is [-2, 10] × [-4, 10] × [-10, 10].
        let args = nums(&[1., 10., 1., 10., 8., 6., 0., 3., 6., 52., 1.]);
        let refs: Vec<&Value> = args.iter().collect();
        let values = run(NodeKind::ImplicitBlend, &refs, &|| false).unwrap();
        let [Value::Mesh(rounded)] = values.as_slice() else {
            panic!("expected one mesh");
        };
        assert!(closed(rounded));
        for &[x, y, z] in &rounded.vertices {
            assert!((-2.000001..=10.000001).contains(&x), "x = {x}");
            assert!((-4.000001..=10.000001).contains(&y), "y = {y}");
            assert!(z.abs() <= 10.000001, "z = {z}");
        }
        let plain = nums(&[1., 10., 1., 10., 8., 6., 0., 3., 6., 52.]);
        let refs: Vec<&Value> = plain.iter().collect();
        let plain = implicit_blend(&refs, &|| false).unwrap();
        let (plain_volume, rounded_volume) = (volume(&plain), volume(rounded));
        assert!(closed(&plain));
        eprintln!("sharp {plain_volume:.9} mm³, rounded {rounded_volume:.9} mm³");
        // The smooth correction is at most k/4, so the box inset by k/4 on
        // every face remains inside. The finite grid approximates the bounds.
        let inset_volume = 9. * 11. * 17.;
        let sharp_box_volume = 12. * 14. * 20.;
        assert!((plain_volume - sharp_box_volume).abs() < 0.02 * sharp_box_volume);
        assert!(rounded_volume > 0.95 * inset_volume);
        assert!(rounded_volume < 0.98 * plain_volume);
    }

    #[test]
    fn rounded_intersection_is_selectable_and_disjoint_shapes_stay_empty() {
        let operation = spec(NodeKind::ImplicitBlend)
            .inputs
            .iter()
            .find(|input| input.key == "operation")
            .unwrap();
        assert_eq!(
            (operation.default, operation.min, operation.max),
            (Some(1.), 0., 4.)
        );
        let round = spec(NodeKind::ImplicitBlend).inputs.last().unwrap();
        assert_eq!(
            (round.key, round.default, round.min, round.max),
            ("round_intersection", Some(0.), 0., 1.)
        );
        let args = nums(&[1., 10., 3., 10., 24., 0., 0., 3., 5., 30., 1.]);
        let refs: Vec<&Value> = args.iter().collect();
        let error = implicit_blend(&refs, &|| false).unwrap_err();
        assert!(error.contains("結果が空"));
        assert!(run(NodeKind::ImplicitBlend, &refs, &|| true).is_err());
    }

    #[test]
    fn rounded_intersection_keeps_legacy_modes_and_default_geometry() {
        let mut values = [1., 10., 1., 10., 8., 6., 0., 0., 6., 24., 0.];
        for mode in [0., 1., 2., 3., 4., 5., 6.] {
            values[7] = mode;
            let args = nums(&values);
            let refs: Vec<&Value> = args.iter().collect();
            let old = implicit_blend(&refs[..10], &|| false).unwrap();
            let default = implicit_blend(&refs, &|| false).unwrap();
            assert_eq!(default, old, "mode {mode}");
            if mode != 3. {
                values[10] = 1.;
                let args = nums(&values);
                let refs: Vec<&Value> = args.iter().collect();
                assert_eq!(
                    implicit_blend(&refs, &|| false).unwrap(),
                    old,
                    "mode {mode}"
                );
                values[10] = 0.;
            }
        }
    }

    #[test]
    fn every_tpms_kind_gives_a_closed_graded_solid() {
        for kind in 0..5 {
            let args = nums(&[kind as f64, 0., 24., 24., 24., 12., 0.25, 0.6, 24.]);
            let refs: Vec<&Value> = args.iter().collect();
            let mesh = tpms_lattice(&refs, &|| false).unwrap();
            assert!(!mesh.triangles.is_empty(), "kind {kind}");
            assert!(closed(&mesh), "kind {kind}");
        }
    }

    #[test]
    fn grading_puts_more_material_where_the_wall_is_thicker() {
        let thin_top = nums(&[0., 0., 24., 24., 24., 12., 0.5, 0.1, 32.]);
        let thick_top = nums(&[0., 0., 24., 24., 24., 12., 0.1, 0.5, 32.]);
        let upper_half = |args: &[Value]| {
            let refs: Vec<&Value> = args.iter().collect();
            let mesh = tpms_lattice(&refs, &|| false).unwrap();
            mesh.vertices.iter().filter(|p| p[2] > 12.).count()
        };
        assert!(upper_half(&thick_top) > upper_half(&thin_top));
    }

    #[test]
    fn bad_resolution_is_a_message_not_a_panic() {
        let args = nums(&[0., 0., 24., 24., 24., 12., 0.25, 0.6, 500.]);
        let refs: Vec<&Value> = args.iter().collect();
        assert!(tpms_lattice(&refs, &|| false).is_err());
    }
}
