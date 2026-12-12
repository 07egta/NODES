use nodes::engine::Evaluator;
use nodes::gh_params_mesh::run_item;
use nodes::mesh_fabrication::{
    audit, boundary_loops, signed_volume, split_islands, topology_summary,
};
use nodes::mesh_tools::fill_holes;
use nodes::model::{Graph, MAX_VERTICES, Mesh, NodeId, NodeKind as K, Value};
use nodes::persistence::{Project, decode_project};
use std::f64::consts::TAU;
use std::sync::Arc;

fn go() -> bool {
    false
}

fn tetra() -> Mesh {
    Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        triangles: vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]],
    }
}

fn torus(n: usize, k: usize) -> Mesh {
    let mut m = Mesh::default();
    for i in 0..n {
        let u = TAU * i as f64 / n as f64;
        for j in 0..k {
            let v = TAU * j as f64 / k as f64;
            m.vertices
                .push([(3. + v.cos()) * u.cos(), (3. + v.cos()) * u.sin(), v.sin()]);
        }
    }
    let idx = |i: usize, j: usize| ((i % n) * k + j % k) as u32;
    for i in 0..n {
        for j in 0..k {
            let (a, b, c, d) = (idx(i, j), idx(i + 1, j), idx(i + 1, j + 1), idx(i, j + 1));
            m.triangles.extend([[a, b, c], [a, c, d]]);
        }
    }
    m
}

#[test]
fn sphere_topology_and_torus_have_different_euler_characteristics() {
    let s = topology_summary(&tetra(), &go).unwrap();
    assert_eq!(
        (s.vertices, s.edges, s.faces, s.euler_surface),
        (4, 6, 4, 2)
    );
    assert_eq!((s.edge_components, s.boundary_edges), (1, 0));
    assert!(boundary_loops(&tetra(), &go).unwrap().is_empty());
    let t = torus(16, 12);
    let s = topology_summary(&t, &go).unwrap();
    assert_eq!((s.vertices, s.edges, s.faces), (192, 576, 384));
    assert_eq!(
        (s.euler_all, s.edge_components, s.boundary_edges),
        (0, 1, 0)
    );
    assert!(audit(&t, &go).unwrap().closed_oriented());
    assert!(boundary_loops(&t, &go).unwrap().is_empty());
}

#[test]
fn oriented_open_ring_and_isolated_vertex() {
    let mut m = tetra();
    m.triangles.remove(0);
    m.vertices.push([8., 8., 8.]);
    let s = topology_summary(&m, &go).unwrap();
    assert_eq!(
        (s.isolated_vertices, s.euler_all, s.euler_surface),
        (1, 2, 1)
    );
    assert_eq!(s.boundary_edges, 3);
    assert_eq!(boundary_loops(&m, &go).unwrap(), vec![vec![0, 1, 2]]);
    let cap = fill_holes(&m, 3, &go).unwrap();
    assert!(audit(&cap, &go).unwrap().closed_oriented());
    assert!((signed_volume(&cap, &go).unwrap() - 1. / 6.).abs() < 1e-12);
}

#[test]
fn separate_shells_preserve_winding_and_geometry() {
    let mut m = tetra();
    let other = tetra();
    m.vertices
        .extend(other.vertices.iter().map(|p| [p[0] + 5., p[1], p[2]]));
    m.triangles
        .extend(other.triangles.iter().map(|t| t.map(|v| v + 4)));
    let s = topology_summary(&m, &go).unwrap();
    assert_eq!((s.edge_components, s.euler_surface), (2, 4));
    let out = split_islands(&m, &go).unwrap();
    assert_eq!(out.len(), 2);
    for island in out {
        assert_eq!((island.vertices.len(), island.triangles.len()), (4, 4));
        assert!((signed_volume(&island, &go).unwrap() - 1. / 6.).abs() < 1e-12);
    }
}

