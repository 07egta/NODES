//! Intrinsic mesh fields: edge-geodesic distance, contour curves, ripples and
//! heat-equation relief. Everything works on the triangle graph, never on UV
//! coordinates. Written from the mathematics (Dijkstra on mesh edges, explicit
//! diffusion with the umbrella Laplacian); no external code was used.
use crate::engine::{as_mesh, cancelled, finite_point, num};
use crate::model::{Curve, DataType, Mesh, NodeKind, NodeSpec, Value, g, i, n};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap};
use std::sync::Arc;

/// Largest mesh these nodes accept.
const MAX_VERTICES: usize = 100_000;
const MAX_STEPS: usize = 2_000;
const MAX_CONTOURS: usize = 256;

static GEODESIC_CONTOURS: NodeSpec = NodeSpec {
    label: "測地線の等高線",
    category: "メッシュ",
    description: "メッシュの辺に沿った最短距離（辺測地距離）を、指定した点に最も近い頂点から測り、一定間隔の等高線を曲線で取り出します。UV を使いません。距離は辺の折れ線なので真の測地距離より最大でおよそ 10% 大きくなります。",
    keywords: "geodesic distance contour isoline mesh field intrinsic 測地線 距離 等高線 メッシュ 場 曲面上",
    inputs: &[
        g("mesh", "メッシュ", DataType::Mesh),
        g("seed", "起点の点", DataType::Point),
        n("spacing", "等高線の間隔", 5., 0.01, 10000., 0.5),
        i("count", "本数（最大 256）", 12., 1., 256.),
    ],
    output: DataType::Curve,
};

static GEODESIC_RIPPLE: NodeSpec = NodeSpec {
    label: "測地線の波紋",
    category: "メッシュ",
    description: "起点からの辺測地距離に応じて、頂点を法線方向へ sin 波で動かします。曲面の上を同心円状に広がる波紋の模様になります。",
    keywords: "geodesic ripple wave displace relief mesh field 測地線 波紋 波 凹凸 メッシュ 場",
    inputs: &[
        g("mesh", "メッシュ", DataType::Mesh),
        g("seed", "起点の点", DataType::Point),
        n("wavelength", "波長", 10., 0.1, 10000., 0.5),
        n("amplitude", "振幅", 1., -1000., 1000., 0.1),
        n("decay", "減衰距離（0 で減衰なし）", 0., 0., 100000., 1.),
    ],
    output: DataType::Mesh,
};

static DIFFUSE_RELIEF: NodeSpec = NodeSpec {
    label: "熱拡散の凹凸",
    category: "メッシュ",
    description: "起点の頂点を 1 に熱し、熱方程式（ラプラシアンによる拡散）を陽解法で進めた分布に応じて、頂点を法線方向へ動かします。安定のため係数は 0.25 以下に固定し、分布は 0〜1 を超えません。",
    keywords: "heat diffusion pde laplacian relief mesh field 熱 拡散 偏微分方程式 ラプラシアン 凹凸 メッシュ 場",
    inputs: &[
        g("mesh", "メッシュ", DataType::Mesh),
        g("seed", "起点の点", DataType::Point),
        i(
            "steps",
            "拡散の回数（最大 2000）",
            100.,
            0.,
            MAX_STEPS as f64,
        ),
        n("amplitude", "変位の大きさ", 3., -1000., 1000., 0.1),
    ],
    output: DataType::Mesh,
};

pub(crate) fn is_kind(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::MeshGeodesicContours | NodeKind::MeshGeodesicRipple | NodeKind::MeshDiffuseRelief
    )
}

pub(crate) fn spec(kind: NodeKind) -> &'static NodeSpec {
    match kind {
        NodeKind::MeshGeodesicContours => &GEODESIC_CONTOURS,
        NodeKind::MeshGeodesicRipple => &GEODESIC_RIPPLE,
        _ => &DIFFUSE_RELIEF,
    }
}

