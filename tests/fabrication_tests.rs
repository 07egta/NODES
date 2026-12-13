use nodes::engine::Evaluator;
use nodes::import::{parse_obj, parse_stl};
use nodes::mesh_fabrication::{audit, signed_volume, subdivide};
use nodes::model::{Graph, Mesh, NodeKind, Tree, Value};
use nodes::persistence::{self, Project};
use nodes::stl_export::encode_3mf;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
fn no() -> bool {
    false
}
const SAMPLES: [&str; 5] = [
    include_str!("../examples/mesh-fabrication/rounded-box.morph"),
    include_str!("../examples/mesh-fabrication/twisted-vase-check.morph"),
    include_str!("../examples/mesh-fabrication/multi-part-check.morph"),
    include_str!("../examples/mesh-fabrication/wave-panel-check.morph"),
    include_str!("../examples/mesh-fabrication/hollow-vessel-check.morph"),
];
fn evaluate(project: &Project) -> Vec<Tree> {
    project.validate().unwrap();
    let evaluation = Evaluator::default().evaluate(&project.graph, &no);
    for (id, result) in &evaluation.outputs {
        assert!(
            result.is_ok(),
            "{} node {id}: {:?}",
            project.name,
            result.as_ref().err()
        );
    }
    project
        .graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Output)
        .map(|n| evaluation.outputs[&n.id].as_ref().unwrap().clone())
        .collect()
}
fn meshes(trees: &[Tree]) -> Vec<Arc<Mesh>> {
    trees
        .iter()
        .flat_map(|t| t.branches.values().flatten())
        .filter_map(|v| {
            if let Value::Mesh(m) = v {
                Some(m.clone())
            } else {
                None
            }
        })
        .collect()
}
#[test]
fn samples_evaluate_and_serialize() {
    for s in SAMPLES {
        let mut p: Project = serde_json::from_str(s).unwrap();
        let serialized = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<Project>(&serialized).unwrap(), p);
        let trees = evaluate(&p);
        let outputs = meshes(&trees);
        assert!(!outputs.is_empty());
        for m in &outputs {
            assert!(audit(m, &no).unwrap().closed_oriented(), "{}", p.name);
        }
        // Change a geometry dimension with an explicit numeric input.
        // These projects deliberately use bounded, editable dimensions.
        if let Some(n) = p
            .graph
            .nodes
            .iter_mut()
            .find(|n| n.kind == NodeKind::Box || n.kind == NodeKind::Vase)
        {
            let key = if n.kind == NodeKind::Box {
                "height"
            } else {
                "radius"
            };
            *n.params.get_mut(key).unwrap() *= 1.1;
        } else if let Some(n) = p.graph.nodes.iter_mut().find(|n| n.kind == NodeKind::Shell) {
            *n.params.get_mut("thickness").unwrap() *= 0.95;
        }
        for m in meshes(&evaluate(&p)) {
            assert!(audit(&m, &no).unwrap().closed_oriented(), "{}", p.name);
        }
    }
}
#[test]
fn old_examples_still_deserialize() {
    for s in [
        include_str!("../examples/01.morph"),
        include_str!("../examples/02.morph"),
        include_str!("../examples/03.morph"),
        include_str!("../examples/04.morph"),
        include_str!("../examples/05.morph"),
        include_str!("../examples/06.morph"),
        include_str!("../examples/07.morph"),
        include_str!("../examples/08.morph"),
        include_str!("../examples/09.morph"),
        include_str!("../examples/10.morph"),
        include_str!("../examples/13.morph"),
        include_str!("../examples/14.morph"),
    ] {
        let p: Project = serde_json::from_str(s).unwrap();
        p.validate().unwrap();
    }
}
static NEXT: AtomicU64 = AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "nodes-fabrication-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
#[test]
fn rounded_box_stl_obj_roundtrip() {
    let p: Project = serde_json::from_str(SAMPLES[0]).unwrap();
    let trees = evaluate(&p);
    let m = meshes(&trees).remove(0);
    assert_eq!(m.triangles.len(), 288);
    let expected = signed_volume(&m, &no).unwrap();
    assert!(expected > 0.);
    let dir = Temp::new();
    let stl = dir.0.join("rounded.stl");
    let obj = dir.0.join("rounded.obj");
    persistence::export_stl(&stl, &trees).unwrap();
    persistence::export_obj(&obj, &trees).unwrap();
    for imported in [
        parse_stl(&std::fs::read(stl).unwrap(), &no).unwrap(),
        parse_obj(&std::fs::read(obj).unwrap(), &no).unwrap(),
    ] {
        assert_eq!(imported.triangles.len(), m.triangles.len());
        assert!(audit(&imported, &no).unwrap().closed_oriented());
        let actual = signed_volume(&imported, &no).unwrap();
        assert!((actual - expected).abs() / expected < 1e-5);
    }
}
#[test]
fn threemf_preserves_separate_input_objects() {
    let p: Project = serde_json::from_str(SAMPLES[0]).unwrap();
    let m = meshes(&evaluate(&p)).remove(0);
    let mut moved = (*m).clone();
    for v in &mut moved.vertices {
        v[0] += 100.;
    }
    let bytes = encode_3mf(&[(*m).clone(), moved]).unwrap();
    // The existing writer uses uncompressed ZIP entries. The existing
    // stl_export_tests separately verify the local headers and CRC.
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("<object id=\"1\" type=\"model\">"));
    assert!(text.contains("<object id=\"2\" type=\"model\">"));
    assert!(text.contains("<item objectid=\"1\"/>"));
    assert!(text.contains("<item objectid=\"2\"/>"));
    let mut open = (*m).clone();
    open.triangles.pop();
    assert!(encode_3mf(&[open]).is_err());
    let mut reverse = (*m).clone();
    for t in &mut reverse.triangles {
        t.swap(1, 2);
    }
    assert!(encode_3mf(&[reverse]).is_err());
}
#[test]
fn graph_rejects_open_volume() {
    let mut g = Graph::default();
    let p = g.add(NodeKind::Plane, [0., 0.]).unwrap();
    let v = g.add(NodeKind::MeshVolume, [200., 0.]).unwrap();
    g.connect(p, v, "mesh").unwrap();
    let e = Evaluator::default().evaluate(&g, &no);
    assert!(e.outputs[&p].is_ok());
    assert!(e.outputs[&v].is_err());
}
#[test]
fn construct_from_lists_and_tree_matching() {
    let mut g = Graph::default();
    let mesh = g.add(NodeKind::Box, [0., 0.]).unwrap();
    let vertices = g.add(NodeKind::MeshVertices, [200., 0.]).unwrap();
    let faces = g.add(NodeKind::MeshFaces, [200., 200.]).unwrap();
    let build = g.add(NodeKind::MeshConstruct, [450., 0.]).unwrap();
    g.connect(mesh, vertices, "mesh").unwrap();
    g.connect(mesh, faces, "mesh").unwrap();
    g.connect(vertices, build, "vertices").unwrap();
    g.connect(faces, build, "faces").unwrap();
    let e = Evaluator::default().evaluate(&g, &no);
    assert_eq!(e.outputs[&mesh], e.outputs[&build]);
}
fn torus(u: usize, v: usize) -> Mesh {
    use std::f64::consts::TAU;
    let mut m = Mesh::default();
    for i in 0..u {
        for j in 0..v {
            let a = i as f64 * TAU / u as f64;
            let b = j as f64 * TAU / v as f64;
            let r = 50. + 10. * b.cos();
            m.vertices.push([r * a.cos(), r * a.sin(), 10. * b.sin()]);
        }
    }
    let id = |i: usize, j: usize| ((i % u) * v + j % v) as u32;
    for i in 0..u {
        for j in 0..v {
            let (a, b, c, d) = (id(i, j), id(i + 1, j), id(i + 1, j + 1), id(i, j + 1));
            m.triangles.extend([[a, b, c], [a, c, d]]);
        }
    }
    m
}
#[test]
fn oversized_input_fails_and_subdivision_budget_is_bounded() {
    let m = Mesh {
        vertices: vec![[0.; 3]],
        triangles: vec![[0; 3]; 1_000_000],
    };
    assert!(audit(&m, &no).is_err());
    let m = torus(128, 128);
    assert!(subdivide(&m, 3, &no).is_err());
}
#[test]
#[ignore = "Opt-in 100k and 500k triangle stress benchmark; run in release mode"]
fn audit_stress() {
    for (u, v) in [(200, 250), (500, 500)] {
        let m = torus(u, v);
        let now = std::time::Instant::now();
        let r = audit(&m, &no).unwrap();
        assert!(r.closed_oriented());
        eprintln!(
            "{} triangles, audit {:?}, indexed arrays {} bytes (not peak memory)",
            m.triangles.len(),
            now.elapsed(),
            m.vertices.len() * 24 + m.triangles.len() * 12
        );
    }
}

