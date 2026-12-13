//! Node-local mesh output adapters for #1408.
//! Reuses the exact-position topology view; never changes native mesh indices.
//! These are not registered graph ports until the native evaluator can route them.
//! Each input mesh occupies path {source path; item index}; row trees append
//! a local zero-based index. Empty lists have explicit empty branches.

use crate::data_tree::{validate_path, validate_topology};
use crate::engine::cancelled;
use crate::mesh_tools::tick;
use crate::mesh_topology_view::{MeshTopologyView, TopologyVertexId};
use crate::model::{Curve, DataType, MAX_ITEMS, MAX_TOTAL_WEIGHT, Mesh, Tree, Value};
use crate::multi_port::OutputPort;
use std::sync::Arc;

/// GH1 Mesh Edges order. Native Curve is a two-point open line proxy.
pub const EDGE_PORTS: [OutputPort; 3] = [
    OutputPort {
        id: 1,
        label: "E1",
        kind: DataType::Curve,
    },
    OutputPort {
        id: 2,
        label: "E2",
        kind: DataType::Curve,
    },
    OutputPort {
        id: 3,
        label: "E3",
        kind: DataType::Curve,
    },
];

/// Native topology projection. Raw face rows and topology face rows use
/// original face IDs; edge rows use lexicographic topology endpoint IDs.
#[derive(Debug)]
pub struct TopologyOutputs {
    pub vertices: Tree,
    pub raw_to_topology: Tree,
    pub members: Tree,
    pub vertex_faces: Tree,
    pub vertex_neighbours: Tree,
    pub edge_vertices: Tree,
    pub edge_faces: Tree,
    pub raw_face_vertices: Tree,
    pub topology_face_vertices: Tree,
    pub face_neighbours: Tree,
}

/// Each output independently observes the existing tree capacity constraints.
#[derive(Default)]
struct Lane {
    tree: Tree,
    items: usize,
    weight: usize,
}

impl Lane {
    fn put(&mut self, path: &[u32], values: Vec<Value>) -> Result<(), String> {
        validate_path(path)?;
        let items = self.items.saturating_add(values.len());
        let weight = values.iter().fold(
            self.weight.saturating_add(path.len() + 1),
            |total, value| total.saturating_add(value.weight()),
        );
        if self.tree.branches.len() >= MAX_ITEMS
            || items > MAX_ITEMS
            || weight > MAX_TOTAL_WEIGHT / 2
        {
            return Err("メッシュ出力がデータツリーの上限を超えました。".into());
        }
        if self.tree.branches.contains_key(path) {
            return Err("メッシュ出力パスが重複しています。".into());
        }
        self.tree.branches.insert(path.to_vec(), values);
        self.items = items;
        self.weight = weight;
        Ok(())
    }

    fn row(&mut self, path: &[u32], row: usize, values: Vec<Value>) -> Result<(), String> {
        let path = child(path, row)?;
        self.put(&path, values)
    }
}

fn child(path: &[u32], index: usize) -> Result<Vec<u32>, String> {
    let mut result = path.to_vec();
    result.push(u32::try_from(index).map_err(|_| "出力番号が範囲外です。")?);
    validate_path(&result)?;
    Ok(result)
}

fn each_mesh(
    input: &Tree,
    stop: &dyn Fn() -> bool,
    mut visit: impl FnMut(&[u32], Option<&Arc<Mesh>>) -> Result<(), String>,
) -> Result<(), String> {
    cancelled(stop)?;
    validate_topology(input)?;
    for (path, items) in &input.branches {
        cancelled(stop)?;
        if items.is_empty() {
            visit(&child(path, 0)?, None)?;
        }
        for (index, value) in items.iter().enumerate() {
            tick(index, stop)?;
            let Value::Mesh(mesh) = value else {
                return Err("メッシュを接続してください。".into());
            };
            visit(&child(path, index)?, Some(mesh))?;
        }
    }
    cancelled(stop)
}

fn numbers(ids: impl IntoIterator<Item = usize>) -> Vec<Value> {
    ids.into_iter().map(|id| Value::Number(id as f64)).collect()
}

/// E1 (one incident face), E2 (two), E3 (three or more). The three
/// ports share one topology build per mesh and never duplicate an edge.
/// No claim of exact Rhino internal edge-ID or endpoint orientation order.
pub fn mesh_edges(input: &Tree, stop: &dyn Fn() -> bool) -> Result<[Tree; 3], String> {
    let mut lanes: [Lane; 3] = std::array::from_fn(|_| Lane::default());
    each_mesh(input, stop, |path, mesh| {
        let mut lists: [Vec<Value>; 3] = std::array::from_fn(|_| Vec::new());
        if let Some(mesh) = mesh {
            let view = MeshTopologyView::build(mesh, stop)?;
            for (i, ((a, b), faces)) in view.edges().enumerate() {
                tick(i, stop)?;
                let lane = match faces.len() {
                    1 => 0,
                    2 => 1,
                    3.. => 2,
                    _ => return Err("隣接面がない辺です。".into()),
                };
                if lists[lane].len() >= MAX_ITEMS - lanes[lane].items {
                    return Err("メッシュ辺の出力が上限を超えました。".into());
                }
                lists[lane].push(Value::Curve(Arc::new(Curve {
                    points: vec![view.points()[a.0], view.points()[b.0]],
                    closed: false,
                    geometry: None,
                })));
            }
        }
        for (lane, list) in lanes.iter_mut().zip(lists) {
            lane.put(path, list)?;
        }
        Ok(())
    })?;
    Ok(lanes.map(|lane| lane.tree))
}