pub(crate) fn run(
    kind: NodeKind,
    a: &[&Value],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(cancel)?;
    let Some(Value::Mesh(mesh)) = a.first() else {
        return Err("メッシュを接続してください。".into());
    };
    let Some(Value::Point(seed)) = a.get(1) else {
        return Err("起点の点を接続してください。".into());
    };
    check_mesh(
        mesh,
        !matches!(kind, NodeKind::MeshGeodesicContours),
        cancel,
    )?;
    let graph = Graph::new(mesh)?;
    let start = graph.nearest(mesh, *seed)?;
    match kind {
        NodeKind::MeshGeodesicContours => {
            let spacing = num(a, 2)?;
            let count = num(a, 3)?.round() as usize;
            if !(spacing.is_finite() && spacing > 0.) || count == 0 || count > MAX_CONTOURS {
                return Err("間隔は正の数、本数は 1〜256 にしてください。".into());
            }
            let dist = graph.distances(start, cancel)?;
            let curves = contours(mesh, &dist, spacing, count, cancel)?;
            if curves.is_empty() {
                return Err("等高線が見つかりません。間隔を小さくしてください。".into());
            }
            Ok(curves)
        }
        NodeKind::MeshGeodesicRipple => {
            let (wavelength, amplitude, decay) = (num(a, 2)?, num(a, 3)?, num(a, 4)?);
            if !(wavelength.is_finite() && wavelength > 0.) {
                return Err("波長は正の数にしてください。".into());
            }
            let dist = graph.distances(start, cancel)?;
            let values: Vec<f64> = dist
                .iter()
                .map(|d| {
                    if !d.is_finite() {
                        return 0.;
                    }
                    let fade = if decay > 0. { (-d / decay).exp() } else { 1. };
                    (std::f64::consts::TAU * d / wavelength).sin() * fade
                })
                .collect();
            as_mesh(displace(mesh, &values, amplitude), cancel)
        }
        _ => {
            let steps = num(a, 2)?.round() as usize;
            if steps > MAX_STEPS {
                return Err("拡散の回数は 2000 以下にしてください。".into());
            }
            let values = graph.diffuse(start, steps, cancel)?;
            as_mesh(displace(mesh, &values, num(a, 3)?), cancel)
        }
    }
}

fn check_mesh(
    mesh: &Mesh,
    require_orientation: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    if mesh.vertices.is_empty() || mesh.triangles.is_empty() {
        return Err("メッシュが空です。".into());
    }
    if mesh.vertices.len() > MAX_VERTICES {
        return Err("頂点が多すぎます（上限 10 万）。メッシュを粗くしてください。".into());
    }
    // Reuse the existing size, coordinate, index and topology checks before
    // allocating the field graph. Distinct coincident indices and unused
    // vertices are intentionally preserved; no implicit welding or repair.
    let report = crate::mesh_fabrication::audit(mesh, cancel)?;
    if report.degenerate_faces != 0 || report.duplicate_faces != 0 {
        return Err("重複面または退化面があります。先にメッシュを修復してください。".into());
    }
    if report.non_manifold_edges != 0 || report.non_manifold_vertices != 0 {
        return Err("非多様体のメッシュです。先にメッシュを修復してください。".into());
    }
    // Contours depend only on edge lengths; normal displacement also needs
    // consistent local winding. A globally reversed surface remains valid.
    if require_orientation && report.orientation_conflicts != 0 {
        return Err("面の向きが一致していません。先に法線を統一してください。".into());
    }
    Ok(())
}

/// Vertex adjacency with edge lengths.
pub(crate) struct Graph {
    adjacent: Vec<Vec<(usize, f64)>>,
}

#[derive(PartialEq)]
struct Entry(f64, usize);
impl Eq for Entry {}
impl PartialOrd for Entry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Entry {
    // Reversed so that the binary heap pops the smallest distance first.
    fn cmp(&self, other: &Self) -> Ordering {
        other.0.total_cmp(&self.0).then(other.1.cmp(&self.1))
    }
}

fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