#[test]
fn plane_cut_graph_save_reload_and_catalog() {
    let mut g = Graph::default();
    let mesh = g.add(NodeKind::Box, [0., 0.]).unwrap();
    let origin = g.add(NodeKind::Point, [0., 120.]).unwrap();
    let normal = g.add(NodeKind::Point, [0., 240.]).unwrap();
    g.node_mut(origin).unwrap().params.insert("z".into(), 10.);
    g.node_mut(normal).unwrap().params.insert("z".into(), 1.);
    let cut = g.add(NodeKind::MeshSplitPlane, [250., 0.]).unwrap();
    let out = g.add(NodeKind::Output, [500., 0.]).unwrap();
    g.connect(mesh, cut, "mesh").unwrap();
    g.connect(origin, cut, "origin").unwrap();
    g.connect(normal, cut, "normal").unwrap();
    g.connect(cut, out, "geometry").unwrap();
    let project = Project::new("Plane split", g);
    let text = serde_json::to_string(&project).unwrap();
    let loaded: Project = serde_json::from_str(&text).unwrap();
    assert_eq!(project, loaded);
    let trees = evaluate(&loaded);
    let result = meshes(&trees);
    assert_eq!(result.len(), 2);
    for (mesh, expected) in result.iter().zip([48_000., 16_000.]) {
        assert!(audit(mesh, &no).unwrap().closed_oriented());
        assert!((signed_volume(mesh, &no).unwrap() - expected).abs() < 1e-8);
    }
    let catalog = nodes::graph_api::catalog();
    assert!(
        catalog
            .nodes
            .iter()
            .any(|n| n.kind == NodeKind::MeshSplitPlane)
    );
    assert!(
        catalog
            .nodes
            .iter()
            .any(|n| n.kind == NodeKind::MeshContactPairs)
    );
}

