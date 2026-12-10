//! Deterministic, bounded structured mesh generators. The public Mesh type
//! stores triangles only: each logical quad is represented by two triangles.
//! No remeshing, welding of arbitrary input, or tessellation kernel is used.
use crate::engine::{as_mesh, cancelled, checked_size, cross, dot, num, sub};
use crate::model::{DataType, Mesh, NodeKind as K, NodeSpec, Value, g, i, n};
use std::collections::HashMap;
use std::f64::consts::TAU;

const MAX_DIV: usize = 250_000;

pub fn is_item_kind(kind: K) -> bool {
    matches!(
        kind,
        K::MeshPlaneGrid | K::MeshBoxGrid | K::MeshCylinderGrid
    )
}

pub fn is_list_kind(kind: K) -> bool {
    matches!(kind, K::MeshFromGrid | K::MeshConstructQuads)
}

pub fn is_kind(kind: K) -> bool {
    is_item_kind(kind) || is_list_kind(kind)
}

macro_rules! spec {
    ($label:literal, $desc:literal, $keys:literal, [$($input:expr),* $(,)?]) => {{
        static SPEC: NodeSpec = NodeSpec {
            label: $label,
            category: "立体",
            description: $desc,
            keywords: $keys,
            inputs: &[$($input),*],
            output: DataType::Mesh,
        };
        &SPEC
    }};
}

pub fn spec(kind: K) -> &'static NodeSpec {
    match kind {
        K::MeshPlaneGrid => spec!(
            "分割平面メッシュ",
            "XY平面の中心を原点とし、U・Vを独立分割。各四角形を三角形2枚として出力。",
            "mesh plane rectangle grid メッシュ 平面 格子",
            [
                n("width", "幅", 100., 0.1, 2000., 1.),
                n("depth", "奥行", 100., 0.1, 2000., 1.),
                i("u", "U 分割数", 8., 1., 1000.),
                i("v", "V 分割数", 8., 1., 1000.),
            ]
        ),
        K::MeshBoxGrid => spec!(
            "分割箱メッシュ",
            "底面Z=0の箱。X/Y/Zを独立分割し、隣接面の辺・頂点を共有する閉メッシュ。",
            "mesh box cuboid subdivided 直方体 箱 分割",
            [
                n("width", "幅", 40., 0.1, 2000., 1.),
                n("depth", "奥行", 40., 0.1, 2000., 1.),
                n("height", "高さ", 40., 0.1, 2000., 1.),
                i("x", "X 分割数", 4., 1., 1000.),
                i("y", "Y 分割数", 4., 1., 1000.),
                i("z", "Z 分割数", 4., 1., 1000.),
            ]
        ),
        K::MeshCylinderGrid => spec!(
            "分割円柱メッシュ",
            "底面Z=0の円柱。周・高さを独立分割。蓋を省略すると開いた筒になります。",
            "mesh cylinder tube mesh from tube 円柱 円筒 分割",
            [
                n("radius", "半径", 20., 0.1, 1000., 0.5),
                n("height", "高さ", 40., 0.1, 2000., 1.),
                i("u", "周の分割数", 48., 3., 1000.),
                i("v", "高さの分割数", 4., 1., 1000.),
                i("cap", "蓋 (0/1)", 1., 0., 1.),
            ]
        ),
        K::MeshFromGrid => spec!(
            "点格子からメッシュ",
            "各枝の点をU優先の行順に接続。U/Vは点数。閉じる方向は重複端点なしで3点以上。",
            "mesh from points mesh from grid point rows 点群 格子 メッシュ",
            [
                g("points", "点リスト", DataType::Point),
                i("u", "U 点数", 4., 2., 1000.),
                i("v", "V 点数", 4., 2., 1000.),
                i("close_u", "U 閉じる (0/1)", 0., 0., 1.),
                i("close_v", "V 閉じる (0/1)", 0., 0., 1.),
            ]
        ),
        K::MeshConstructQuads => spec!(
            "四角形番号からメッシュ",
            "頂点と4個単位の0始まり面番号。入力頂点順を保ち、四角形を三角形2枚に分割。",
            "construct mesh quad face indices 四角形 メッシュ 構築",
            [
                g("vertices", "頂点リスト", DataType::Point),
                g("faces", "四角形面番号", DataType::Number),
            ]
        ),
        _ => unreachable!("not a structured mesh kind"),
    }
}