#[test]
fn vertex_contact_is_not_edge_connectivity() {
    let m = Mesh {
        vertices: vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [-1., 0., 0.],
            [0., -1., 0.],
        ],
        triangles: vec![[0, 1, 2], [0, 3, 4]],
    };
    assert_eq!(topology_summary(&m, &go).unwrap().edge_components, 2);
    assert!(boundary_loops(&m, &go).is_err());
    let out = split_islands(&m, &go).unwrap();
    assert_eq!(out.len(), 2);
    assert_eq!(out[0].triangles, vec![[0, 1, 2]]);
    assert_eq!(out[1].vertices[0], [0.; 3]);
}

#[test]
fn non_manifold_edge_and_bad_faces_are_not_silently_repaired() {
    let mut m = tetra();
    m.vertices.push([0., -1., 0.]);
    m.triangles.push([0, 1, 4]);
    assert_eq!(topology_summary(&m, &go).unwrap().edge_components, 1);
    assert!(boundary_loops(&m, &go).is_err());
    assert_eq!(split_islands(&m, &go).unwrap()[0].triangles.len(), 5);
    for bad in [[0, 2, 1], [0, 0, 1], [0, 1, 99]] {
        let mut m = tetra();
        m.triangles.push(bad);
        assert!(topology_summary(&m, &go).is_err());
        assert!(boundary_loops(&m, &go).is_err());
        assert!(split_islands(&m, &go).is_err());
    }
    let mut reversed = tetra();
    reversed.triangles[1].swap(1, 2);
    assert!(boundary_loops(&reversed, &go).is_err());
}

// These oracles are authored as literal indexed-edge sets, not derived from
// the production topology map. 1/2/3+ means incident triangle occurrences.
// The native MeshEdges node exposes all edges in one output; the GH E1/E2/E3
// multi-port adapter is developed independently in PR #1455.
type EdgeSegment = ([f64; 3], [f64; 3]);

fn edge_segments(mesh: &Mesh, kind: K) -> Result<Vec<EdgeSegment>, String> {
    let value = Value::Mesh(std::sync::Arc::new(mesh.clone()));
    nodes::mesh_fabrication::run_item(kind, &[&value], &go)?
        .into_iter()
        .map(|value| match value {
            Value::Curve(curve) if !curve.closed && curve.points.len() == 2 => {
                Ok((curve.points[0], curve.points[1]))
            }
            _ => Err("expected an open two-point edge curve".to_string()),
        })
        .collect()
}

fn edge_ids(mesh: &Mesh, kind: K) -> Result<std::collections::BTreeSet<(u32, u32)>, String> {
    let segments = edge_segments(mesh, kind)?;
    let mut keys = std::collections::BTreeSet::new();
    for (a, b) in segments {
        let x = mesh
            .vertices
            .iter()
            .position(|p| *p == a)
            .ok_or("missing endpoint")? as u32;
        let y = mesh
            .vertices
            .iter()
            .position(|p| *p == b)
            .ok_or("missing endpoint")? as u32;
        if x == y || !keys.insert((x.min(y), x.max(y))) {
            return Err("duplicate or collapsed edge".into());
        }
    }
    Ok(keys)
}

fn keys(edges: &[(u32, u32)]) -> std::collections::BTreeSet<(u32, u32)> {
    edges.iter().copied().collect()
}