#[test]
fn orthogonal_boolean_graph_volume_and_empty_result() {
    let mut g = Graph::default();
    let a = g.add(NodeKind::Box, [0., 0.]).unwrap();
    let b = g.add(NodeKind::Box, [0., 150.]).unwrap();
    let union = g.add(NodeKind::MeshOrthogonalUnion, [220., 0.]).unwrap();
    let diff = g
        .add(NodeKind::MeshOrthogonalDifference, [220., 150.])
        .unwrap();
    for node in [union, diff] {
        g.connect(a, node, "mesh").unwrap();
        g.connect(b, node, "other").unwrap();
    }
    let out = g.add(NodeKind::Output, [500., 0.]).unwrap();
    g.connect(union, out, "geometry").unwrap();
    let project = Project::new("Orthogonal Boolean", g);
    let evaluated = Evaluator::default().evaluate(&project.graph, &no);
    assert_eq!(evaluated.outputs[&diff].as_ref().unwrap().item_count(), 0);
    let result = meshes(&evaluate(&project));
    assert_eq!(result.len(), 1);
    assert!((signed_volume(&result[0], &no).unwrap() - 64_000.).abs() < 1e-8);
}

#[test]
fn exact_contact_node_roundtrip_and_catalog() {
    let mut g = Graph::default();
    let a = g.add(NodeKind::Plane, [0., 0.]).unwrap();
    let b = g.add(NodeKind::Plane, [0., 150.]).unwrap();
    for id in [a, b] {
        g.node_mut(id)
            .unwrap()
            .params
            .insert("divisions".into(), 1.);
    }
    let node = g.add(NodeKind::MeshExactContactPairs, [220., 0.]).unwrap();
    g.connect(a, node, "mesh").unwrap();
    g.connect(b, node, "other").unwrap();
    let project = Project::new("Exact triangle contacts", g);
    let text = serde_json::to_string(&project).unwrap();
    let loaded: Project = serde_json::from_str(&text).unwrap();
    assert_eq!(project, loaded);
    loaded.validate().unwrap();
    let e = Evaluator::default().evaluate(&loaded.graph, &no);
    let tree = e.outputs[&node].as_ref().unwrap();
    assert_eq!(tree.item_count(), 1);
    // Two triangles per identical square: all four pairs intersect, including
    // the opposite triangles sharing the square's internal diagonal.
    let value = tree.branches.values().flatten().next().unwrap();
    assert_eq!(value.number().unwrap(), 4.);
    assert!(
        nodes::graph_api::catalog()
            .nodes
            .iter()
            .any(|n| n.kind == NodeKind::MeshExactContactPairs)
    );
}

