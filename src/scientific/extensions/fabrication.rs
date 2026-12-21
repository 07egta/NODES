//! Discrete design and local geometry adapters, reusing existing curve/mesh tools.
//! SPDX-License-Identifier: MIT OR Apache-2.0
use super::{finite, first, integer, output, point, scalar, setting};
use crate::engine::{as_curve, as_mesh, cancelled, finite_point};
use crate::mesh_tools::{add, len, mul, sub, unit};
use crate::model::{DataType, Mesh, NodeKind as K, NodeSpec, Value, g, i, n};
use std::time::{Duration, Instant};

pub(super) fn spec(kind: K) -> Option<&'static NodeSpec> {
    match kind {
        K::ScientificAssemblyConnections => ext_spec!(
            "格子組み立て・接続表",
            "数値",
            "GridArray3d と同じ X 最速、次に Y,Z の1始まり部品ID。正方向の隣接 [部品A,部品B,軸0/1/2]。",
            "discrete assembly adjacency modular blocks 接続 離散要素",
            Number,
            [
                i("nx", "X 個数", 2., 1., 128.),
                i("ny", "Y 個数", 2., 1., 128.),
                i("nz", "Z 個数", 1., 1., 128.)
            ]
        ),
        K::ScientificAssemblyBlocks => ext_spec!(
            "格子組み立て・ほぞ付き部品",
            "メッシュ",
            "正方向に角ほぞ、負方向にクリアランス付き穴。X最速で別々の閉メッシュを返す。実際の組み立て順序は未検証。",
            "discrete assembly mortise tenon modular blocks ほぞ 離散要素",
            Mesh,
            [
                i("nx", "X 個数", 2., 1., 64.),
                i("ny", "Y 個数", 2., 1., 64.),
                i("nz", "Z 個数", 1., 1., 64.),
                n("size", "部品一辺", 10., 0.1, 1e6, 0.1),
                n("width", "ほぞ幅", 2., 0.01, 1e6, 0.1),
                n("depth", "ほぞ深さ", 1., 0.01, 1e6, 0.1),
                n("clearance", "片側クリアランス", 0.1, 0., 1e6, 0.01)
            ]
        ),
        K::ScientificCirclePacking => ext_spec!(
            "折線境界・円パッキング",
            "点",
            "閉じたXY折線の内部に等半径の円の中心を決定的な六角・正方格子候補から配置。円の隙間と境界距離を検証。2秒の協調的時間上限。最密保証なし。",
            "circle packing polygon hex nonoverlap 円 パッキング",
            Point,
            [
                g("boundary", "閉じたXY折線", DataType::Curve),
                n("radius", "円の半径", 1., 0.001, 1e6, 0.1),
                n("gap", "円間の隙間", 0., 0., 1e6, 0.1),
                i("count", "最大円数", 128., 1., 512.)
            ]
        ),
        K::ScientificMeshFrameRods => ext_spec!(
            "メッシュ辺のフレーム棒",
            "メッシュ",
            "一意なメッシュ辺を既存の端面付き Pipe で棒にする。境界のみ又は全辺。必要に応じて既存ブーリアンで結合。",
            "mesh edge frame rods pipe lattice フレーム 枠",
            Mesh,
            [
                g("mesh", "メッシュ", DataType::Mesh),
                n("radius", "棒半径", 0.5, 0.1, 200., 0.1),
                i("sides", "断面分割 (4=角形)", 12., 3., 32.),
                i("boundary", "0:全辺 1:境界のみ", 1., 0., 1.),
                i("fuse", "0:個別棒 1:和集合", 0., 0., 1.)
            ]
        ),
        K::ScientificLocalDeform => ext_spec!(
            "影響半径・局所変形",
            "メッシュ",
            "中心からの距離で変位を減衰。0:放射状、1:指定方向。中心では指定方向。減衰0:一定、1:線形、2:滑らか。",
            "local mesh deformation soft move attract repel falloff 局所変形 引き寄せ",
            Mesh,
            [
                g("mesh", "メッシュ", DataType::Mesh),
                g("center", "中心", DataType::Point),
                g("direction", "方向/中心での方向", DataType::Point),
                n("radius", "影響半径", 10., 0.001, 1e6, 0.1),
                n("strength", "符号付き移動量", 1., -1e6, 1e6, 0.1),
                i("falloff", "減衰 0〜2", 2., 0., 2.),
                i("mode", "0:放射 1:方向", 0., 0., 1.)
            ]
        ),
        _ => None,
    }
}