#[test]
fn mesh_edge_classes_closed_and_open_fixtures() {
    // A closed tetrahedron: six two-face edges, no boundary/nonmanifold edges.
    let closed = tetra();
    let tetra_edges = keys(&[(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)]);
    assert_eq!(edge_ids(&closed, K::MeshEdges).unwrap(), tetra_edges);
    assert!(edge_ids(&closed, K::MeshBoundary).unwrap().is_empty());
    assert!(edge_ids(&closed, K::MeshNonManifold).unwrap().is_empty());

    // An open triangulated square: four naked rim edges and one shared diagonal.
    let open = Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
    };
    let boundary = keys(&[(0, 1), (1, 2), (2, 3), (0, 3)]);
    let interior = keys(&[(0, 2)]);
    let all: std::collections::BTreeSet<_> = boundary.union(&interior).copied().collect();
    assert_eq!(edge_ids(&open, K::MeshEdges).unwrap(), all);
    assert_eq!(edge_ids(&open, K::MeshBoundary).unwrap(), boundary);
    assert_eq!(
        edge_ids(&open, K::MeshEdges)
            .unwrap()
            .difference(&boundary)
            .copied()
            .collect::<std::collections::BTreeSet<_>>(),
        interior
    );
    assert!(edge_ids(&open, K::MeshNonManifold).unwrap().is_empty());
    assert_eq!(audit(&open, &go).unwrap().boundary_edges, 4);

    // Winding reversal does not change undirected edge class membership.
    let mut reverse = open.clone();
    for face in &mut reverse.triangles {
        face.swap(1, 2);
    }
    for kind in [K::MeshEdges, K::MeshBoundary, K::MeshNonManifold] {
        assert_eq!(
            edge_ids(&open, kind).unwrap(),
            edge_ids(&reverse, kind).unwrap()
        );
    }
}

#[test]
fn mesh_edge_classes_nonmanifold_duplicate_and_components() {
    // Three triangles use edge (0,1); six remaining spokes are naked.
    let fan = Mesh {
        vertices: vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [0., -1., 0.],
            [0., 0., 1.],
        ],
        triangles: vec![[0, 1, 2], [1, 0, 3], [0, 1, 4]],
    };
    let rim = keys(&[(0, 2), (1, 2), (0, 3), (1, 3), (0, 4), (1, 4)]);
    let shared = keys(&[(0, 1)]);
    assert_eq!(edge_ids(&fan, K::MeshBoundary).unwrap(), rim);
    assert_eq!(edge_ids(&fan, K::MeshNonManifold).unwrap(), shared);
    assert_eq!(edge_ids(&fan, K::MeshEdges).unwrap().len(), 7);
    let report = audit(&fan, &go).unwrap();
    assert_eq!((report.boundary_edges, report.non_manifold_edges), (6, 1));

    // Two copies of one face are separate face occurrences, not a topology
    // repair. Their three shared edges have incidence two (interior).
    let duplicate = Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        triangles: vec![[0, 1, 2], [2, 1, 0]],
    };
    assert_eq!(edge_ids(&duplicate, K::MeshEdges).unwrap().len(), 3);
    assert!(edge_ids(&duplicate, K::MeshBoundary).unwrap().is_empty());
    assert!(edge_ids(&duplicate, K::MeshNonManifold).unwrap().is_empty());
    assert_eq!(audit(&duplicate, &go).unwrap().duplicate_faces, 1);
    // A third duplicate promotes every edge to 3-face nonmanifold.
    let mut triple = duplicate.clone();
    triple.triangles.push([0, 1, 2]);
    assert_eq!(edge_ids(&triple, K::MeshEdges).unwrap().len(), 3);
    assert_eq!(
        edge_ids(&triple, K::MeshNonManifold).unwrap(),
        keys(&[(0, 1), (0, 2), (1, 2)])
    );
    assert!(edge_ids(&triple, K::MeshBoundary).unwrap().is_empty());

    // Two disconnected closed tetrahedra, separate indices, 12 interior edges.
    let mut shells = tetra();
    shells.vertices.extend(
        tetra()
            .vertices
            .into_iter()
            .map(|p| [p[0] + 5., p[1], p[2]]),
    );
    shells
        .triangles
        .extend(tetra().triangles.into_iter().map(|f| f.map(|v| v + 4)));
    assert_eq!(edge_ids(&shells, K::MeshEdges).unwrap().len(), 12);
    assert!(edge_ids(&shells, K::MeshBoundary).unwrap().is_empty());
    assert!(edge_ids(&shells, K::MeshNonManifold).unwrap().is_empty());
    assert_eq!(topology_summary(&shells, &go).unwrap().edge_components, 2);
}