/// Closed box with corners `lo`..`hi`; `inward` flips it into a cavity wall.
fn box_shell(lo: f64, hi: f64, inward: bool) -> Mesh {
    let corner = |k: usize| {
        [
            if k & 1 == 0 { lo } else { hi },
            if k & 2 == 0 { lo } else { hi },
            if k & 4 == 0 { lo } else { hi },
        ]
    };
    // Outward-oriented triangles of a cube with corners numbered by bit (x, y, z).
    let faces: [[u32; 3]; 12] = [
        [0, 2, 3],
        [0, 3, 1],
        [4, 5, 7],
        [4, 7, 6],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [1, 3, 7],
        [1, 7, 5],
        [0, 4, 6],
        [0, 6, 2],
    ];
    let mut m = Mesh {
        vertices: (0..8).map(corner).collect(),
        triangles: faces.to_vec(),
    };
    if inward {
        for t in &mut m.triangles {
            t.swap(1, 2);
        }
    }
    m
}

/// 20 mm slab with a 0.6 mm floor in the centre and 2 mm elsewhere (closed, outward).
fn thin_centre_slab() -> Mesh {
    const N: usize = 20;
    let height = |i: usize, j: usize| {
        if (8..=12).contains(&i) && (8..=12).contains(&j) {
            0.6
        } else {
            2.0
        }
    };
    let mut m = Mesh::default();
    for i in 0..=N {
        for j in 0..=N {
            m.vertices.push([i as f64, j as f64, height(i, j)]);
        }
    }
    let bottom = m.vertices.len() as u32;
    for i in 0..=N {
        for j in 0..=N {
            m.vertices.push([i as f64, j as f64, 0.]);
        }
    }
    let top = |i: usize, j: usize| (i * (N + 1) + j) as u32;
    let bot = |i: usize, j: usize| bottom + (i * (N + 1) + j) as u32;
    for i in 0..N {
        for j in 0..N {
            let (a, b, c, d) = (top(i, j), top(i + 1, j), top(i + 1, j + 1), top(i, j + 1));
            m.triangles.extend([[a, b, c], [a, c, d]]);
            let (a, b, c, d) = (bot(i, j), bot(i + 1, j), bot(i + 1, j + 1), bot(i, j + 1));
            m.triangles.extend([[a, c, b], [a, d, c]]);
        }
    }
    // Side walls around the boundary, walked counter-clockwise seen from above.
    let mut ring: Vec<(usize, usize)> = Vec::new();
    ring.extend((0..N).map(|i| (i, 0)));
    ring.extend((0..N).map(|j| (N, j)));
    ring.extend((1..=N).rev().map(|i| (i, N)));
    ring.extend((1..=N).rev().map(|j| (0, j)));
    for (k, &(i0, j0)) in ring.iter().enumerate() {
        let (i1, j1) = ring[(k + 1) % ring.len()];
        let (bs, be, ts, te) = (bot(i0, j0), bot(i1, j1), top(i0, j0), top(i1, j1));
        m.triangles.extend([[bs, be, te], [bs, te, ts]]);
    }
    m
}

fn min_thickness_codes(m: &Mesh, limit: f64) -> Vec<f64> {
    let arg = Value::Mesh(Arc::new(m.clone()));
    let lim = Value::Number(limit);
    nodes::mesh_fabrication::run_item(NodeKind::MeshMinThickness, &[&arg, &lim], &no)
        .unwrap()
        .iter()
        .map(|v| v.number().unwrap())
        .collect()
}