fn count(x: f64, min: usize) -> Result<usize, String> {
    if !x.is_finite() || x.fract() != 0. || x < min as f64 || x > MAX_DIV as f64 {
        return Err(format!(
            "分割数・点数は {min} ～ {MAX_DIV} の整数が必要です。"
        ));
    }
    Ok(x as usize)
}

fn flag(x: f64) -> Result<bool, String> {
    match x {
        0. => Ok(false),
        1. => Ok(true),
        _ => Err("設定値には 0 または 1 が必要です。".into()),
    }
}

fn positive(x: f64) -> Result<f64, String> {
    if x.is_finite() && x > 0. && x <= 1e9 {
        Ok(x)
    } else {
        Err("寸法は正の有限値（1e9以下）が必要です。".into())
    }
}

fn admission(vertices: usize, triangles: usize) -> Result<(usize, usize), String> {
    checked_size(vertices, triangles)?;
    Ok((vertices, triangles))
}

fn grid_size(u: usize, v: usize, cu: bool, cv: bool) -> Result<(usize, usize), String> {
    if u < if cu { 3 } else { 2 } || v < if cv { 3 } else { 2 } {
        return Err("開いた方向は2点以上、閉じる方向は3点以上が必要です。".into());
    }
    admission(
        u.saturating_mul(v),
        (if cu { u } else { u - 1 })
            .saturating_mul(if cv { v } else { v - 1 })
            .saturating_mul(2),
    )
}

fn box_size([x, y, z]: [usize; 3]) -> Result<(usize, usize), String> {
    let sum = x
        .saturating_mul(y)
        .saturating_add(y.saturating_mul(z))
        .saturating_add(z.saturating_mul(x));
    admission(
        sum.saturating_mul(2).saturating_add(2),
        sum.saturating_mul(4),
    )
}

fn cylinder_size(u: usize, v: usize, cap: bool) -> Result<(usize, usize), String> {
    admission(
        u.saturating_mul(v.saturating_add(1))
            .saturating_add(if cap { 2 } else { 0 }),
        u.saturating_mul(v)
            .saturating_mul(2)
            .saturating_add(if cap { u.saturating_mul(2) } else { 0 }),
    )
}

enum Primitive {
    Plane([f64; 2], [usize; 2]),
    Box([f64; 3], [usize; 3]),
    Cylinder(f64, f64, usize, usize, bool),
}

impl Primitive {
    fn parse(kind: K, a: &[&Value]) -> Result<Self, String> {
        Ok(match kind {
            K::MeshPlaneGrid => Self::Plane(
                [positive(num(a, 0)?)?, positive(num(a, 1)?)?],
                [count(num(a, 2)?, 1)?, count(num(a, 3)?, 1)?],
            ),
            K::MeshBoxGrid => Self::Box(
                [
                    positive(num(a, 0)?)?,
                    positive(num(a, 1)?)?,
                    positive(num(a, 2)?)?,
                ],
                [
                    count(num(a, 3)?, 1)?,
                    count(num(a, 4)?, 1)?,
                    count(num(a, 5)?, 1)?,
                ],
            ),
            K::MeshCylinderGrid => Self::Cylinder(
                positive(num(a, 0)?)?,
                positive(num(a, 1)?)?,
                count(num(a, 2)?, 3)?,
                count(num(a, 3)?, 1)?,
                flag(num(a, 4)?)?,
            ),
            _ => return Err("メッシュ生成ノードではありません。".into()),
        })
    }

    fn size(&self) -> Result<(usize, usize), String> {
        match *self {
            Self::Plane(_, [u, v]) => grid_size(u + 1, v + 1, false, false),
            Self::Box(_, div) => box_size(div),
            Self::Cylinder(_, _, u, v, cap) => cylinder_size(u, v, cap),
        }
    }