#[test]
fn mesh_edge_classification_empty_invalid_and_cancel() {
    let empty = Mesh::default();
    for kind in [K::MeshEdges, K::MeshBoundary, K::MeshNonManifold] {
        assert!(edge_segments(&empty, kind).unwrap().is_empty());
        let value = Value::Mesh(std::sync::Arc::new(tetra()));
        assert!(nodes::mesh_fabrication::run_item(kind, &[&value], &|| true).is_err());
    }
    let invalid = Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        triangles: vec![[0, 1, 99]],
    };
    for kind in [K::MeshEdges, K::MeshBoundary, K::MeshNonManifold] {
        assert!(edge_segments(&invalid, kind).is_err());
    }
}

#[test]
fn nonplanar_boundary_is_not_fan_filled() {
    let m = Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 0.4], [0., 1., 0.]],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
    };
    assert_eq!(boundary_loops(&m, &go).unwrap()[0].len(), 4);
    assert!(fill_holes(&m, 4, &go).is_err());
}

#[test]
fn cancel_and_size_limit() {
    let m = tetra();
    assert!(topology_summary(&m, &|| true).is_err());
    assert!(boundary_loops(&m, &|| true).is_err());
    assert!(split_islands(&m, &|| true).is_err());
    let m = Mesh {
        vertices: vec![[0.; 3]; MAX_VERTICES + 1],
        triangles: Vec::new(),
    };
    assert!(topology_summary(&m, &go).is_err());
}

#[test]
fn editable_graph_roundtrip_and_expected_counts() {
    let project: Project = serde_json::from_str(include_str!(
        "../examples/mesh-fabrication/topology-laboratory.morph"
    ))
    .unwrap();
    project.validate().unwrap();
    let json = serde_json::to_string(&project).unwrap();
    let restored: Project = serde_json::from_str(&json).unwrap();
    assert_eq!(project, restored);
    let evaluation = Evaluator::default().evaluate(&restored.graph, &go);
    let stats = evaluation.outputs[&2].as_ref().unwrap();
    let numbers: Vec<f64> = stats
        .branches
        .values()
        .flatten()
        .map(|v| v.number().unwrap())
        .collect();
    assert_eq!(numbers, vec![8., 18., 11., 0., 1., 3., 1., 1.]);
    let curves = evaluation.outputs[&3].as_ref().unwrap();
    let values: Vec<_> = curves.branches.values().flatten().collect();
    assert_eq!(values.len(), 1);
    assert!(matches!(values[0], Value::Curve(c) if c.closed && c.points.len() == 3));
    assert_eq!(evaluation.outputs[&4].as_ref().unwrap().item_count(), 1);
}