#[test]
fn hollow_box_wall_distance_is_exact_and_colours_each_face() {
    let mut m = box_shell(0., 20., false);
    let inner = box_shell(2., 18., true);
    let offset = m.vertices.len() as u32;
    m.vertices.extend(inner.vertices.iter().copied());
    m.triangles
        .extend(inner.triangles.iter().map(|t| t.map(|v| v + offset)));
    assert!(audit(&m, &no).unwrap().closed_oriented());
    let distances = nodes::mesh_geometry_checks::wall_distances(&m, &no).unwrap();
    assert_eq!(distances.len(), m.triangles.len());
    for d in distances.iter().flatten() {
        assert!((d - 2.).abs() < 0.01, "distance {d}");
    }
    let codes = min_thickness_codes(&m, 1.5);
    assert_eq!(codes.len(), m.triangles.len());
    assert!(codes.iter().all(|c| *c == 0.));
    let codes = min_thickness_codes(&m, 2.5);
    assert_eq!(codes.len(), m.triangles.len());
    assert!(codes.iter().all(|c| *c == 1.));
}

#[test]
fn thin_centre_slab_reports_point_six_millimetres_and_flags_only_that_area() {
    let m = thin_centre_slab();
    assert!(audit(&m, &no).unwrap().closed_oriented());
    let distances = nodes::mesh_geometry_checks::wall_distances(&m, &no).unwrap();
    let minimum = distances
        .iter()
        .flatten()
        .copied()
        .fold(f64::INFINITY, f64::min);
    assert!((minimum - 0.6).abs() < 0.01, "minimum {minimum}");
    let codes = min_thickness_codes(&m, 0.8);
    assert_eq!(codes.len(), m.triangles.len());
    let thin = codes.iter().filter(|c| **c == 1.).count();
    assert!(thin > 0 && thin < codes.len());
    assert!(min_thickness_codes(&m, 0.5).iter().all(|c| *c != 1.));
}

#[test]
fn min_thickness_refuses_open_mesh_and_bad_limit() {
    let mut m = box_shell(0., 20., false);
    m.triangles.pop();
    let arg = Value::Mesh(Arc::new(m));
    let lim = Value::Number(0.8);
    let err = nodes::mesh_fabrication::run_item(NodeKind::MeshMinThickness, &[&arg, &lim], &no)
        .unwrap_err();
    assert!(err.contains("閉じて"));
    let closed = Value::Mesh(Arc::new(box_shell(0., 20., false)));
    let zero = Value::Number(0.);
    assert!(
        nodes::mesh_fabrication::run_item(NodeKind::MeshMinThickness, &[&closed, &zero], &no)
            .is_err()
    );
    assert!(
        nodes::graph_api::catalog()
            .nodes
            .iter()
            .any(|n| n.kind == NodeKind::MeshMinThickness)
    );
}

/// Regression tests moved from live_fabrication_bounds.rs.
mod live_fabrication_bounds {
    use nodes::engine::Evaluator;
    use nodes::mesh_fabrication::run_item as run;
    use nodes::model::{Graph, Mesh, NodeId, NodeKind as K, Value};
    use nodes::persistence::{Project, decode_project};
    use std::sync::Arc;

    fn node(graph: &mut Graph, kind: K) -> NodeId {
        graph.add(kind, [0.; 2]).unwrap()
    }

    fn triangle(graph: &mut Graph, points: [[f64; 3]; 3]) -> NodeId {
        let triangle = node(graph, K::MeshTriangleFrom3);
        for (xyz, port) in points.into_iter().zip(["a", "b", "c"]) {
            let id = node(graph, K::Point);
            for (key, val) in ["x", "y", "z"].into_iter().zip(xyz) {
                graph.node_mut(id).unwrap().params.insert(key.into(), val);
            }
            graph.connect(id, triangle, port).unwrap();
        }
        triangle
    }