    fn generate(&self, stop: &dyn Fn() -> bool) -> Result<Mesh, String> {
        cancelled(stop)?;
        let (nv, nt) = self.size()?;
        match *self {
            Self::Plane([w, d], [u, v]) => {
                let mut vertices = Vec::with_capacity(nv);
                for y in 0..=v {
                    for x in 0..=u {
                        tick(vertices.len(), stop)?;
                        vertices.push([
                            w * (x as f64 / u as f64 - 0.5),
                            d * (y as f64 / v as f64 - 0.5),
                            0.,
                        ]);
                    }
                }
                grid(vertices, u + 1, v + 1, false, false, stop)
            }
            Self::Box(dim, div) => box_grid(dim, div, nv, nt, stop),
            Self::Cylinder(r, h, u, v, cap) => cylinder_grid(r, h, u, v, cap, stop),
        }
    }
}

pub fn estimate(kind: K, a: &[&Value]) -> Result<(usize, usize), String> {
    let (v, t) = Primitive::parse(kind, a)?.size()?;
    Ok((v.saturating_add(t.saturating_mul(3)), 1))
}

pub fn run_item(kind: K, a: &[&Value], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    as_mesh(Primitive::parse(kind, a)?.generate(stop)?, stop)
}

fn tick(index: usize, stop: &dyn Fn() -> bool) -> Result<(), String> {
    if index.is_multiple_of(512) {
        cancelled(stop)?;
    }
    Ok(())
}

fn add_quad(triangles: &mut Vec<[u32; 3]>, [a, b, c, d]: [u32; 4]) {
    triangles.extend([[a, b, c], [a, c, d]]);
}

fn grid(
    vertices: Vec<[f64; 3]>,
    u: usize,
    v: usize,
    cu: bool,
    cv: bool,
    stop: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    let (nv, nt) = grid_size(u, v, cu, cv)?;
    if vertices.len() != nv {
        return Err(format!(
            "点数が不一致です。必要数: {nv}、実際: {}",
            vertices.len()
        ));
    }
    let mut triangles = Vec::with_capacity(nt);
    for y in 0..if cv { v } else { v - 1 } {
        for x in 0..if cu { u } else { u - 1 } {
            tick(triangles.len(), stop)?;
            let next_x = (x + 1) % u;
            let next_y = (y + 1) % v;
            add_quad(
                &mut triangles,
                [
                    (y * u + x) as u32,
                    (y * u + next_x) as u32,
                    (next_y * u + next_x) as u32,
                    (next_y * u + x) as u32,
                ],
            );
        }
    }
    Ok(Mesh {
        vertices,
        triangles,
    })
}

fn box_grid(
    dim: [f64; 3],
    div: [usize; 3],
    nv: usize,
    nt: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    let mut mesh = Mesh {
        vertices: Vec::with_capacity(nv),
        triangles: Vec::with_capacity(nt),
    };
    // Integer lattice keys share every edge/corner exactly, without float welds.
    // Iteration order is fixed; the hash map is only used for lookups.
    let mut indices = HashMap::<[usize; 3], u32>::with_capacity(nv);
    for (fixed, high, u, v) in [
        (0, false, 2, 1),
        (0, true, 1, 2),
        (1, false, 0, 2),
        (1, true, 2, 0),
        (2, false, 1, 0),
        (2, true, 0, 1),
    ] {
        let mut vertex = |a: usize, b: usize| {
            let mut p = [0; 3];
            p[fixed] = if high { div[fixed] } else { 0 };
            p[u] = a;
            p[v] = b;
            *indices.entry(p).or_insert_with(|| {
                let mut xyz = std::array::from_fn(|k| dim[k] * p[k] as f64 / div[k] as f64);
                xyz[0] -= dim[0] * 0.5;
                xyz[1] -= dim[1] * 0.5;
                let id = mesh.vertices.len() as u32;
                mesh.vertices.push(xyz);
                id
            })
        };
        for b in 0..div[v] {
            for a in 0..div[u] {
                tick(mesh.triangles.len(), stop)?;
                let q = [
                    vertex(a, b),
                    vertex(a + 1, b),
                    vertex(a + 1, b + 1),
                    vertex(a, b + 1),
                ];
                add_quad(&mut mesh.triangles, q);
            }
        }
    }
    debug_assert_eq!(mesh.vertices.len(), nv);
    debug_assert_eq!(mesh.triangles.len(), nt);
    Ok(mesh)
}