fn connections(
    nx: usize,
    ny: usize,
    nz: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    if nx == 0 || ny == 0 || nz == 0 || nx.saturating_mul(ny).saturating_mul(nz) > 1024 {
        return Err("組み立て部品数は1〜1024です。".into());
    }
    let mut result = Vec::new();
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                cancelled(stop)?;
                let id = (z * ny + y) * nx + x + 1;
                for (enabled, offset, axis) in [
                    (x + 1 < nx, 1, 0),
                    (y + 1 < ny, nx, 1),
                    (z + 1 < nz, nx * ny, 2),
                ] {
                    if enabled {
                        result.extend([id as f64, (id + offset) as f64, axis as f64]);
                    }
                }
            }
        }
    }
    Ok(result)
}

// A block is always an axis-aligned box in the shared model unit.  Positive
// faces carry tenons; negative faces have enlarged sockets.  The overlap
// exists only inside the parent block so the existing Boolean has a volume
// intersection rather than relying on coincident faces.
fn box_from_bounds(lo: [f64; 3], hi: [f64; 3]) -> Mesh {
    let mut mesh = crate::engine::box_mesh(hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]);
    for p in &mut mesh.vertices {
        p[0] += (lo[0] + hi[0]) / 2.;
        p[1] += (lo[1] + hi[1]) / 2.;
        p[2] += lo[2];
    }
    mesh
}

#[allow(clippy::too_many_arguments)]
fn blocks(
    nx: usize,
    ny: usize,
    nz: usize,
    size: f64,
    width: f64,
    depth: f64,
    clearance: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    let count = nx.saturating_mul(ny).saturating_mul(nz);
    if count == 0
        || count > 64
        || !(0.1..=1e6).contains(&size)
        || width <= 0.
        || depth <= 0.
        || clearance < 0.
        || width + 2. * clearance >= size / 2.
        || depth + clearance >= size / 4.
        || width.min(depth) < 1e-5 * size
    {
        return Err("64部品まで。ほぞ寸法・クリアランスが部品サイズに対して不正です。".into());
    }
    let half = size / 2.;
    let overlap = depth.min(width) * 0.05;
    let dims = [nx, ny, nz];
    let mut result = Vec::with_capacity(count);
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                cancelled(stop)?;
                let pos = [x, y, z];
                let mut mesh = box_from_bounds([-half; 3], [half; 3]);
                for axis in 0..3 {
                    if pos[axis] + 1 < dims[axis] {
                        let mut lo = [-width / 2.; 3];
                        let mut hi = [width / 2.; 3];
                        lo[axis] = half - overlap;
                        hi[axis] = half + depth;
                        let peg = box_from_bounds(lo, hi);
                        mesh = crate::mesh_tools::manifold_boolean::apply(&mesh, &peg, 0., stop)?;
                    }
                    if pos[axis] > 0 {
                        let mut lo = [-width / 2. - clearance; 3];
                        let mut hi = [width / 2. + clearance; 3];
                        lo[axis] = -half - overlap;
                        hi[axis] = -half + depth + clearance;
                        let hole = box_from_bounds(lo, hi);
                        mesh = crate::mesh_tools::manifold_boolean::apply(&mesh, &hole, 1., stop)?;
                    }
                }
                if !crate::mesh_fabrication::audit(&mesh, stop)?.closed_oriented()
                    || crate::mesh_fabrication::signed_volume(&mesh, stop)? <= 0.
                {
                    return Err("ほぞ付き部品が閉じた立体になりませんでした。".into());
                }
                let offset = pos.map(|v| v as f64 * size);
                for p in &mut mesh.vertices {
                    *p = add(*p, offset);
                }
                result.extend(as_mesh(mesh, stop)?);
            }
        }
    }
    Ok(result)
}