fn ray_point(g: &mut Graph, xyz: [f64; 3]) -> NodeId {
    let id = g.add(K::Point, [0.; 2]).unwrap();
    for (key, value) in ["x", "y", "z"].into_iter().zip(xyz) {
        g.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    id
}

fn ray_cube(g: &mut Graph) -> NodeId {
    let mesh = g.add(K::Box, [0.; 2]).unwrap();
    for key in ["width", "depth", "height"] {
        g.node_mut(mesh).unwrap().params.insert(key.into(), 10.);
    }
    mesh
}

#[test]
fn saved_rays_include_origin_hit_once_and_still_exclude_behind() {
    let mut g = Graph::default();
    let mesh = ray_cube(&mut g);
    let mut checks = Vec::new();
    for (origin, direction, hits) in [
        (
            [-5., 1., 2.],
            [1., 0., 0.],
            vec![[-5., 1., 2.], [5., 1., 2.]],
        ),
        ([-5., 1., 2.], [-1., 0., 0.], vec![[-5., 1., 2.]]),
        (
            [-5., -5., 0.],
            [2., 0., 0.],
            vec![[-5., -5., 0.], [5., -5., 0.]],
        ),
        ([0., 1., 2.], [1., 0., 0.], vec![[5., 1., 2.]]),
        ([5.01, 1., 2.], [1., 0., 0.], vec![]),
    ] {
        let o = ray_point(&mut g, origin);
        let d = ray_point(&mut g, direction);
        let ray = g.add(K::MeshRayHits, [0.; 2]).unwrap();
        g.connect(mesh, ray, "mesh").unwrap();
        g.connect(o, ray, "origin").unwrap();
        g.connect(d, ray, "direction").unwrap();
        checks.push((ray, hits.into_iter().map(Value::Point).collect::<Vec<_>>()));
    }
    let saved = serde_json::to_vec(&Project::new("Ray origin QA", g)).unwrap();
    let graph = decode_project(&saved).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    for (ray, hits) in checks {
        let values = result.outputs[&ray]
            .as_ref()
            .unwrap()
            .branches
            .values()
            .flatten()
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(values, hits);
    }
}

#[test]
fn solid_point_containment_keeps_the_original_parity_policy() {
    let mut g = Graph::default();
    let mesh = ray_cube(&mut g);
    let checks = [([0., 1., 2.], 1.), ([6., 1., 2.], 0.)].map(|(p, expected)| {
        let p = ray_point(&mut g, p);
        let inclusion = g.add(K::MeshInclusion, [0.; 2]).unwrap();
        g.connect(mesh, inclusion, "mesh").unwrap();
        g.connect(p, inclusion, "point").unwrap();
        (inclusion, expected)
    });
    let result = Evaluator::default().evaluate(&g, &|| false);
    for (inclusion, expected) in checks {
        assert_eq!(
            result.outputs[&inclusion].as_ref().unwrap().branches[&vec![0]],
            [Value::Number(expected)]
        );
    }
}

fn point(g: &mut Graph, xyz: [f64; 3]) -> u64 {
    let id = g.add(K::Point, [0.; 2]).unwrap();
    for (key, value) in ["x", "y", "z"].into_iter().zip(xyz) {
        g.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    id
}

#[test]
fn saved_cube_sections_through_mesh_vertices_have_no_zero_edges() {
    let mut g = Graph::default();
    let box_id = g.add(K::Box, [0.; 2]).unwrap();
    for key in ["width", "depth", "height"] {
        g.node_mut(box_id).unwrap().params.insert(key.into(), 10.);
    }
    let origin = point(&mut g, [0.; 3]);
    let mut cases = Vec::new();
    for (normal, perimeter) in [
        ([1., -1., 0.], 20. + 2. * 200.0_f64.sqrt()),
        ([-1., 1., 0.], 20. + 2. * 200.0_f64.sqrt()),
        ([1., 1., 1.], 3. * 200.0_f64.sqrt()),
        ([-1., -1., -1.], 3. * 200.0_f64.sqrt()),
        ([1., 0., 0.], 40.),
    ] {
        let normal_id = point(&mut g, normal);
        let section = g.add(K::MeshPlaneSection, [0.; 2]).unwrap();
        g.connect(box_id, section, "mesh").unwrap();
        g.connect(origin, section, "origin").unwrap();
        g.connect(normal_id, section, "normal").unwrap();
        cases.push((section, perimeter));
    }
    let bytes = serde_json::to_vec(&Project::new("Box sections", g)).unwrap();
    let graph = decode_project(&bytes).unwrap().graph;
    let eval = Evaluator::default().evaluate(&graph, &|| false);
    for (section, perimeter) in cases {
        let output = &eval.outputs[&section].as_ref().unwrap().branches[&vec![0]];
        assert_eq!(output.len(), 1);
        let Value::Curve(c) = &output[0] else {
            panic!("expected a closed section")
        };
        assert!(c.closed);
        let edges =
            nodes::gh_curve_surface::run_item(K::CurveSegmentLengths, &[&output[0]], &|| false)
                .unwrap();
        let lengths: Vec<_> = edges.iter().map(|v| v.number().unwrap()).collect();
        assert!(lengths.iter().all(|&l| l > 1e-9), "{lengths:?}");
        assert!((lengths.iter().sum::<f64>() - perimeter).abs() < 1e-10);
    }
}

#[test]
fn shared_on_plane_mesh_edge_is_returned_only_once() {
    let mesh = Value::Mesh(Arc::new(Mesh {
        vertices: vec![[0., 0., 0.], [0., 1., 0.], [-1., 0., 0.], [-1., 1., 1.]],
        triangles: vec![[0, 1, 2], [1, 0, 3]],
    }));
    let result = run_item(
        K::MeshPlaneSection,
        &[&mesh, &Value::Point([0.; 3]), &Value::Point([1., 0., 0.])],
        &|| false,
    )
    .unwrap();
    assert_eq!(result.len(), 1);
    let Value::Curve(c) = &result[0] else {
        panic!("expected section line");
    };
    assert!(!c.closed);
    assert_eq!(c.points.len(), 2);
    assert!(c.points.contains(&[0.; 3]));
    assert!(c.points.contains(&[0., 1., 0.]));
}

const CONCAVE: [[f64; 3]; 4] = [[0., 0., 0.], [2., 1., 0.], [4., 0., 0.], [0., 4., 0.]];

#[test]
fn saved_concave_quad_triangulates_inside_boundary() {
    let mut g = Graph::default();
    let quad = g.add(K::MeshQuadFrom4, [0.; 2]).unwrap();
    for (xyz, port) in CONCAVE.into_iter().zip(["a", "b", "c", "d"]) {
        let id = g.add(K::Point, [0.; 2]).unwrap();
        for (key, value) in ["x", "y", "z"].into_iter().zip(xyz) {
            g.node_mut(id).unwrap().params.insert(key.into(), value);
        }
        g.connect(id, quad, port).unwrap();
    }
    let area = g.add(K::MeshFaceAreas, [0.; 2]).unwrap();
    g.connect(quad, area, "mesh").unwrap();
    let stored = serde_json::to_vec(&Project::new("Concave quad", g)).unwrap();
    let graph = decode_project(&stored).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        result.outputs[&area].as_ref().unwrap().branches[&vec![0]],
        [Value::Number(4.), Value::Number(2.)]
    );
}

fn concave_quad_mesh(p: [[f64; 3]; 4]) -> std::sync::Arc<Mesh> {
    let values = p.map(Value::Point);
    let args = std::array::from_fn::<_, 4, _>(|i| &values[i]);
    let out = run_item(K::MeshQuadFrom4, &args, &|| false).unwrap();
    let Value::Mesh(m) = &out[0] else {
        panic!("expected mesh")
    };
    m.clone()
}

#[test]
fn cyclic_and_reversed_concavity_keep_winding_but_other_quads_keep_diagonal() {
    for sign in [1., -1.] {
        let mut polygon = CONCAVE;
        if sign < 0. {
            polygon.reverse();
        }
        for _ in 0..4 {
            let mesh = concave_quad_mesh(polygon);
            let mut twice_area = 0.;
            for face in &mesh.triangles {
                let [a, b, c] = face.map(|i| mesh.vertices[i as usize]);
                let nz = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
                assert!(nz * sign > 0., "{polygon:?} {face:?}");
                twice_area += nz;
            }
            assert_eq!(twice_area, 12. * sign);
            polygon.rotate_left(1);
        }
    }
    let square = [[0., 0., 0.], [4., 0., 0.], [4., 4., 0.], [0., 4., 0.]];
    let mut nonplanar = CONCAVE;
    nonplanar[3][2] = 0.5;
    for points in [square, nonplanar] {
        assert_eq!(concave_quad_mesh(points).triangles, [[0, 1, 2], [0, 2, 3]]);
    }
}