    #[test]
    fn saved_deleted_face_does_not_change_bed_fit_or_placement() {
        let mut graph = Graph::default();
        let a = triangle(&mut graph, [[0., 0., 1.], [10., 0., 1.], [0., 10., 1.]]);
        let b = triangle(
            &mut graph,
            [[50., 0., -30.], [60., 0., -30.], [50., 10., -30.]],
        );
        let list = node(&mut graph, K::MergeTree);
        graph.connect(a, list, "a").unwrap();
        graph.connect(b, list, "b").unwrap();
        let mesh = node(&mut graph, K::Merge);
        graph.connect(list, mesh, "geometry").unwrap();
        let delete = node(&mut graph, K::MeshDeleteFace);
        graph
            .node_mut(delete)
            .unwrap()
            .params
            .insert("index".into(), 1.);
        graph.connect(mesh, delete, "mesh").unwrap();

        let fit = node(&mut graph, K::MeshBedFit);
        graph.connect(delete, fit, "mesh").unwrap();
        for key in ["bed_x", "bed_y", "bed_z"] {
            graph.node_mut(fit).unwrap().params.insert(key.into(), 20.);
        }
        let place = node(&mut graph, K::MeshOnBed);
        graph.connect(delete, place, "mesh").unwrap();
        let dimensions = node(&mut graph, K::MeshDimensions);
        graph.connect(delete, dimensions, "mesh").unwrap();

        let encoded = serde_json::to_vec(&Project::new("Face bounds QA", graph)).unwrap();
        let g = decode_project(&encoded).unwrap().graph;
        let res = Evaluator::default().evaluate(&g, &|| false);
        let at = |id| &res.outputs[&id].as_ref().unwrap().branches[&vec![0]];
        assert_eq!(at(fit), &[0., 0., 0., 1.].map(Value::Number));
        let Value::Mesh(placed) = &at(place)[0] else {
            panic!("expected placed mesh");
        };
        assert_eq!(placed.vertices.len(), 6);
        assert_eq!(placed.triangles, [[0, 1, 2]]);
        assert_eq!(
            placed.triangles[0].map(|i| placed.vertices[i as usize]),
            [[-5., -5., 0.], [5., -5., 0.], [-5., 5., 0.]]
        );
        assert_eq!(at(dimensions), &[Value::Point([60., 10., 31.])]);
    }

    #[test]
    fn point_storage_alone_is_not_fabrication_geometry() {
        let m = Value::Mesh(Arc::new(Mesh {
            vertices: vec![[0., 0., 0.], [10., 10., 10.]],
            triangles: Vec::new(),
        }));
        assert!(run(K::MeshOnBed, &[&m], &|| false).is_err());
        let args = [
            &m,
            &Value::Number(0.),
            &Value::Number(20.),
            &Value::Number(20.),
            &Value::Number(20.),
        ];
        assert!(run(K::MeshBedFit, &args, &|| false).is_err());
        assert_eq!(
            run(K::MeshDimensions, &[&m], &|| false).unwrap(),
            [Value::Point([10.; 3])]
        );
    }
}

#[test]
fn bill_of_materials_groups_by_name_and_quotes_csv() {
    use nodes::bom::{bill_of_materials, to_csv, to_text};
    let cube = |s: f64| -> Mesh {
        let v = vec![
            [0.0, 0.0, 0.0],
            [s, 0.0, 0.0],
            [s, s, 0.0],
            [0.0, s, 0.0],
            [0.0, 0.0, s],
            [s, 0.0, s],
            [s, s, s],
            [0.0, s, s],
        ];
        let t = vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        Mesh {
            vertices: v,
            triangles: t,
        }
    };
    let a = cube(10.0);
    let b = cube(2.0);
    let items: Vec<(&str, &Mesh)> = vec![("ボルト,M3", &b), ("箱", &a), ("ボルト,M3", &b)];
    let rows = bill_of_materials(&items, &no).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].count, 2);
    assert_eq!(rows[1].name, "箱");
    assert!((rows[1].volume_mm3 - 1000.0).abs() < 1e-6);
    assert!((rows[0].size_mm[0] - 2.0).abs() < 1e-9);
    let csv = to_csv(&rows);
    assert!(csv.lines().nth(1).unwrap().starts_with("\"ボルト,M3\",2,"));
    assert!(to_text(&rows).contains("箱\t1\t10.000 x 10.000 x 10.000"));
}
