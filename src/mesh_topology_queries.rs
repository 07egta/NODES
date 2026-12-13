//! Indexed-triangle topology queries; no coordinate welding or geometric validity claim.
use crate::engine::{cancelled, num};
use crate::mesh_fabrication::{boundary_loops, face_component_ids};
use crate::mesh_tools::raw_check;
use crate::model::{DataType, InputSpec, MAX_ITEMS, Mesh, NodeKind, NodeSpec, Value, g, i};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, Weak};

pub mod adjacency;
use adjacency::Incidence;

struct CachedIncidence {
    mesh: Weak<Mesh>,
    index: Arc<Incidence>,
}

// Keep at most one validated index. Weak identity prevents stale hits after
// Arc::make_mut or replacement, without pinning a potentially large Mesh.
// Never hold the lock during validation, construction, or a query.
static LAST_INCIDENCE: Mutex<Option<CachedIncidence>> = Mutex::new(None);

fn cached_incidence(mesh: &Arc<Mesh>) -> Option<Arc<Incidence>> {
    let cache = LAST_INCIDENCE.lock().ok()?;
    let entry = cache.as_ref()?;
    (entry.mesh.as_ptr() == Arc::as_ptr(mesh)).then(|| Arc::clone(&entry.index))
}

fn remember_incidence(mesh: &Arc<Mesh>, index: &Arc<Incidence>) {
    if let Ok(mut cache) = LAST_INCIDENCE.lock() {
        *cache = Some(CachedIncidence {
            mesh: Arc::downgrade(mesh),
            index: Arc::clone(index),
        });
    }
}

const M: InputSpec = g("mesh", "メッシュ", DataType::Mesh);
const V: InputSpec = i("vertex", "頂点番号", 0., 0., 249999.);
const F: InputSpec = i("facet", "面番号", 0., 0., 499999.);
const A: InputSpec = i("a", "辺の始点番号", 0., 0., 249999.);
const B: InputSpec = i("b", "辺の終点番号", 1., 0., 249999.);
const START_FACE: InputSpec = i("start", "開始面番号", 0., 0., 500000.);
const RING: InputSpec = i("ring", "境界ループ番号", 0., 0., 499999.);
const START_VERTEX: InputSpec = i("start", "ループ内開始位置", 0., 0., 250000.);
const COUNT: InputSpec = i("count", "最大取得数", 16384., 1., 16384.);

macro_rules! specs {
    ($($kind:ident => ($label:literal, $desc:literal, $keywords:literal, [$($input:expr),*]);)+) => {
        pub fn spec(kind: NodeKind) -> &'static NodeSpec {
            match kind {
                $(NodeKind::$kind => {
                    static S: NodeSpec = NodeSpec {
                        label: $label,
                        category: "立体",
                        description: $desc,
                        keywords: $keywords,
                        inputs: &[$($input),*],
                        output: DataType::Number,
                    };
                    &S
                },)+
                _ => unreachable!("mesh incidence spec dispatch"),
            }
        }
    };
}

specs! {
    MeshVertexNeighbours => ("メッシュ隣接頂点", "指定頂点と辺を共有する頂点番号の重複なし昇順リスト。0始まり。同一座標でも異なる番号は別頂点。", "mesh vertex neighbours neighbors adjacency 隣接 頂点 位相", [M, V]);
    MeshVertexFacets => ("メッシュ頂点接続面", "指定頂点を含む三角形の面番号を昇順で出力。0始まり。孤立頂点は空リスト。", "mesh vertex facets incident faces 接続 面 位相", [M, V]);
    MeshEdgeFacets => ("メッシュ辺接続面", "2つの頂点番号で指定した辺に接続する面番号を昇順で出力。未接続は空リスト、非多様体辺も全接続面を返す。0始まり。", "mesh edge facets incident faces 接続 辺 面 位相", [M, A, B]);
    MeshFacetNeighbours => ("メッシュ隣接面", "指定三角形と辺を共有する他の面番号を昇順で出力。頂点だけを共有する面は含めない。0始まり。", "mesh facet face neighbours neighbors adjacency 隣接 面 位相", [M, F]);
    MeshVertexValenceAt => ("指定頂点の次数", "指定頂点に辺でつながる異なる頂点の数を出力。孤立頂点は0。全頂点のリストを作らず大きなメッシュでも照会できます。", "mesh vertex valence degree at index 次数 頂点", [M, V]);
    MeshFaceComponentIds => ("メッシュ面の連結成分番号", "開始面から指定数まで、元の面番号順に共有辺で連結する成分番号を出力。成分番号は最小面番号の順に0始まり。末尾で短くなります。", "mesh face component ids connected islands labels 面 連結 成分 番号", [M, START_FACE, COUNT]);
    MeshBoundaryLoopIndices => ("メッシュ境界ループ頂点番号", "指定境界ループの元の頂点番号を面の向き順に出力。開始位置から指定数まで。閉じる頂点は繰り返さず、分岐や向き不整合はエラー。", "mesh boundary loop vertex indices naked edge 境界 輪郭 頂点 番号", [M, RING, START_VERTEX, COUNT]);
}

