//! Local indexed-triangle incidence queries; no coordinate welding or geometric validity claim.
use crate::engine::{cancelled, num};
use crate::mesh_tools::raw_check;
use crate::model::{DataType, InputSpec, MAX_ITEMS, Mesh, NodeKind, NodeSpec, Value, g, i};
use std::collections::BTreeSet;

const M: InputSpec = g("mesh", "メッシュ", DataType::Mesh);
const V: InputSpec = i("vertex", "頂点番号", 0., 0., 249999.);
const F: InputSpec = i("facet", "面番号", 0., 0., 499999.);
const A: InputSpec = i("a", "辺の始点番号", 0., 0., 249999.);
const B: InputSpec = i("b", "辺の終点番号", 1., 0., 249999.);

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

/// One scan per matched item; no global adjacency allocation for a local query.
/// Uses original vertex indices, even when two coordinates are equal.
pub fn run(kind: NodeKind, args: &[&Value], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    let Some(Value::Mesh(mesh)) = args.first().copied() else {
        return Err("メッシュを接続してください。".into());
    };
    cancelled(stop)?;
    raw_check(mesh, stop)?;
    let mesh: &Mesh = mesh;
    let is_facet = kind == NodeKind::MeshFacetNeighbours;
    let limit = if is_facet {
        mesh.triangles.len()
    } else {
        mesh.vertices.len()
    };
    let selected = index(num(args, 1)?, limit)?;
    let selected_vertex = selected as u32;
    let other = if kind == NodeKind::MeshEdgeFacets {
        let v = index(num(args, 2)?, mesh.vertices.len())?;
        if v == selected {
            return Err("辺には異なる2つの頂点番号が必要です。".into());
        }
        Some(v as u32)
    } else {
        None
    };
    let target = if is_facet {
        Some(mesh.triangles[selected])
    } else {
        None
    };
    let mut out = Vec::new();
    let mut neighbours = BTreeSet::new();
    for (f, t) in mesh.triangles.iter().enumerate() {
        if f.is_multiple_of(512) {
            cancelled(stop)?;
        }
        if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] {
            return Err("同じ頂点番号を繰り返す面は位相を照会できません。".into());
        }
        match kind {
            NodeKind::MeshVertexNeighbours if t.contains(&selected_vertex) => {
                for &v in t {
                    if v != selected_vertex {
                        neighbours.insert(v);
                        if neighbours.len() > MAX_ITEMS {
                            return Err("隣接頂点の個数が上限を超えました。".into());
                        }
                    }
                }
            }
            NodeKind::MeshVertexFacets if t.contains(&selected_vertex) => {
                bounded_push(&mut out, f)?;
            }
            NodeKind::MeshEdgeFacets
                if t.contains(&selected_vertex) && other.is_some_and(|v| t.contains(&v)) =>
            {
                bounded_push(&mut out, f)?;
            }
            NodeKind::MeshFacetNeighbours if f != selected => {
                if let Some(target) = target {
                    if t.iter().filter(|v| target.contains(v)).count() >= 2 {
                        bounded_push(&mut out, f)?;
                    }
                }
            }
            NodeKind::MeshVertexNeighbours
            | NodeKind::MeshVertexFacets
            | NodeKind::MeshEdgeFacets
            | NodeKind::MeshFacetNeighbours => {}
            _ => return Err("未対応のメッシュ位相照会です。".into()),
        }
    }
    cancelled(stop)?;
    for v in neighbours {
        bounded_push(&mut out, v as usize)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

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
    fn catalog_registration() {
        for kind in [
            NodeKind::MeshVertexNeighbours,
            NodeKind::MeshVertexFacets,
            NodeKind::MeshEdgeFacets,
            NodeKind::MeshFacetNeighbours,
        ] {
            assert!(NodeKind::all().contains(&kind));
            assert!(crate::graph_api::permitted(kind));
            assert_eq!(kind.spec().output, DataType::Number);
        }
    }
}