impl Graph {
    pub(crate) fn new(mesh: &Mesh) -> Result<Self, String> {
        let mut edges: BTreeMap<(usize, usize), f64> = BTreeMap::new();
        for t in &mesh.triangles {
            for e in 0..3 {
                let (p, q) = (t[e] as usize, t[(e + 1) % 3] as usize);
                if p == q {
                    continue;
                }
                let (Some(a), Some(b)) = (mesh.vertices.get(p), mesh.vertices.get(q)) else {
                    return Err("メッシュの頂点番号が範囲外です。".into());
                };
                edges.insert((p.min(q), p.max(q)), dist3(*a, *b));
            }
        }
        let mut adjacent = vec![Vec::new(); mesh.vertices.len()];
        for ((p, q), w) in edges {
            adjacent[p].push((q, w));
            adjacent[q].push((p, w));
        }
        Ok(Self { adjacent })
    }

    pub(crate) fn nearest(&self, mesh: &Mesh, p: [f64; 3]) -> Result<usize, String> {
        if !finite_point(p) {
            return Err("起点の座標が無効です。".into());
        }
        mesh.vertices
            .iter()
            .enumerate()
            .filter(|(index, _)| !self.adjacent[*index].is_empty())
            .min_by(|x, y| dist3(*x.1, p).total_cmp(&dist3(*y.1, p)))
            .map(|(index, _)| index)
            .ok_or_else(|| "辺を持つ頂点がありません。".into())
    }