fn fuse_rods(rods: Vec<Value>, stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    if rods.is_empty() {
        return Ok(rods);
    }
    if rods.len() > 64 {
        return Err("フレーム結合は64本までです。分割して処理してください。".into());
    }
    let mut solid = Mesh::default();
    for rod in rods {
        cancelled(stop)?;
        let Value::Mesh(m) = rod else {
            return Err("フレーム棒がメッシュではありません。".into());
        };
        solid = crate::mesh_tools::manifold_boolean::apply(&solid, &m, 0., stop)?;
    }
    if !crate::mesh_fabrication::audit(&solid, stop)?.closed_oriented()
        || crate::mesh_fabrication::signed_volume(&solid, stop)? <= 0.
    {
        return Err("フレームの和集合が閉じた立体になりませんでした。".into());
    }
    as_mesh(solid, stop)
}

fn distance_xy(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> f64 {
    let [dx, dy, _] = sub(b, a);
    let [px, py, _] = sub(p, a);
    let t = ((px * dx + py * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
    (px - t * dx).hypot(py - t * dy)
}

fn packing(
    boundary: &Value,
    r: f64,
    gap: f64,
    limit: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    packing_with_budget(boundary, r, gap, limit, Duration::from_secs(2), stop)
}

fn packing_with_budget(
    boundary: &Value,
    r: f64,
    gap: f64,
    limit: usize,
    budget: Duration,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    let start = Instant::now();
    let bounded_stop = || stop() || start.elapsed() >= budget;
    // Reuse cancellation in the existing curve checks as well as in the
    // candidate loop. Never publish a clock-dependent partial arrangement.
    let result = packing_impl(boundary, r, gap, limit, &bounded_stop);
    cancelled(stop)?;
    if start.elapsed() >= budget {
        return Err("円パッキングの時間上限を超えました。".into());
    }
    result
}

fn packing_impl(
    boundary: &Value,
    r: f64,
    gap: f64,
    limit: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    let Value::Curve(c) = boundary else {
        return Err("閉じた折線が必要です。".into());
    };
    if !c.closed
        || c.points.len() < 3
        || c.points.len() > 257
        || c.geometry
            .as_ref()
            .is_some_and(|g| !g.as_nurbs().is_some_and(|n| n.degree() == 1))
        || !(0.001..=1e6).contains(&r)
        || !(0. ..=1e6).contains(&gap)
        || !(1..=512).contains(&limit)
    {
        return Err("折線境界・半径・隙間・円数が不正です。".into());
    }
    let mut pts = c.points.clone();
    if pts.first() == pts.last() {
        pts.pop();
    }
    if pts.len() < 3 || pts.iter().any(|&p| !finite_point(p) || p[2] != pts[0][2]) {
        return Err("同一XY平面上の3点以上を指定してください。".into());
    }
    let first = pts[0];
    pts.push(first);
    if pts.windows(2).any(|w| len(sub(w[1], w[0])) <= 1e-9) {
        return Err("境界にゼロ長辺があります。".into());
    }
    // Reconstruct the exact polygon being tested, not a curved preview cache.
    let polygon = as_curve(pts[..pts.len() - 1].to_vec(), true)?;
    let boundary = polygon.first().ok_or("折線を作成できません。")?;
    let tol = Value::Number(1e-9);
    if !crate::gh_curve_surface::run_item(K::CurveSelfIntersection, &[boundary, &tol], stop)?
        .is_empty()
    {
        return Err("自己交差する境界は使えません。".into());
    }
    let centers = best_packing(&pts, first[2], r, gap, limit, stop)?;
    Ok(centers.into_iter().map(Value::Point).collect())
}

const MAX_PACKING_CANDIDATES: usize = 8192;

// This only accepts centers strictly inside the validated simple polygon,
// with full radius clearance to every segment, including re-entrant corners.
// All comparisons use local differences; no sampled-circle approximation.
fn inside_and_clear(p: [f64; 3], closed: &[[f64; 3]], r: f64) -> bool {
    let mut inside = false;
    for w in closed.windows(2) {
        let a = w[0];
        let b = w[1];
        if distance_xy(p, a, b) < r {
            return false;
        }
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let crossing = (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]);
            if p[0] - a[0] < crossing {
                inside = !inside;
            }
        }
    }
    inside
}

#[derive(Clone, Copy)]
struct PackingPattern {
    swapped: bool,
    hexagonal: bool,
    phase: usize,
}

// Fixed priority keeps the original horizontal hexagonal pattern on ties.
// A transposed hex lattice and both row phases explore narrow/concave shapes;
// square spacing handles exact axial tangencies without inflating the pitch.
const PACKING_PATTERNS: [PackingPattern; 5] = [
    PackingPattern {
        swapped: false,
        hexagonal: true,
        phase: 0,
    },
    PackingPattern {
        swapped: false,
        hexagonal: true,
        phase: 1,
    },
    PackingPattern {
        swapped: true,
        hexagonal: true,
        phase: 0,
    },
    PackingPattern {
        swapped: true,
        hexagonal: true,
        phase: 1,
    },
    PackingPattern {
        swapped: false,
        hexagonal: false,
        phase: 0,
    },
];

fn best_packing(
    closed: &[[f64; 3]],
    z: f64,
    r: f64,
    gap: f64,
    limit: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<[f64; 3]>, String> {
    let lo = [
        closed.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min),
        closed.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min),
    ];
    let hi = [
        closed
            .iter()
            .map(|p| p[0])
            .fold(f64::NEG_INFINITY, f64::max),
        closed
            .iter()
            .map(|p| p[1])
            .fold(f64::NEG_INFINITY, f64::max),
    ];
    let separation = finite(2.0 * r + gap)?;
    let mut best = Vec::new();
    let mut eligible = false;
    for pattern in PACKING_PATTERNS {
        cancelled(stop)?;
        let u = usize::from(pattern.swapped);
        let v = 1 - u;
        let x0 = lo[u] + r;
        let y0 = lo[v] + r;
        let xmax = hi[u] - r;
        let ymax = hi[v] - r;
        if x0 > xmax || y0 > ymax {
            return Ok(Vec::new());
        }
        let dx = if pattern.hexagonal {
            separation * (1.0 + 1e-12)
        } else {
            separation
        };
        let dy = if pattern.hexagonal {
            dx * 3.0_f64.sqrt() / 2.0
        } else {
            dx
        };
        let nx = finite(((xmax - x0) / dx).floor() + 1.0)?;
        let ny = finite(((ymax - y0) / dy).floor() + 1.0)?;
        if nx * ny > MAX_PACKING_CANDIDATES as f64 {
            continue;
        }
        eligible = true;
        let mut centers = Vec::with_capacity(limit);
        'rows: for row in 0..ny as usize {
            for col in 0..nx as usize {
                cancelled(stop)?;
                let offset = if pattern.hexagonal {
                    0.5 * ((row + pattern.phase) % 2) as f64
                } else {
                    0.0
                };
                let x = x0 + dx * (col as f64 + offset);
                let y = y0 + dy * row as f64;
                if x > xmax || y > ymax {
                    continue;
                }
                let mut p = [0.0, 0.0, z];
                p[u] = x;
                p[v] = y;
                if !inside_and_clear(p, closed, r) {
                    continue;
                }
                if centers.iter().any(|&q| len(sub(p, q)) < separation) {
                    continue;
                }
                centers.push(p);
                if centers.len() == limit {
                    break 'rows;
                }
            }
        }
        if centers.len() > best.len() {
            best = centers;
        }
        if best.len() == limit {
            break;
        }
    }
    cancelled(stop)?;
    if !eligible {
        return Err("円候補数が上限を超えました。半径を大きくしてください。".into());
    }
    Ok(best)
}