/// Project index and incidence tables without rerunning or changing topology.
/// A row tree has one branch per local entity (including isolated vertices).
/// If that entity set is empty, row 0 is an empty placeholder; consult the
/// corresponding vertices/edge/face rows to determine cardinality.
pub fn mesh_topology(input: &Tree, stop: &dyn Fn() -> bool) -> Result<TopologyOutputs, String> {
    let mut lanes: [Lane; 10] = std::array::from_fn(|_| Lane::default());
    each_mesh(input, stop, |path, mesh| {
        let empty = Mesh::default();
        let mesh = mesh.map(Arc::as_ref).unwrap_or(&empty);
        let view = MeshTopologyView::build(mesh, stop)?;
        if mesh.vertices.len() > MAX_ITEMS || mesh.triangles.len() > MAX_ITEMS {
            return Err("メッシュ位相出力が上限を超えました。".into());
        }
        let points = view.points();
        lanes[0].put(path, points.iter().copied().map(Value::Point).collect())?;
        let mapping = (0..mesh.vertices.len())
            .map(|i| {
                view.topology_id(i)
                    .map(|id| Value::Number(id.0 as f64))
                    .ok_or("位相頂点番号がありません。")
            })
            .collect::<Result<Vec<_>, _>>()?;
        lanes[1].put(path, mapping)?;

        let mut neighbours = vec![Vec::new(); points.len()];
        let mut edge_count = 0;
        for (edge_id, ((a, b), faces)) in view.edges().enumerate() {
            tick(edge_id, stop)?;
            lanes[5].row(path, edge_id, numbers([a.0, b.0]))?;
            lanes[6].row(path, edge_id, numbers(faces.iter().copied()))?;
            neighbours[a.0].push(b.0);
            neighbours[b.0].push(a.0);
            edge_count += 1;
        }
        if edge_count == 0 {
            lanes[5].row(path, 0, Vec::new())?;
            lanes[6].row(path, 0, Vec::new())?;
        }

        for (index, mut adjacent) in neighbours.into_iter().enumerate() {
            tick(index, stop)?;
            let id = TopologyVertexId(index);
            let members = view
                .mesh_vertex_indices(id)
                .ok_or("位相頂点がありません。")?;
            let faces = view.vertex_faces(id).ok_or("位相頂点がありません。")?;
            adjacent.sort_unstable();
            lanes[2].row(path, index, numbers(members.iter().copied()))?;
            lanes[3].row(path, index, numbers(faces.iter().copied()))?;
            lanes[4].row(path, index, numbers(adjacent))?;
        }
        if points.is_empty() {
            for lane in &mut lanes[2..5] {
                lane.row(path, 0, Vec::new())?;
            }
        }

        for (index, triangle) in mesh.triangles.iter().enumerate() {
            tick(index, stop)?;
            let ids = view.face_vertices(index).ok_or("位相面がありません。")?;
            lanes[7].row(path, index, numbers(triangle.map(|i| i as usize)))?;
            lanes[8].row(path, index, numbers(ids.map(|id| id.0)))?;
            lanes[9].row(path, index, numbers(view.face_neighbours(index, stop)?))?;
        }
        if mesh.triangles.is_empty() {
            for lane in &mut lanes[7..10] {
                lane.row(path, 0, Vec::new())?;
            }
        }
        Ok(())
    })?;
    let [
        vertices,
        raw_to_topology,
        members,
        vertex_faces,
        vertex_neighbours,
        edge_vertices,
        edge_faces,
        raw_face_vertices,
        topology_face_vertices,
        face_neighbours,
    ] = lanes.map(|lane| lane.tree);
    Ok(TopologyOutputs {
        vertices,
        raw_to_topology,
        members,
        vertex_faces,
        vertex_neighbours,
        edge_vertices,
        edge_faces,
        raw_face_vertices,
        topology_face_vertices,
        face_neighbours,
    })
}

/// GH1 Face Normals C/N order. N is the existing native Point vector proxy.
/// IDs 0-3 remain available to the existing primary and XYZ contract.
pub const FACE_NORMAL_PORTS: [OutputPort; 2] = [
    OutputPort {
        id: 4,
        label: "C",
        kind: DataType::Point,
    },
    OutputPort {
        id: 5,
        label: "N",
        kind: DataType::Point,
    },
];

/// Face centres and oriented face normals in original triangle order.
/// Reuses the existing face-normal kernel and its errors/output limit.
pub fn face_normals(input: &Tree, stop: &dyn Fn() -> bool) -> Result<[Tree; 2], String> {
    let mut centres = Lane::default();
    let mut normals = Lane::default();
    each_mesh(input, stop, |path, mesh| {
        let mut points = Vec::new();
        let mut directions = Vec::new();
        if let Some(mesh) = mesh {
            let value = Value::Mesh(Arc::clone(mesh));
            directions = crate::mesh_fabrication::run_item(
                crate::model::NodeKind::MeshNormals,
                &[&value],
                stop,
            )?;
            if directions.len() != mesh.triangles.len() {
                return Err("面と法線の数が一致しません。".into());
            }
            for (i, triangle) in mesh.triangles.iter().enumerate() {
                tick(i, stop)?;
                let [a, b, c] = triangle.map(|id| mesh.vertices[id as usize]);
                points.push(Value::Point(std::array::from_fn(|axis| {
                    (a[axis] + b[axis] + c[axis]) / 3.
                })));
            }
        }
        centres.put(path, points)?;
        normals.put(path, directions)
    })?;
    Ok([centres.tree, normals.tree])
}