    /// Shortest edge-path length from `start` to every vertex (infinite if unreachable).
    pub(crate) fn distances(
        &self,
        start: usize,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<f64>, String> {
        let mut dist = vec![f64::INFINITY; self.adjacent.len()];
        let mut heap = BinaryHeap::new();
        dist[start] = 0.;
        heap.push(Entry(0., start));
        let mut popped = 0usize;
        while let Some(Entry(d, v)) = heap.pop() {
            popped += 1;
            if popped & 4095 == 0 {
                cancelled(cancel)?;
            }
            if d > dist[v] {
                continue;
            }
            for &(w, len) in &self.adjacent[v] {
                let next = d + len;
                if next < dist[w] {
                    dist[w] = next;
                    heap.push(Entry(next, w));
                }
            }
        }
        Ok(dist)
    }

    /// Explicit heat steps `u += 0.25 * mean(neighbour - u)`; the coefficient keeps the
    /// scheme monotone, so values stay inside [0, 1] and the source relaxes smoothly.
    pub(crate) fn diffuse(
        &self,
        start: usize,
        steps: usize,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<f64>, String> {
        let mut u = vec![0.; self.adjacent.len()];
        u[start] = 1.;
        let mut next = u.clone();
        for step in 0..steps {
            if step % 8 == 0 {
                cancelled(cancel)?;
            }
            for (v, list) in self.adjacent.iter().enumerate() {
                if v.is_multiple_of(512) {
                    cancelled(cancel)?;
                }
                if list.is_empty() {
                    continue;
                }
                let mean = list.iter().map(|(w, _)| u[*w]).sum::<f64>() / list.len() as f64;
                next[v] = u[v] + 0.25 * (mean - u[v]);
            }
            std::mem::swap(&mut u, &mut next);
        }
        Ok(u)
    }
}

fn vertex_normals(mesh: &Mesh) -> Vec<[f64; 3]> {
    let mut sum = vec![[0.; 3]; mesh.vertices.len()];
    for t in &mesh.triangles {
        let (a, b, c) = (
            mesh.vertices[t[0] as usize],
            mesh.vertices[t[1] as usize],
            mesh.vertices[t[2] as usize],
        );
        let (u, v) = (
            [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
            [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
        );
        let cr = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        for index in t {
            for k in 0..3 {
                sum[*index as usize][k] += cr[k];
            }
        }
    }
    for s in &mut sum {
        let len = (s[0] * s[0] + s[1] * s[1] + s[2] * s[2]).sqrt();
        if len > 1e-12 {
            *s = [s[0] / len, s[1] / len, s[2] / len];
        } else {
            *s = [0.; 3];
        }
    }
    sum
}

fn displace(mesh: &Mesh, values: &[f64], amplitude: f64) -> Mesh {
    let normals = vertex_normals(mesh);
    let vertices = mesh
        .vertices
        .iter()
        .zip(normals.iter().zip(values))
        .map(|(p, (nrm, v))| {
            let s = amplitude * v;
            [p[0] + nrm[0] * s, p[1] + nrm[1] * s, p[2] + nrm[2] * s]
        })
        .collect();
    Mesh {
        vertices,
        triangles: mesh.triangles.clone(),
    }
}

/// Iso-lines of the vertex field at `spacing * k` (k = 1..=count), chained into polylines.
fn contours(
    mesh: &Mesh,
    dist: &[f64],
    spacing: f64,
    count: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    for k in 1..=count {
        cancelled(cancel)?;
        let level = spacing * k as f64;
        // Crossing points keyed by mesh edge; each triangle joins two of them.
        let mut points: BTreeMap<(u32, u32), [f64; 3]> = BTreeMap::new();
        let mut links: Vec<((u32, u32), (u32, u32))> = Vec::new();
        for (i, t) in mesh.triangles.iter().enumerate() {
            if i.is_multiple_of(512) {
                cancelled(cancel)?;
            }
            let mut hits: Vec<(u32, u32)> = Vec::with_capacity(2);
            for e in 0..3 {
                let (p, q) = (t[e], t[(e + 1) % 3]);
                let (dp, dq) = (dist[p as usize], dist[q as usize]);
                if !dp.is_finite() || !dq.is_finite() || (dp < level) == (dq < level) {
                    continue;
                }
                let key = (p.min(q), p.max(q));
                let (a, b) = (mesh.vertices[p as usize], mesh.vertices[q as usize]);
                // Interpolation exactly at an endpoint must retain that vertex's
                // coordinates, even when evaluating the edge in the opposite order.
                points.entry(key).or_insert_with(|| {
                    if dp == level {
                        a
                    } else if dq == level {
                        b
                    } else {
                        let s = (level - dp) / (dq - dp);
                        [
                            a[0] + (b[0] - a[0]) * s,
                            a[1] + (b[1] - a[1]) * s,
                            a[2] + (b[2] - a[2]) * s,
                        ]
                    }
                });
                hits.push(key);
            }
            if hits.len() == 2 {
                links.push((hits[0], hits[1]));
            }
        }
        let mut adjacent: BTreeMap<(u32, u32), Vec<(u32, u32)>> = BTreeMap::new();
        for (i, (a, b)) in links.iter().enumerate() {
            if i.is_multiple_of(512) {
                cancelled(cancel)?;
            }
            adjacent.entry(*a).or_default().push(*b);
            adjacent.entry(*b).or_default().push(*a);
        }
        let mut seen: BTreeMap<(u32, u32), bool> = BTreeMap::new();
        // Start from chain ends first so open lines run end to end.
        let mut order: Vec<(u32, u32)> = adjacent
            .iter()
            .filter(|(_, v)| v.len() == 1)
            .map(|(key, _)| *key)
            .collect();
        order.extend(adjacent.keys().copied());
        for (i, first) in order.into_iter().enumerate() {
            if i.is_multiple_of(512) {
                cancelled(cancel)?;
            }
            if seen.contains_key(&first) {
                continue;
            }
            let mut chain = vec![first];
            seen.insert(first, true);
            let mut cur = first;
            loop {
                if chain.len().is_multiple_of(512) {
                    cancelled(cancel)?;
                }
                let next = adjacent
                    .get(&cur)
                    .and_then(|list| list.iter().find(|c| !seen.contains_key(*c)).copied());
                let Some(next) = next else { break };
                seen.insert(next, true);
                chain.push(next);
                cur = next;
            }
            let closed =
                chain.len() > 2 && adjacent.get(&cur).is_some_and(|list| list.contains(&first));
            let mut pts: Vec<[f64; 3]> = chain
                .iter()
                .filter_map(|key| points.get(key).copied())
                .collect();
            // Keep crossings distinct while chaining: a zero-length link may
            // connect two real segments at a level vertex. Only remove the
            // repeated positions after building the full chain.
            pts.dedup();
            if closed && pts.len() > 1 && pts.first() == pts.last() {
                pts.pop();
            }
            if pts.len() >= 2 {
                let closed = closed && pts.len() > 2;
                out.push(curve(pts, closed)?);
            }
            if out.len() > 4096 {
                return Err("等高線が多すぎます。間隔を広げてください。".into());
            }
        }
    }
    Ok(out)
}

fn curve(points: Vec<[f64; 3]>, closed: bool) -> Result<Value, String> {
    let geometry = crate::curve_geometry::CurveGeometry::nurbs(
        crate::curve_geometry::NurbsCurve::polyline(points.clone(), closed)?,
    );
    Ok(Value::Curve(Arc::new(Curve {
        points,
        closed,
        geometry: Some(geometry),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Flat square grid of `n` x `n` cells with side `n`, one unit per cell.
    fn grid(n: usize) -> Mesh {
        let mut mesh = Mesh::default();
        for y in 0..=n {
            for x in 0..=n {
                mesh.vertices.push([x as f64, y as f64, 0.]);
            }
        }
        let w = (n + 1) as u32;
        for y in 0..n as u32 {
            for x in 0..n as u32 {
                let p = y * w + x;
                mesh.triangles.push([p, p + 1, p + w + 1]);
                mesh.triangles.push([p, p + w + 1, p + w]);
            }
        }
        mesh
    }

    #[test]
    fn edge_distance_along_a_grid_line_is_exact_and_never_below_euclid() {
        let mesh = grid(10);
        let graph = Graph::new(&mesh).unwrap();
        let d = graph.distances(0, &|| false).unwrap();
        assert!((d[10] - 10.).abs() < 1e-9);
        for (index, p) in mesh.vertices.iter().enumerate() {
            assert!(d[index] + 1e-9 >= p[0].hypot(p[1]));
        }
    }

    #[test]
    fn diffusion_stays_in_unit_range_and_spreads_from_the_seed() {
        let mesh = grid(12);
        let graph = Graph::new(&mesh).unwrap();
        let u = graph.diffuse(6 * 13 + 6, 60, &|| false).unwrap();
        assert!(u.iter().all(|v| (0. ..=1.).contains(v)));
        assert!(u[6 * 13 + 6] > u[6 * 13 + 9]);
        assert!(u[6 * 13 + 9] > u[0]);
        assert!(u[6 * 13 + 7] > 0.);
    }

    #[test]
    fn contours_are_chained_polylines_at_the_right_distance() {
        let mesh = grid(12);
        let graph = Graph::new(&mesh).unwrap();
        let d = graph.distances(0, &|| false).unwrap();
        let curves = contours(&mesh, &d, 4., 2, &|| false).unwrap();
        assert!(!curves.is_empty());
        for value in &curves {
            let Value::Curve(c) = value else {
                panic!("curve expected")
            };
            assert!(c.points.len() >= 2);
        }
    }

    #[test]
    fn exact_maximum_vertex_does_not_emit_a_zero_length_curve() {
        let mesh = Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 2., 0.]],
            triangles: vec![[0, 1, 2]],
        };
        let seed = Value::Point(mesh.vertices[0]);
        let mesh = Value::Mesh(Arc::new(mesh));
        let contours = |spacing, count| {
            run(
                NodeKind::MeshGeodesicContours,
                &[&mesh, &seed, &Value::Number(spacing), &Value::Number(count)],
                &|| false,
            )
        };
        let curves = contours(1., 2.).unwrap();
        assert_eq!(curves.len(), 1);
        let Value::Curve(c) = &curves[0] else {
            panic!("curve expected")
        };
        assert_eq!(c.points, [[1., 0., 0.], [0., 1., 0.]]);
        assert!(!c.closed);
        assert!(contours(2., 1.).is_err());
    }

    #[test]
    fn exact_level_vertex_still_connects_two_real_segments() {
        let mesh = Mesh {
            vertices: vec![
                [0., 0., 0.],
                [-1., 0., 0.],
                [0., -1., 0.],
                [1., 0., 0.],
                [0., 1., 0.],
            ],
            triangles: vec![[0, 1, 2], [0, 2, 3], [0, 3, 4], [0, 4, 1]],
        };
        let values = contours(&mesh, &[1., 0., 0., 2., 2.], 1., 1, &|| false).unwrap();
        let [Value::Curve(c)] = values.as_slice() else {
            panic!("one curve expected")
        };
        assert_eq!(c.points.len(), 3);
        assert_eq!(c.points[1], mesh.vertices[0]);
        assert!(c.points.contains(&[0.5, -0.5, 0.]));
        assert!(c.points.contains(&[-0.5, 0.5, 0.]));
        assert!(!c.closed);
    }

    #[test]
    fn exact_level_boundary_edges_still_make_a_closed_ring() {
        let mesh = Mesh {
            vertices: vec![
                [0., 0., 0.],
                [-1., 0., 0.],
                [0., -1., 0.],
                [1., 0., 0.],
                [0., 1., 0.],
            ],
            triangles: vec![[0, 1, 2], [0, 2, 3], [0, 3, 4], [0, 4, 1]],
        };
        let values = contours(&mesh, &[0., 1., 1., 1., 1.], 1., 1, &|| false).unwrap();
        let [Value::Curve(c)] = values.as_slice() else {
            panic!("one curve expected")
        };
        assert!(c.closed);
        assert_eq!(c.points.len(), 4);
        assert!(mesh.vertices[1..].iter().all(|v| c.points.contains(v)));
    }

    #[test]
    fn ripple_moves_vertices_along_the_normal_only() {
        let mesh = grid(8);
        let args = [
            Value::Mesh(Arc::new(mesh)),
            Value::Point([0., 0., 0.]),
            Value::Number(4.),
            Value::Number(1.),
            Value::Number(0.),
        ];
        let refs: Vec<&Value> = args.iter().collect();
        let out = run(NodeKind::MeshGeodesicRipple, &refs, &|| false).unwrap();
        let Value::Mesh(m) = &out[0] else {
            panic!("mesh expected")
        };
        assert!(m.vertices.iter().any(|p| p[2].abs() > 0.1));
        assert!(m.vertices.iter().all(|p| p[2].abs() <= 1. + 1e-9));
    }

    fn defect_square() -> Mesh {
        Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        }
    }

    fn run_defect_fixture(mesh: &Mesh, kind: NodeKind) -> Result<Vec<Value>, String> {
        let (first, second) = match kind {
            NodeKind::MeshGeodesicContours => (0.5, 1.),
            NodeKind::MeshGeodesicRipple => (4., 2.),
            _ => (0., 2.),
        };
        let args = [
            Value::Mesh(Arc::new(mesh.clone())),
            Value::Point([0., 0., 0.]),
            Value::Number(first),
            Value::Number(second),
            Value::Number(0.),
        ];
        let refs: Vec<&Value> = args.iter().collect();
        run(kind, &refs, &|| false)
    }

    #[test]
    fn defective_faces_and_nonmanifold_fans_are_rejected_by_all_field_nodes() {
        let mut repeated = defect_square();
        repeated.triangles[0] = [0, 0, 1];
        let collinear = Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [2., 0., 0.]],
            triangles: vec![[0, 1, 2]],
        };
        let mut coincident = defect_square();
        coincident.vertices[2] = coincident.vertices[1];
        let mut duplicate = defect_square();
        duplicate.triangles.push([2, 1, 0]);
        let mut three_faces = defect_square();
        three_faces.vertices.push([0., 0., 1.]);
        three_faces.triangles.push([0, 2, 4]);
        let bowtie = Mesh {
            vertices: vec![
                [0., 0., 0.],
                [1., 0., 0.],
                [0., 1., 0.],
                [-1., 0., 0.],
                [0., -1., 0.],
            ],
            triangles: vec![[0, 1, 2], [0, 3, 4]],
        };
        for (mesh, diagnostic) in [
            (repeated, "退化面"),
            (collinear, "退化面"),
            (coincident, "退化面"),
            (duplicate, "重複面"),
            (three_faces, "非多様体"),
            (bowtie, "非多様体"),
        ] {
            for kind in [
                NodeKind::MeshGeodesicContours,
                NodeKind::MeshGeodesicRipple,
                NodeKind::MeshDiffuseRelief,
            ] {
                let result = run_defect_fixture(&mesh, kind);
                assert!(matches!(result, Err(ref e) if e.contains(diagnostic)));
            }
        }
    }

    #[test]
    fn field_input_checks_invalid_indices_coordinates_and_face_budget() {
        let mut mesh = defect_square();
        mesh.triangles[0][2] = u32::MAX;
        assert!(check_mesh(&mesh, false, &|| false).is_err());
        mesh = defect_square();
        mesh.vertices[1][0] = f64::NAN;
        assert!(check_mesh(&mesh, false, &|| false).is_err());
        mesh = defect_square();
        mesh.triangles = vec![[0, 1, 2]; crate::model::MAX_TRIANGLES + 1];
        assert!(matches!(
            check_mesh(&mesh, false, &|| false),
            Err(ref e) if e.contains("上限") || e.contains("大きすぎ")
        ));
    }

    #[test]
    fn coincident_indices_and_isolated_vertices_are_not_welded_or_displaced() {
        let mesh = Mesh {
            vertices: vec![
                [0., 0., 0.],
                [1., 0., 0.],
                [0., 1., 0.],
                [0., 0., 0.],
                [-1., 0., 0.],
                [0., -1., 0.],
                [0., 0., 0.],
            ],
            triangles: vec![[0, 1, 2], [3, 4, 5]],
        };
        check_mesh(&mesh, true, &|| false).unwrap();
        let graph = Graph::new(&mesh).unwrap();
        let distances = graph.distances(0, &|| false).unwrap();
        assert_eq!(distances[..3], [0., 1., 1.]);
        assert!(distances[3..].iter().all(|d| d.is_infinite()));
        let result = run_defect_fixture(&mesh, NodeKind::MeshDiffuseRelief).unwrap();
        let [Value::Mesh(out)] = result.as_slice() else {
            panic!("mesh expected")
        };
        assert_eq!(out.vertices[0], [0., 0., 2.]);
        assert_eq!(out.vertices[1..], mesh.vertices[1..]);
        assert_eq!(out.triangles, mesh.triangles);
    }

    #[test]
    fn local_winding_conflict_is_only_rejected_for_normal_displacement() {
        let mesh = defect_square();
        let mut conflict = mesh.clone();
        conflict.triangles[1].swap(1, 2);
        for kind in [NodeKind::MeshGeodesicRipple, NodeKind::MeshDiffuseRelief] {
            assert!(matches!(
                run_defect_fixture(&conflict, kind),
                Err(ref e) if e.contains("面の向き")
            ));
        }
        let expected = run_defect_fixture(&mesh, NodeKind::MeshGeodesicContours).unwrap();
        let actual = run_defect_fixture(&conflict, NodeKind::MeshGeodesicContours).unwrap();
        let ([Value::Curve(expected)], [Value::Curve(actual)]) =
            (expected.as_slice(), actual.as_slice())
        else {
            panic!("one contour expected")
        };
        assert_eq!(actual.points, expected.points);
        assert_eq!(actual.closed, expected.closed);
    }

    #[test]
    fn globally_reversed_winding_preserves_the_opposite_normal_direction() {
        let mesh = defect_square();
        let mut reversed = mesh.clone();
        for triangle in &mut reversed.triangles {
            triangle.swap(1, 2);
        }
        for (input, expected_z) in [(mesh, 2.), (reversed, -2.)] {
            let result = run_defect_fixture(&input, NodeKind::MeshDiffuseRelief).unwrap();
            let [Value::Mesh(out)] = result.as_slice() else {
                panic!("mesh expected")
            };
            assert_eq!(out.vertices[0], [0., 0., expected_z]);
            assert_eq!(out.vertices[1..], input.vertices[1..]);
            assert_eq!(out.triangles, input.triangles);
        }
    }

    #[test]
    fn cancellation_is_checked_inside_contour_scans_and_diffusion_steps() {
        let mesh = grid(32);
        let graph = Graph::new(&mesh).unwrap();
        let distances = graph.distances(0, &|| false).unwrap();
        let calls = std::cell::Cell::new(0);
        let cancel = || {
            calls.set(calls.get() + 1);
            calls.get() >= 3
        };
        assert!(contours(&mesh, &distances, 1., 1, &cancel).is_err());
        calls.set(0);
        assert!(graph.diffuse(0, 1, &cancel).is_err());
    }

    #[test]
    fn missing_seed_is_a_message() {
        let args = [Value::Mesh(Arc::new(grid(2))), Value::Number(1.)];
        let refs: Vec<&Value> = args.iter().collect();
        assert!(run(NodeKind::MeshDiffuseRelief, &refs, &|| false).is_err());
    }
}