fn frame(
    mesh: &Mesh,
    r: f64,
    sides: usize,
    boundary: bool,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    if !(0.1..=200.).contains(&r) || !(3..=32).contains(&sides) || mesh.triangles.len() > 4096 {
        return Err("フレーム棒の半径・分割・入力面数が不正です。".into());
    }
    crate::engine::validate_mesh(mesh, stop)?;
    let edges = crate::mesh_tools::edge_map(&mesh.triangles, stop)?;
    if edges.values().any(|uses| uses.len() > 2) {
        return Err("フレーム入力に非多様体辺があります。".into());
    }
    let count = edges.values().filter(|u| !boundary || u.len() == 1).count();
    if count > 256 {
        return Err("一度のフレーム棒は256本までです。".into());
    }
    let mut result = Vec::with_capacity(count);
    let radius = Value::Number(r);
    let sides = Value::Number(sides as f64);
    let caps = Value::Number(1.);
    for ((a, b), uses) in edges {
        cancelled(stop)?;
        if boundary && uses.len() != 1 {
            continue;
        }
        let curve = as_curve(
            vec![mesh.vertices[a as usize], mesh.vertices[b as usize]],
            false,
        )?;
        let path = curve.first().ok_or("辺曲線を作成できません。")?;
        let rods = crate::nodes_shape::run_item(K::Pipe, &[path, &radius, &sides, &caps], stop)?;
        for rod in &rods {
            let Value::Mesh(m) = rod else {
                return Err("棒の出力がメッシュではありません。".into());
            };
            if !crate::mesh_fabrication::audit(m, stop)?.closed_oriented() {
                return Err("棒が閉じた向き付きメッシュではありません。".into());
            }
        }
        result.extend(rods);
    }
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
fn deform(
    source: &Value,
    center: [f64; 3],
    direction: [f64; 3],
    radius: f64,
    strength: f64,
    profile: usize,
    mode: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    let Value::Mesh(mesh) = source else {
        return Err("メッシュが必要です。".into());
    };
    if !(0.001..=1e6).contains(&radius)
        || strength.abs() > 1e6
        || profile > 2
        || mode > 1
        || !finite_point(center)
        || !finite_point(direction)
    {
        return Err("局所変形の範囲・減衰・方向が不正です。".into());
    }
    crate::engine::validate_mesh(mesh, stop)?;
    cancelled(stop)?;
    if strength == 0. {
        return Ok(vec![source.clone()]);
    }
    let direction = unit(direction).ok_or("方向ベクトルがゼロです。")?;
    let mut vertices = Vec::with_capacity(mesh.vertices.len());
    for &p in &mesh.vertices {
        cancelled(stop)?;
        let v = sub(p, center);
        let d = finite(len(v))?;
        if d >= radius {
            vertices.push(p);
            continue;
        }
        let t = 1. - d / radius;
        let weight = match profile {
            0 => 1.,
            1 => t,
            _ => t * t * (3. - 2. * t),
        };
        let axis = if mode == 1 {
            direction
        } else {
            unit(v).unwrap_or(direction)
        };
        let shift = finite(strength * weight)?;
        if mode == 0 && d > 1e-12 && d + shift <= 0. {
            return Err("放射状の引き寄せで中心を越える頂点があります。".into());
        }
        vertices.push(add(p, mul(axis, shift)));
    }
    as_mesh(
        Mesh {
            vertices,
            triangles: mesh.triangles.clone(),
        },
        stop,
    )
}

pub(super) fn run(
    kind: K,
    lists: &[&[Value]],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    match kind {
        K::ScientificAssemblyConnections => output(connections(
            setting(lists, 0, 128)?,
            setting(lists, 1, 128)?,
            setting(lists, 2, 128)?,
            stop,
        )?),
        K::ScientificAssemblyBlocks => blocks(
            setting(lists, 0, 64)?,
            setting(lists, 1, 64)?,
            setting(lists, 2, 64)?,
            scalar(lists, 3)?,
            scalar(lists, 4)?,
            scalar(lists, 5)?,
            scalar(lists, 6)?,
            stop,
        ),
        K::ScientificCirclePacking => packing(
            first(lists, 0)?,
            scalar(lists, 1)?,
            scalar(lists, 2)?,
            setting(lists, 3, 512)?,
            stop,
        ),
        K::ScientificMeshFrameRods => {
            let Value::Mesh(m) = first(lists, 0)? else {
                return Err("メッシュが必要です。".into());
            };
            let rods = frame(
                m,
                scalar(lists, 1)?,
                setting(lists, 2, 32)?,
                integer(scalar(lists, 3)?, 0, 1)? == 1,
                stop,
            )?;
            if integer(scalar(lists, 4)?, 0, 1)? == 1 {
                fuse_rods(rods, stop)
            } else {
                Ok(rods)
            }
        }
        K::ScientificLocalDeform => deform(
            first(lists, 0)?,
            point(lists, 1)?,
            point(lists, 2)?,
            scalar(lists, 3)?,
            scalar(lists, 4)?,
            integer(scalar(lists, 5)?, 0, 2)?,
            integer(scalar(lists, 6)?, 0, 1)?,
            stop,
        ),
        _ => Err("未知の離散設計・変形ノードです。".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_EXPORT: AtomicU64 = AtomicU64::new(0);

    struct ExportDir(std::path::PathBuf);
    impl Drop for ExportDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    // Exercise the real existing writer and reader, including binary STL's
    // float32 quantization. Each returned mesh is audited after rereading.
    fn export_roundtrip(parts: &[Value], name: &str) -> Vec<Mesh> {
        use crate::stl_export::{OutputFormat, numbered_path, write_bodies};

        let serial = NEXT_EXPORT.fetch_add(1, Ordering::Relaxed);
        let dir = ExportDir(std::env::temp_dir().join(format!(
            "nodes-science-export-{}-{serial}",
            std::process::id()
        )));
        std::fs::create_dir_all(&dir.0).unwrap();
        let path = dir.0.join(name);
        let meshes: Vec<Mesh> = parts
            .iter()
            .map(|value| match value {
                Value::Mesh(mesh) => mesh.as_ref().clone(),
                _ => panic!("expected mesh"),
            })
            .collect();
        let written = write_bodies(OutputFormat::StlBinary, &path, &meshes, true).unwrap();
        assert_eq!(written.files.len(), parts.len());
        written
            .files
            .iter()
            .enumerate()
            .map(|(i, file)| {
                assert_eq!(*file, numbered_path(&path, i + 1, parts.len()));
                let bytes = std::fs::read(file).unwrap();
                let imported = crate::import::parse_stl(&bytes, &|| false).unwrap();
                assert!(
                    crate::mesh_fabrication::audit(&imported, &|| false)
                        .unwrap()
                        .closed_oriented()
                );
                assert_eq!(imported.triangles.len(), meshes[i].triangles.len());
                imported
            })
            .collect()
    }

    fn square() -> Mesh {
        Mesh {
            vertices: vec![[0., 0., 0.], [10., 0., 0.], [10., 10., 0.], [0., 10., 0.]],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        }
    }
    #[test]
    fn grid_connections_match_expected_ids() {
        assert_eq!(
            connections(2, 2, 1, &|| false).unwrap(),
            vec![1., 2., 0., 1., 3., 1., 2., 4., 1., 3., 4., 0.]
        );
        assert!(connections(128, 128, 1, &|| false).is_err());
        assert!(connections(2, 2, 1, &|| true).is_err());
    }
    #[test]
    fn mating_boxes_and_numbered_export_paths() {
        let parts = blocks(2, 1, 1, 10., 2., 1., 0.1, &|| false).unwrap();
        assert_eq!(parts.len(), 2);
        let Value::Mesh(a) = &parts[0] else {
            panic!("expected mesh")
        };
        let Value::Mesh(b) = &parts[1] else {
            panic!("expected mesh")
        };
        let vol = |m: &Mesh| crate::mesh_fabrication::signed_volume(m, &|| false).unwrap();
        assert!((vol(a) - 1004.).abs() < 1e-6);
        assert!((vol(b) - (1000. - 2.2 * 2.2 * 1.1)).abs() < 1e-6);
        let overlap = crate::mesh_tools::manifold_boolean::apply(a, b, 2., &|| false).unwrap();
        assert!(overlap.triangles.is_empty() || vol(&overlap).abs() < 1e-8);
        let path = std::path::Path::new("part.stl");
        assert_eq!(
            crate::stl_export::numbered_path(path, 1, 2),
            std::path::PathBuf::from("part_01.stl")
        );
        assert_eq!(
            crate::stl_export::numbered_path(path, 2, 2),
            std::path::PathBuf::from("part_02.stl")
        );
        assert!(blocks(64, 64, 1, 10., 2., 1., 0.1, &|| false).is_err());
        let imported = export_roundtrip(&parts, "part.stl");
        assert!((vol(&imported[0]) - 1004.).abs() < 1e-3);
        assert!((vol(&imported[1]) - 994.676).abs() < 1e-3);
    }
    #[test]
    fn packing_obeys_square_distance() {
        let curve = as_curve(square().vertices, true).unwrap();
        let a = packing(&curve[0], 1., 0.2, 128, &|| false).unwrap();
        assert!(!a.is_empty());
        assert_eq!(a, packing(&curve[0], 1., 0.2, 128, &|| false).unwrap());
        for (j, v) in a.iter().enumerate() {
            let Value::Point(p) = v else {
                panic!("expected point")
            };
            assert!((1. ..=9.).contains(&p[0]) && (1. ..=9.).contains(&p[1]));
            for q in &a[..j] {
                let Value::Point(q) = q else {
                    panic!("expected point")
                };
                assert!(len(sub(*p, *q)) >= 2.2);
            }
        }
        assert!(packing(&curve[0], 1., 0.2, 128, &|| true).is_err());
        let error =
            packing_with_budget(&curve[0], 1., 0.2, 128, Duration::ZERO, &|| false).unwrap_err();
        assert!(error.contains("時間上限"), "{error}");
    }
    #[test]
    fn concave_packing_respects_notch() {
        // L-shaped polygon: [0,6]x[0,3] union [0,3]x[0,6].
        let polygon = as_curve(
            vec![
                [0., 0., 0.],
                [6., 0., 0.],
                [6., 3., 0.],
                [3., 3., 0.],
                [3., 6., 0.],
                [0., 6., 0.],
            ],
            true,
        )
        .unwrap();
        let centers = packing(&polygon[0], 0.5, 0.25, 128, &|| false).unwrap();
        assert!(!centers.is_empty());
        for value in centers {
            let Value::Point(p) = value else {
                panic!("expected point")
            };
            assert!((0.5..=5.5).contains(&p[0]));
            assert!((0.5..=5.5).contains(&p[1]));
            // Distance from the removed upper-right quadrant, including
            // its re-entrant corner, must be at least the radius.
            let distance = (3. - p[0]).max(0.).hypot((3. - p[1]).max(0.));
            assert!(distance >= 0.5);
        }
    }

    fn rectangle_packing(w: f64, h: f64, r: f64, gap: f64, limit: usize) -> Vec<[f64; 3]> {
        let polygon = as_curve(
            vec![[0.0, 0.0, 0.0], [w, 0.0, 0.0], [w, h, 0.0], [0.0, h, 0.0]],
            true,
        )
        .unwrap();
        let values = packing(&polygon[0], r, gap, limit, &|| false).unwrap();
        let repeat = packing(&polygon[0], r, gap, limit, &|| false).unwrap();
        assert_eq!(values, repeat);
        let centers: Vec<_> = values
            .into_iter()
            .map(|value| {
                let Value::Point(p) = value else {
                    panic!("expected point");
                };
                p
            })
            .collect();
        for (i, p) in centers.iter().enumerate() {
            assert!(p[0] >= r && p[0] <= w - r);
            assert!(p[1] >= r && p[1] <= h - r);
            assert_eq!(p[2], 0.0);
            for q in &centers[..i] {
                assert!((p[0] - q[0]).hypot(p[1] - q[1]) >= 2.0 * r + gap);
            }
        }
        centers
    }

    #[test]
    fn packing_exact_tangencies_and_transposed_hex_quality() {
        let strip = rectangle_packing(4.0, 2.0, 1.0, 0.0, 128);
        assert_eq!(strip, vec![[1.0, 1.0, 0.0], [3.0, 1.0, 0.0]]);
        assert_eq!(rectangle_packing(6.0, 6.0, 1.0, 0.0, 128).len(), 9);
        // Horizontal hex grid yields only two; transposed hex grid fits three.
        assert_eq!(rectangle_packing(3.8, 5.0, 1.0, 0.0, 128).len(), 3);
        assert_eq!(rectangle_packing(4.5, 2.0, 1.0, 0.5, 128).len(), 2);
        assert_eq!(rectangle_packing(4.0, 2.0, 1.0, 0.0, 1).len(), 1);
        assert!(rectangle_packing(1.9, 2.0, 1.0, 0.0, 128).is_empty());
    }

    #[test]
    fn packing_quality_performance_fixture() {
        let start = Instant::now();
        let centers = rectangle_packing(30.0, 30.0, 1.0, 0.25, 512);
        let elapsed = start.elapsed();
        // Independent lattice enumeration for the five fixed patterns.
        assert_eq!(centers.len(), 188);
        let utilization = centers.len() as f64 * std::f64::consts::PI / 900.0;
        eprintln!(
            "circle packing: centers={} utilization={:.6} two_runs_us={}",
            centers.len(),
            utilization,
            elapsed.as_micros()
        );
    }

    #[test]
    fn packing_rejects_over_budget_and_mid_search_cancellation() {
        let polygon = as_curve(
            vec![
                [0.0, 0.0, 0.0],
                [1000.0, 0.0, 0.0],
                [1000.0, 1000.0, 0.0],
                [0.0, 1000.0, 0.0],
            ],
            true,
        )
        .unwrap();
        assert!(packing(&polygon[0], 0.01, 0.0, 512, &|| false).is_err());
        let closed = [
            [0.0, 0.0, 0.0],
            [30.0, 0.0, 0.0],
            [30.0, 30.0, 0.0],
            [0.0, 30.0, 0.0],
            [0.0, 0.0, 0.0],
        ];
        let checks = std::cell::Cell::new(0);
        let stop = || {
            checks.set(checks.get() + 1);
            checks.get() >= 25
        };
        assert!(best_packing(&closed, 0.0, 1.0, 0.25, 512, &stop).is_err());
        assert_eq!(checks.get(), 25);
    }

    #[test]
    fn square_boundary_has_four_closed_rods() {
        let m = square();
        let rods = frame(&m, 0.5, 4, true, &|| false).unwrap();
        assert_eq!(rods.len(), 4);
        assert_eq!(frame(&m, 0.5, 4, false, &|| false).unwrap().len(), 5);
        assert!(frame(&m, 0., 4, true, &|| false).is_err());
        assert_eq!(export_roundtrip(&rods, "rod.stl").len(), 4);
        let fused = fuse_rods(rods, &|| false).unwrap();
        let imported = export_roundtrip(&fused, "frame.stl");
        assert_eq!(imported.len(), 1);
        let volume = crate::mesh_fabrication::signed_volume(&imported[0], &|| false).unwrap();
        assert!(volume > 0. && volume <= 20.001);
        // The middle of the 10 mm square remains open. The rods have
        // circumradius 0.5 mm, so no facet centroid can be in this region.
        for triangle in &imported[0].triangles {
            let [a, b, c] = triangle.map(|index| imported[0].vertices[index as usize]);
            let x = (a[0] + b[0] + c[0]) / 3.;
            let y = (a[1] + b[1] + c[1]) / 3.;
            assert!(!((1. ..9.).contains(&x) && (1. ..9.).contains(&y)));
        }
    }
    #[test]
    fn local_center_and_outside_invariants() {
        let m = Value::Mesh(Arc::new(square()));
        let d = deform(&m, [0.; 3], [0., 0., 1.], 5., 2., 2, 1, &|| false).unwrap();
        let Value::Mesh(result) = &d[0] else {
            panic!("expected mesh")
        };
        assert_eq!(result.vertices[0], [0., 0., 2.]);
        assert_eq!(result.vertices[1], [10., 0., 0.]);
        assert_eq!(
            deform(&m, [0.; 3], [0., 0., 1.], 5., 0., 0, 0, &|| false).unwrap(),
            vec![m]
        );
    }

    #[test]
    fn local_falloff_and_radial_crossing() {
        let mesh = Mesh {
            vertices: vec![[0., 0., 0.], [2., 0., 0.], [0., 5., 0.]],
            triangles: vec![[0, 1, 2]],
        };
        let source = Value::Mesh(Arc::new(mesh));
        for (profile, expected) in [(0, 2.), (1, 1.2), (2, 1.296)] {
            let result = deform(&source, [0.; 3], [0., 0., 1.], 5., 2., profile, 1, &|| {
                false
            })
            .unwrap();
            let Value::Mesh(result) = &result[0] else {
                panic!("expected mesh");
            };
            assert_eq!(result.vertices[0], [0., 0., 2.]);
            assert!((result.vertices[1][2] - expected).abs() < 1e-12);
            assert_eq!(result.vertices[2], [0., 5., 0.]);
            assert_eq!(result.triangles, vec![[0, 1, 2]]);
        }
        let radial = deform(&source, [0.; 3], [0., 0., 1.], 5., 1., 0, 0, &|| false).unwrap();
        let Value::Mesh(radial) = &radial[0] else {
            panic!("expected mesh");
        };
        assert_eq!(radial.vertices[1], [3., 0., 0.]);
        assert!(deform(&source, [0.; 3], [0., 0., 1.], 5., -3., 0, 0, &|| false,).is_err());
        assert!(deform(&source, [0.; 3], [0., 0., 1.], 5., 2., 0, 1, &|| true,).is_err());
        let invalid = Value::Mesh(Arc::new(Mesh {
            vertices: vec![[0.; 3], [1., 0., 0.], [2., 0., 0.]],
            triangles: vec![[0, 1, 2]],
        }));
        assert!(deform(&invalid, [0.; 3], [0., 0., 1.], 5., 0., 0, 1, &|| false,).is_err());
    }
}