fn cylinder_grid(
    r: f64,
    h: f64,
    u: usize,
    v: usize,
    cap: bool,
    stop: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    let (nv, nt) = cylinder_size(u, v, cap)?;
    let mut ring = Vec::with_capacity(u);
    for j in 0..u {
        tick(j, stop)?;
        let (sin, cos) = (TAU * j as f64 / u as f64).sin_cos();
        ring.push([r * cos, r * sin]);
    }
    let mut mesh = Mesh {
        vertices: Vec::with_capacity(nv),
        triangles: Vec::with_capacity(nt),
    };
    for row in 0..=v {
        let z = h * row as f64 / v as f64;
        for &[x, y] in &ring {
            tick(mesh.vertices.len(), stop)?;
            mesh.vertices.push([x, y, z]);
        }
    }
    for row in 0..v {
        for j in 0..u {
            tick(mesh.triangles.len(), stop)?;
            let a = (row * u + j) as u32;
            let b = (row * u + (j + 1) % u) as u32;
            add_quad(&mut mesh.triangles, [a, b, b + u as u32, a + u as u32]);
        }
    }
    if cap {
        let bottom = mesh.vertices.len() as u32;
        let top = bottom + 1;
        let last = (u * v) as u32;
        mesh.vertices.extend([[0., 0., 0.], [0., 0., h]]);
        for j in 0..u {
            tick(j, stop)?;
            let a = j as u32;
            let b = ((j + 1) % u) as u32;
            mesh.triangles
                .extend([[bottom, b, a], [top, last + a, last + b]]);
        }
    }
    Ok(mesh)
}

fn points(values: &[Value], stop: &dyn Fn() -> bool) -> Result<Vec<[f64; 3]>, String> {
    let mut out = Vec::with_capacity(values.len());
    for (j, value) in values.iter().enumerate() {
        tick(j, stop)?;
        match value {
            Value::Point(p) => out.push(*p),
            _ => return Err("点リストが必要です。".into()),
        }
    }
    Ok(out)
}

fn scalar(lists: &[&[Value]], index: usize) -> Result<f64, String> {
    match lists.get(index).copied() {
        Some([value]) => value.number(),
        _ => Err("各枝の分割設定には数値が1個だけ必要です。".into()),
    }
}

fn valid_pair(vertices: &[[f64; 3]], a: [u32; 3], b: [u32; 3]) -> bool {
    let normal = |t: [u32; 3]| {
        let [p, q, r] = t.map(|j| vertices[j as usize]);
        cross(sub(q, p), sub(r, p))
    };
    dot(normal(a), normal(b)) > 0.
}

fn construct_quads(
    vertices: Vec<[f64; 3]>,
    ids: &[Value],
    stop: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    if vertices.is_empty() || ids.is_empty() || !ids.len().is_multiple_of(4) {
        return Err("頂点と4個単位の面番号が必要です。".into());
    }
    let (_, nt) = admission(vertices.len(), (ids.len() / 4).saturating_mul(2))?;
    let mut triangles = Vec::with_capacity(nt);
    for (j, face) in ids.as_chunks::<4>().0.iter().enumerate() {
        tick(j, stop)?;
        let mut q = [0; 4];
        for (k, value) in face.iter().enumerate() {
            let x = value.number()?;
            if x < 0. || x.fract() != 0. || x >= vertices.len() as f64 {
                return Err("面の頂点番号が無効です。".into());
            }
            q[k] = x as u32;
            if q[..k].contains(&q[k]) {
                return Err("四角形に重複した頂点番号があります。".into());
            }
        }
        let [a, b, c, d] = q;
        // Preserve the supplied boundary cycle. Prefer AC; choose BD when AC
        // gives inconsistent normals (e.g. a concave planar quad).
        if valid_pair(&vertices, [a, b, c], [a, c, d]) {
            add_quad(&mut triangles, q);
        } else if valid_pair(&vertices, [a, b, d], [b, c, d]) {
            triangles.extend([[a, b, d], [b, c, d]]);
        } else {
            return Err("四角形の向きが不正、自己交差、または退化しています。".into());
        }
    }
    Ok(Mesh {
        vertices,
        triangles,
    })
}