fn index(value: f64, len: usize) -> Result<usize, String> {
    if !value.is_finite() || value < 0. || value.fract() != 0. || value >= len as f64 {
        Err("メッシュ番号は範囲内の整数で指定してください。".into())
    } else {
        Ok(value as usize)
    }
}

fn bounded_push(out: &mut Vec<Value>, index: usize) -> Result<(), String> {
    if out.len() >= MAX_ITEMS {
        return Err("接続番号の個数が上限を超えました。".into());
    }
    out.push(Value::Number(index as f64));
    Ok(())
}

/// A bounded page, permitting an empty page at exactly the end. No silent
/// fractional or out-of-range conversion, and no unbounded output allocation.
fn page(start: f64, count: f64, len: usize) -> Result<std::ops::Range<usize>, String> {
    let start = index(start, len.saturating_add(1))?;
    let count = index(count, MAX_ITEMS + 1)?;
    if count == 0 {
        return Err("取得数は1以上にしてください。".into());
    }
    Ok(start..start.saturating_add(count).min(len))
}

/// Reuse a validated compact incidence table for repeated queries of the same
/// immutable mesh snapshot. Uses original indices, not coordinate welding.
pub fn run(kind: NodeKind, args: &[&Value], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    let Some(Value::Mesh(mesh)) = args.first().copied() else {
        return Err("メッシュを接続してください。".into());
    };
    cancelled(stop)?;
    if kind == NodeKind::MeshFaceComponentIds {
        let range = page(num(args, 1)?, num(args, 2)?, mesh.triangles.len())?;
        let labels = face_component_ids(mesh, stop)?;
        cancelled(stop)?;
        return Ok(labels[range]
            .iter()
            .map(|&id| Value::Number(id as f64))
            .collect());
    }
    if kind == NodeKind::MeshBoundaryLoopIndices {
        let rings = boundary_loops(mesh, stop)?;
        let ring = &rings[index(num(args, 1)?, rings.len())?];
        let range = page(num(args, 2)?, num(args, 3)?, ring.len())?;
        cancelled(stop)?;
        return Ok(ring[range]
            .iter()
            .map(|&v| Value::Number(v as f64))
            .collect());
    }
    let cached = cached_incidence(mesh);
    if cached.is_none() {
        raw_check(mesh, stop)?;
    }
    let is_facet = kind == NodeKind::MeshFacetNeighbours;
    let limit = if is_facet {
        mesh.triangles.len()
    } else {
        mesh.vertices.len()
    };
    let selected = index(num(args, 1)?, limit)?;
    let vertex = selected as u32;
    let other = if kind == NodeKind::MeshEdgeFacets {
        let v = index(num(args, 2)?, mesh.vertices.len())?;
        if v == selected {
            return Err("辺には異なる2つの頂点番号が必要です。".into());
        }
        Some(v as u32)
    } else {
        None
    };
    let incidence = match cached {
        Some(index) => index,
        None => {
            let index = Arc::new(Incidence::build(
                mesh.vertices.len(),
                &mesh.triangles,
                stop,
            )?);
            cancelled(stop)?;
            remember_incidence(mesh, &index);
            index
        }
    };
    let mut out = Vec::new();
    let mut neighbours = BTreeSet::new();
    match kind {
        NodeKind::MeshVertexNeighbours | NodeKind::MeshVertexValenceAt => {
            // The valence is a scalar, so it is bounded by the vertex count
            // rather than the list-output budget.
            let valence_only = kind == NodeKind::MeshVertexValenceAt;
            for (i, &face) in incidence.vertex_faces(vertex).iter().enumerate() {
                if i.is_multiple_of(512) {
                    cancelled(stop)?;
                }
                for v in mesh.triangles[face as usize] {
                    if v != vertex {
                        neighbours.insert(v);
                        if !valence_only && neighbours.len() > MAX_ITEMS {
                            return Err("隣接頂点の個数が上限を超えました。".into());
                        }
                    }
                }
            }
            if valence_only {
                cancelled(stop)?;
                return Ok(vec![Value::Number(neighbours.len() as f64)]);
            }
        }
        NodeKind::MeshVertexFacets => {
            for (i, &face) in incidence.vertex_faces(vertex).iter().enumerate() {
                if i.is_multiple_of(512) {
                    cancelled(stop)?;
                }
                bounded_push(&mut out, face as usize)?;
            }
        }
        NodeKind::MeshEdgeFacets => {
            let Some(other) = other else {
                return Err("辺には異なる2つの頂点番号が必要です。".into());
            };
            incidence.visit_edge_faces(vertex, other, stop, |face| {
                bounded_push(&mut out, face as usize)
            })?;
        }
        NodeKind::MeshFacetNeighbours => {
            let [a, b, c] = mesh.triangles[selected];
            for (a, b) in [(a, b), (b, c), (c, a)] {
                incidence.visit_edge_faces(a, b, stop, |face| {
                    if face != vertex {
                        neighbours.insert(face);
                        if neighbours.len() > MAX_ITEMS {
                            return Err("接続番号の個数が上限を超えました。".into());
                        }
                    }
                    Ok(())
                })?;
            }
        }
        _ => return Err("未対応のメッシュ位相照会です。".into()),
    }
    for (i, v) in neighbours.into_iter().enumerate() {
        if i.is_multiple_of(512) {
            cancelled(stop)?;
        }
        bounded_push(&mut out, v as usize)?;
    }
    cancelled(stop)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Value {
        // Faces 0 and 1 share an edge; face 2 shares only vertex 0 with face 0.
        // Vertex 7 has the same position as 0, but a different index.
        Value::Mesh(Arc::new(Mesh {
            vertices: vec![
                [0., 0., 0.],
                [1., 0., 0.],
                [0., 1., 0.],
                [1., 1., 0.],
                [-1., 0., 0.],
                [0., -1., 0.],
                [2., 2., 0.],
                [0., 0., 0.],
                [0., 0., 1.],
            ],
            triangles: vec![[0, 1, 2], [1, 3, 2], [0, 4, 5], [7, 6, 8]],
        }))
    }

    fn query(kind: NodeKind, mesh: &Value, a: f64, b: f64) -> Result<Vec<Value>, String> {
        run(kind, &[mesh, &Value::Number(a), &Value::Number(b)], &|| {
            false
        })
    }

    fn numbers(values: &[usize]) -> Vec<Value> {
        values.iter().map(|&i| Value::Number(i as f64)).collect()
    }

    #[test]
    fn vertex_queries_are_sorted_and_index_based() {
        let m = sample();
        assert_eq!(
            query(NodeKind::MeshVertexNeighbours, &m, 0., 0.).unwrap(),
            numbers(&[1, 2, 4, 5])
        );
        assert_eq!(
            query(NodeKind::MeshVertexFacets, &m, 0., 0.).unwrap(),
            numbers(&[0, 2])
        );
        assert_eq!(
            query(NodeKind::MeshVertexFacets, &m, 7., 0.).unwrap(),
            numbers(&[3])
        );
    }

    #[test]
    fn edges_and_facets_ignore_point_only_contacts() {
        let m = sample();
        assert_eq!(
            query(NodeKind::MeshEdgeFacets, &m, 2., 1.).unwrap(),
            numbers(&[0, 1])
        );
        assert_eq!(
            query(NodeKind::MeshFacetNeighbours, &m, 0., 0.).unwrap(),
            numbers(&[1])
        );
        assert!(
            query(NodeKind::MeshEdgeFacets, &m, 0., 3.)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn non_manifold_edge_returns_all_incident_facets() {
        let m = Value::Mesh(Arc::new(Mesh {
            vertices: vec![
                [0., 0., 0.],
                [1., 0., 0.],
                [0., 1., 0.],
                [0., -1., 0.],
                [0., 0., 1.],
                [9., 9., 9.],
            ],
            triangles: vec![[0, 1, 2], [1, 0, 3], [0, 1, 4]],
        }));
        assert_eq!(
            query(NodeKind::MeshEdgeFacets, &m, 0., 1.).unwrap(),
            numbers(&[0, 1, 2])
        );
        assert_eq!(
            query(NodeKind::MeshFacetNeighbours, &m, 0., 0.).unwrap(),
            numbers(&[1, 2])
        );
        assert!(
            query(NodeKind::MeshVertexNeighbours, &m, 5., 0.)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn invalid_index_and_cancel_are_errors() {
        let m = sample();
        for v in [-1., 0.5, 9., f64::NAN, f64::INFINITY] {
            assert!(query(NodeKind::MeshVertexFacets, &m, v, 0.).is_err());
        }
        assert!(query(NodeKind::MeshEdgeFacets, &m, 0., 0.).is_err());
        assert!(
            run(
                NodeKind::MeshVertexFacets,
                &[&m, &Value::Number(0.)],
                &|| true
            )
            .is_err()
        );
        let bad = Value::Mesh(Arc::new(Mesh {
            vertices: vec![[0., 0., 0.]],
            triangles: vec![[0, 0, 0]],
        }));
        assert!(query(NodeKind::MeshVertexFacets, &bad, 0., 0.).is_err());
    }

    #[test]
    fn output_budget_is_checked() {
        let m = Value::Mesh(Arc::new(Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            triangles: vec![[0, 1, 2]; MAX_ITEMS + 1],
        }));
        assert!(query(NodeKind::MeshVertexFacets, &m, 0., 0.).is_err());
    }

    #[test]
    fn duplicate_faces_and_snapshot_edits_preserve_exact_ids() {
        let mut m = sample();
        assert_eq!(
            query(NodeKind::MeshFacetNeighbours, &m, 0., 0.).unwrap(),
            numbers(&[1])
        );
        if let Value::Mesh(mesh) = &mut m {
            Arc::make_mut(mesh).triangles.extend([[2, 1, 0], [0, 1, 2]]);
        }
        assert_eq!(
            query(NodeKind::MeshFacetNeighbours, &m, 0., 0.).unwrap(),
            numbers(&[1, 4, 5])
        );
        assert_eq!(
            query(NodeKind::MeshEdgeFacets, &m, 1., 2.).unwrap(),
            numbers(&[0, 1, 4, 5])
        );
        if let Value::Mesh(mesh) = &mut m {
            Arc::make_mut(mesh).triangles.push([0, 0, 1]);
        }
        assert!(query(NodeKind::MeshVertexFacets, &m, 7., 0.).is_err());
    }

    #[test]
    fn selected_valence_matches_neighbour_count_and_preserves_isolated_vertices() {
        let m = sample();
        for v in 0..9 {
            let neighbours = query(NodeKind::MeshVertexNeighbours, &m, v as f64, 0.).unwrap();
            assert_eq!(
                query(NodeKind::MeshVertexValenceAt, &m, v as f64, 0.).unwrap(),
                numbers(&[neighbours.len()])
            );
        }
    }

    #[test]
    fn high_valence_has_a_scalar_result_even_when_the_list_is_too_large() {
        let n = MAX_ITEMS + 1;
        let m = Value::Mesh(Arc::new(Mesh {
            vertices: vec![[0., 0., 0.]; n + 1],
            triangles: (1..n).map(|v| [0, v as u32, v as u32 + 1]).collect(),
        }));
        assert!(query(NodeKind::MeshVertexNeighbours, &m, 0., 0.).is_err());
        assert_eq!(
            query(NodeKind::MeshVertexValenceAt, &m, 0., 0.).unwrap(),
            numbers(&[n])
        );
    }

    #[test]
    fn component_pages_keep_original_face_order() {
        let m = sample();
        // Faces 0 and 1 share an edge. Face 2 touches only at a vertex.
        assert_eq!(
            query(NodeKind::MeshFaceComponentIds, &m, 0., 4.).unwrap(),
            numbers(&[0, 0, 1, 2])
        );
        assert_eq!(
            query(NodeKind::MeshFaceComponentIds, &m, 1., 2.).unwrap(),
            numbers(&[0, 1])
        );
        assert_eq!(
            query(NodeKind::MeshFaceComponentIds, &m, 3., 4.).unwrap(),
            numbers(&[2])
        );
        assert!(
            query(NodeKind::MeshFaceComponentIds, &m, 4., 1.)
                .unwrap()
                .is_empty()
        );
        for (a, b) in [(0.5, 1.), (5., 1.), (0., 0.), (0., 16385.)] {
            assert!(query(NodeKind::MeshFaceComponentIds, &m, a, b).is_err());
        }
    }

    #[test]
    fn boundary_indices_follow_winding_and_support_pages() {
        let m = Value::Mesh(Arc::new(Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [1., 1., 0.]],
            triangles: vec![[0, 1, 2], [1, 3, 2]],
        }));
        let ring = |r, a, b| {
            run(
                NodeKind::MeshBoundaryLoopIndices,
                &[&m, &Value::Number(r), &Value::Number(a), &Value::Number(b)],
                &|| false,
            )
        };
        assert_eq!(ring(0., 0., 4.).unwrap(), numbers(&[0, 1, 3, 2]));
        assert_eq!(ring(0., 1., 2.).unwrap(), numbers(&[1, 3]));
        assert!(ring(0., 4., 1.).unwrap().is_empty());
        assert!(ring(1., 0., 4.).is_err());
        assert!(ring(0., 5., 1.).is_err());
    }

    fn grid(w: usize, h: usize) -> Mesh {
        let mut vertices = Vec::with_capacity((w + 1) * (h + 1));
        let mut triangles = Vec::with_capacity(2 * w * h);
        for y in 0..=h {
            for x in 0..=w {
                vertices.push([x as f64, y as f64, 0.]);
            }
        }
        for y in 0..h {
            for x in 0..w {
                let a = (y * (w + 1) + x) as u32;
                let b = a + 1;
                let c = a + (w + 1) as u32;
                let d = c + 1;
                triangles.extend([[a, b, d], [a, d, c]]);
            }
        }
        Mesh {
            vertices,
            triangles,
        }
    }

    #[test]
    fn near_model_limit_and_oversize_are_explicit() {
        let m = grid(499, 499);
        let mid = (249 * 500 + 249) as f64;
        let v = Value::Mesh(Arc::new(m));
        assert_eq!(
            query(NodeKind::MeshVertexValenceAt, &v, mid, 0.).unwrap(),
            numbers(&[6])
        );
        let large = grid(1000, 500);
        assert_eq!(large.triangles.len(), 1_000_000);
        // The public graph path refuses this oversized input.
        let large = Value::Mesh(Arc::new(large));
        assert!(query(NodeKind::MeshVertexValenceAt, &large, 0., 0.).is_err());
    }

    #[test]
    #[ignore = "opt-in end-to-end node benchmark within production size limits"]
    fn benchmark_topology_node_outputs() {
        use std::hint::black_box;
        use std::time::Instant;
        for (w, h) in [(100, 100), (499, 499)] {
            let m = Value::Mesh(Arc::new(grid(w, h)));
            let selected = Value::Number(((h / 2) * (w + 1) + w / 2) as f64);
            let zero = Value::Number(0.);
            let page_size = Value::Number(MAX_ITEMS as f64);
            let cases: [(NodeKind, &[&Value], usize); 5] = [
                (NodeKind::MeshVertexNeighbours, &[&m, &selected], 6),
                (NodeKind::MeshVertexValenceAt, &[&m, &selected], 1),
                (NodeKind::MeshFacetNeighbours, &[&m, &zero], 2),
                (
                    NodeKind::MeshFaceComponentIds,
                    &[&m, &zero, &page_size],
                    MAX_ITEMS,
                ),
                (
                    NodeKind::MeshBoundaryLoopIndices,
                    &[&m, &zero, &zero, &page_size],
                    2 * (w + h),
                ),
            ];
            for (kind, args, expected) in cases {
                let mut times = Vec::new();
                for iteration in 0..6 {
                    let start = Instant::now();
                    let out = run(kind, black_box(args), &|| false).unwrap();
                    let elapsed = start.elapsed().as_secs_f64() * 1000.;
                    assert_eq!(out.len(), expected);
                    black_box(out);
                    if iteration != 0 {
                        times.push(elapsed);
                    }
                }
                times.sort_by(f64::total_cmp);
                println!(
                    "{kind:?} faces={} ms_p50={:.3} ms_p95={:.3}",
                    2 * w * h,
                    times[2],
                    times[4]
                );
            }
        }
    }

    #[test]
    fn catalog_registration() {
        for kind in [
            NodeKind::MeshVertexNeighbours,
            NodeKind::MeshVertexFacets,
            NodeKind::MeshEdgeFacets,
            NodeKind::MeshFacetNeighbours,
            NodeKind::MeshVertexValenceAt,
            NodeKind::MeshFaceComponentIds,
            NodeKind::MeshBoundaryLoopIndices,
        ] {
            assert!(NodeKind::all().contains(&kind));
            assert!(crate::graph_api::permitted(kind));
            assert_eq!(kind.spec().output, DataType::Number);
            let encoded = serde_json::to_string(&kind).unwrap();
            assert_eq!(serde_json::from_str::<NodeKind>(&encoded).unwrap(), kind);
        }
    }
}