pub fn run_list(
    kind: K,
    lists: &[&[Value]],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    let pts = lists.first().ok_or("頂点リストがありません。")?;
    let mesh = match kind {
        K::MeshFromGrid => {
            let u = count(scalar(lists, 1)?, 2)?;
            let v = count(scalar(lists, 2)?, 2)?;
            let cu = flag(scalar(lists, 3)?)?;
            let cv = flag(scalar(lists, 4)?)?;
            let (nv, _) = grid_size(u, v, cu, cv)?;
            if pts.len() != nv {
                return Err("点数とU/V点数の積が一致しません。".into());
            }
            grid(points(pts, stop)?, u, v, cu, cv, stop)?
        }
        K::MeshConstructQuads => {
            let ids = lists.get(1).ok_or("面番号リストがありません。")?;
            admission(pts.len(), (ids.len() / 4).saturating_mul(2))?;
            construct_quads(points(pts, stop)?, ids, stop)?
        }
        _ => return Err("メッシュ生成ノードではありません。".into()),
    };
    as_mesh(mesh, stop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn topology(mesh: &Mesh) -> (usize, isize) {
        let mut edges = BTreeMap::<(u32, u32), (usize, i32)>::new();
        for t in &mesh.triangles {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let e = edges.entry((a.min(b), a.max(b))).or_default();
                e.0 += 1;
                e.1 += if a < b { 1 } else { -1 };
            }
        }
        assert!(edges.values().all(|&(count, direction)| {
            (count == 1 && direction.abs() == 1) || (count == 2 && direction == 0)
        }));
        let boundary = edges.values().filter(|e| e.0 == 1).count();
        let euler =
            mesh.vertices.len() as isize - edges.len() as isize + mesh.triangles.len() as isize;
        (boundary, euler)
    }

    fn mesh(p: Primitive) -> Mesh {
        let m = p.generate(&|| false).unwrap();
        crate::engine::validate_mesh(&m, &|| false).unwrap();
        m
    }

    fn outward(m: &Mesh, center: [f64; 3]) {
        for t in &m.triangles {
            let [a, b, c] = t.map(|i| m.vertices[i as usize]);
            assert!(dot(cross(sub(b, a), sub(c, a)), sub(a, center)) > 0.);
        }
    }

    #[test]
    fn mesh_plane_independent_axes_and_winding() {
        let m = mesh(Primitive::Plane([6., 4.], [3, 2]));
        assert_eq!((m.vertices.len(), m.triangles.len()), (12, 12));
        assert_eq!(m.vertices[0], [-3., -2., 0.]);
        assert_eq!(m.vertices[11], [3., 2., 0.]);
        assert_eq!(&m.triangles[..2], &[[0, 1, 5], [0, 5, 4]]);
        assert_eq!(topology(&m), (10, 1));
        for t in m.triangles {
            let [a, b, c] = t.map(|i| m.vertices[i as usize]);
            assert!(cross(sub(b, a), sub(c, a))[2] > 0.);
        }
    }

    #[test]
    fn box_has_shared_edges_and_outward_normals() {
        let m = mesh(Primitive::Box([4., 6., 8.], [2, 3, 4]));
        assert_eq!((m.vertices.len(), m.triangles.len()), (54, 104));
        assert_eq!(topology(&m), (0, 2));
        outward(&m, [0., 0., 4.]);
        assert_eq!(m, mesh(Primitive::Box([4., 6., 8.], [2, 3, 4])));
    }

    #[test]
    fn cylinder_caps_and_seams_are_consistent() {
        let closed = mesh(Primitive::Cylinder(2., 5., 12, 3, true));
        assert_eq!((closed.vertices.len(), closed.triangles.len()), (50, 96));
        assert_eq!(topology(&closed), (0, 2));
        outward(&closed, [0., 0., 2.5]);
        let open = mesh(Primitive::Cylinder(2., 5., 12, 3, false));
        assert_eq!(topology(&open), (24, 0));
    }

    #[test]
    fn periodic_grid_and_invalid_inputs() {
        let p = mesh(Primitive::Cylinder(2., 5., 12, 3, false));
        let m = grid(p.vertices, 12, 4, true, false, &|| false).unwrap();
        assert_eq!(topology(&m), (24, 0));
        assert!(grid(vec![], 2, 2, false, false, &|| false).is_err());
        assert!(grid_size(2, 3, true, false).is_err());
        assert!(grid_size(1000, 1000, false, false).is_err());
        assert!(count(2.5, 1).is_err());
        assert!(count(f64::NAN, 1).is_err());
        assert!(flag(2.).is_err());
        assert!(Primitive::Box([2.; 3], [1000; 3]).size().is_err());
        assert!(
            Primitive::Plane([2.; 2], [2; 2])
                .generate(&|| true)
                .is_err()
        );
    }

    #[test]
    fn quads_keep_boundary_and_select_valid_diagonal() {
        let p = vec![[0., 0., 0.], [2., 0., 0.], [0.5, 0.5, 0.], [0., 2., 0.]];
        let ids = [0., 1., 2., 3.].map(Value::Number);
        let m = construct_quads(p.clone(), &ids, &|| false).unwrap();
        assert_eq!(m.vertices, p);
        assert_eq!(topology(&m), (4, 1));
        let rotated = [1., 2., 3., 0.].map(Value::Number);
        let m2 = construct_quads(p.clone(), &rotated, &|| false).unwrap();
        assert_eq!(m2.triangles, vec![[1, 2, 0], [2, 3, 0]]);
        assert!(
            construct_quads(p.clone(), &[0., 1., 2., 1.].map(Value::Number), &|| false).is_err()
        );
        assert!(construct_quads(p, &[0., 1., 2., 4.].map(Value::Number), &|| false).is_err());
    }

    #[test]
    fn adapter_contracts_and_weight_estimates() {
        use crate::node_access::{InputAccess, for_input};
        assert_eq!(for_input(K::MeshFromGrid, 0), Some(InputAccess::List));
        assert_eq!(for_input(K::MeshFromGrid, 1), Some(InputAccess::SingleItem));
        assert_eq!(for_input(K::MeshConstructQuads, 1), Some(InputAccess::List));
        let vals = [6., 4., 3., 2.].map(Value::Number);
        let refs: Vec<_> = vals.iter().collect();
        let result = run_item(K::MeshPlaneGrid, &refs, &|| false).unwrap();
        assert_eq!(
            estimate(K::MeshPlaneGrid, &refs).unwrap(),
            (result[0].weight(), 1)
        );
        let pts = [
            Value::Point([0., 0., 0.]),
            Value::Point([1., 0., 0.]),
            Value::Point([0., 1., 0.]),
            Value::Point([1., 1., 0.]),
        ];
        let two = [Value::Number(2.)];
        let zero = [Value::Number(0.)];
        let lists: [&[Value]; 5] = [&pts, &two, &two, &zero, &zero];
        assert!(run_list(K::MeshFromGrid, &lists, &|| false).is_ok());
        let invalid: [&[Value]; 5] = [&pts, &[], &two, &zero, &zero];
        assert!(run_list(K::MeshFromGrid, &invalid, &|| false).is_err());
    }

    /// Run in release mode with --ignored --nocapture; no timing assertion
    /// because CPU load and CI hardware vary.
    #[test]
    #[ignore = "manual generation benchmark"]
    fn structured_mesh_generation_benchmark() {
        let p = Primitive::Box([100.; 3], [100; 3]);
        let _ = mesh(Primitive::Box([100.; 3], [100; 3]));
        let mut times = Vec::new();
        for _ in 0..7 {
            let start = std::time::Instant::now();
            let m = mesh(Primitive::Box([100.; 3], [100; 3]));
            times.push(start.elapsed());
            std::hint::black_box(m);
        }
        times.sort();
        eprintln!(
            "box {:?}: median {:?}, max {:?}",
            p.size().unwrap(),
            times[3],
            times[6]
        );
    }
}
