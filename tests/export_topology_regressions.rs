//! Closed edges alone do not establish a closed manifold surface.
use nodes::mesh_fabrication::{audit, signed_volume};
use nodes::model::{Graph, MAX_VERTICES, Mesh, NodeKind, Tree, Value};
use nodes::persistence::{self, Project};
use nodes::stl_export::{Check, ExportOptions, Level, check_bodies, prepare_bodies};
use std::fs;
use std::process::Command;
use std::sync::Arc;

fn tetrahedron() -> Mesh {
    Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    }
}

fn opposite_tetrahedron(offset: [f64; 3]) -> Mesh {
    let mut mesh = tetrahedron();
    for vertex in &mut mesh.vertices {
        for axis in 0..3 {
            vertex[axis] = offset[axis] - vertex[axis];
        }
    }
    for face in &mut mesh.triangles {
        face.swap(1, 2);
    }
    mesh
}

fn bowtie() -> Mesh {
    let mut mesh = tetrahedron();
    mesh.vertices
        .extend([[0., 0., -1.], [-1., 0., 0.], [0., -1., 0.]]);
    mesh.triangles
        .extend([[0, 4, 5], [0, 6, 4], [4, 6, 5], [5, 6, 0]]);
    mesh
}

fn trees(meshes: &[Mesh]) -> Vec<Tree> {
    meshes
        .iter()
        .cloned()
        .map(|mesh| Tree::single(Value::Mesh(Arc::new(mesh))))
        .collect()
}

#[test]
fn a_shared_vertex_with_two_face_fans_is_not_a_closed_manifold() {
    let mesh = bowtie();
    assert_eq!(audit(&mesh, &|| false).unwrap().non_manifold_vertices, 1);
    assert!(signed_volume(&mesh, &|| false).is_err());
    let report = persistence::mesh_stats(&trees(&[mesh])).unwrap();
    assert_eq!(report.non_manifold_vertices, 1);
    assert_eq!(
        report.open_edges + report.non_manifold_edges + report.inconsistent_edges,
        0
    );
    assert!(
        !report.is_closed(),
        "separate face fans must not be labelled a closed manifold"
    );
}

#[test]
fn global_quantized_welding_finds_contacts_across_separate_meshes() {
    for offset in [[0.; 3], [1e-8, 0., 0.]] {
        let bodies = [tetrahedron(), opposite_tetrahedron(offset)];
        for body in &bodies {
            assert!(audit(body, &|| false).unwrap().closed_oriented());
        }
        let report = persistence::mesh_stats(&trees(&bodies)).unwrap();
        assert_eq!(report.non_manifold_vertices, 1);
        assert!(
            !report.is_closed(),
            "quantized contact at {offset:?}: {report:?}"
        );
    }
}

#[test]
fn opposite_duplicate_faces_do_not_form_a_closed_manifold() {
    let mesh = Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        triangles: vec![[0, 1, 2], [2, 1, 0]],
    };
    assert_eq!(audit(&mesh, &|| false).unwrap().duplicate_faces, 1);
    let report = persistence::mesh_stats(&trees(&[mesh])).unwrap();
    assert_eq!(report.duplicate_faces, 1);
    assert_eq!(report.open_edges + report.inconsistent_edges, 0);
    assert!(!report.is_closed());
}

#[test]
fn print_checks_report_nonmanifold_vertices_and_duplicate_faces() {
    let (checks, _) = check_bodies(&[bowtie()], 256.).unwrap();
    assert!(
        checks
            .iter()
            .any(|c| c.level == Level::Error && c.detail.contains("頂点"))
    );
    let double_face = Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        triangles: vec![[0, 1, 2], [2, 1, 0]],
    };
    let (checks, _) = check_bodies(&[double_face], 256.).unwrap();
    assert!(
        checks
            .iter()
            .any(|c| c.level == Level::Error && c.detail.contains("重複"))
    );
}

#[test]
fn disjoint_closed_shells_and_a_triangle_soup_keep_their_existing_contract() {
    let disjoint = [tetrahedron(), opposite_tetrahedron([-2.; 3])];
    assert!(
        persistence::mesh_stats(&trees(&disjoint))
            .unwrap()
            .is_closed()
    );
    let indexed = tetrahedron();
    let mut soup = Mesh::default();
    for face in indexed.triangles {
        let base = soup.vertices.len() as u32;
        soup.vertices
            .extend(face.map(|i| indexed.vertices[i as usize]));
        soup.triangles.push([base, base + 1, base + 2]);
    }
    assert!(
        persistence::mesh_stats(&trees(&[soup]))
            .unwrap()
            .is_closed()
    );
}

#[test]
fn export_topology_keeps_its_larger_aggregate_vertex_budget() {
    let mut mesh = tetrahedron();
    // Isolated vertices do not change the tetrahedron's surface. Export permits
    // 2m aggregate vertices even though an individual engine mesh permits 250k.
    mesh.vertices
        .extend((4..=MAX_VERTICES).map(|i| [i as f64 + 10., 0., 0.]));
    assert!(audit(&mesh, &|| false).is_err());
    let report = persistence::mesh_stats(&trees(&[mesh])).unwrap();
    assert_eq!(report.vertices, MAX_VERTICES + 1);
    assert!(report.is_closed());
}

#[test]
fn cli_reports_a_vertex_contact_without_claiming_printability() {
    let temp =
        std::env::temp_dir().join(format!("nodes-cli-vertex-contact-{}", std::process::id()));
    fs::create_dir_all(&temp).unwrap();
    let project_path = temp.join("touching.morph");
    let output_path = temp.join("touching.stl");
    let mut graph = Graph::default();
    let shape = graph.add(NodeKind::Box, [0., 0.]).unwrap();
    for key in ["width", "depth", "height"] {
        graph.node_mut(shape).unwrap().params.insert(key.into(), 2.);
    }
    let moved = graph.add(NodeKind::Move, [200., 0.]).unwrap();
    graph.connect(shape, moved, "geometry").unwrap();
    for key in ["x", "y", "z"] {
        graph.node_mut(moved).unwrap().params.insert(key.into(), 2.);
    }
    for (index, source) in [shape, moved].into_iter().enumerate() {
        let output = graph
            .add(NodeKind::Output, [400., index as f32 * 100.])
            .unwrap();
        graph.connect(source, output, "geometry").unwrap();
    }
    persistence::save(&project_path, &Project::new("vertex contact", graph)).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg("export-stl")
        .args([&project_path, &output_path])
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(temp);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let result = &json["result"];
    assert_eq!(result["non_manifold_vertices"], 1);
    assert_eq!(result["duplicate_faces"], 0);
    assert_eq!(result["topologically_closed"], false);
    assert_eq!(result["printability_verified"], false);
}

/// Closed axis-aligned box with its own vertex indices (outward faces).
fn cube(lo: f64, hi: f64) -> Mesh {
    let corner = |k: usize| {
        [
            if k & 1 == 0 { lo } else { hi },
            if k & 2 == 0 { lo } else { hi },
            if k & 4 == 0 { lo } else { hi },
        ]
    };
    Mesh {
        vertices: (0..8).map(corner).collect(),
        triangles: vec![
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
        ],
    }
}

fn row<'a>(checks: &'a [Check], title_part: &str) -> &'a Check {
    checks
        .iter()
        .find(|c| c.title.contains(title_part))
        .expect("contact row present")
}

#[test]
fn overlapping_bodies_warn_with_a_place_and_separate_bodies_do_not() {
    let overlapping = [cube(0., 10.), cube(5., 15.)];
    let (checks, _) = check_bodies(&overlapping, 256.).unwrap();
    let pairs = row(&checks, "重ならない");
    assert_eq!(pairs.level, Level::Warn);
    assert!(pairs.detail.contains("部品 1 と 2"), "{}", pairs.detail);
    assert!(pairs.detail.contains("mm 付近"));

    let apart = [cube(0., 10.), cube(20., 30.)];
    let (checks, _) = check_bodies(&apart, 256.).unwrap();
    assert_eq!(row(&checks, "重ならない").level, Level::Ok);
    assert_eq!(row(&checks, "面が接触しない").level, Level::Ok);
}

#[test]
fn face_contact_between_bodies_is_counted_and_warned() {
    // Two boxes sharing the plane x = 10: a face contact is treated as contact.
    let touching = [cube(0., 10.), cube(10., 20.)];
    let (checks, _) = check_bodies(&touching, 256.).unwrap();
    assert_eq!(row(&checks, "重ならない").level, Level::Warn);
}

#[test]
fn one_body_touching_itself_without_shared_vertices_warns() {
    let a = cube(0., 10.);
    let b = cube(10., 20.);
    let offset = a.vertices.len() as u32;
    let mut body = a;
    body.vertices.extend(b.vertices.iter().copied());
    body.triangles
        .extend(b.triangles.iter().map(|t| t.map(|v| v + offset)));
    let (checks, _) = check_bodies(&[body], 256.).unwrap();
    let own = row(&checks, "面が接触しない");
    assert_eq!(own.level, Level::Warn);
    assert!(own.detail.contains("接触が"), "{}", own.detail);
}

#[test]
fn refuse_contacts_option_stops_preparation_only_when_enabled() {
    let overlapping = [cube(0., 10.), cube(5., 15.)];
    assert!(prepare_bodies(&overlapping, &ExportOptions::default()).is_ok());
    let strict = ExportOptions {
        refuse_contacts: true,
        ..ExportOptions::default()
    };
    let err = prepare_bodies(&overlapping, &strict).unwrap_err();
    assert!(err.contains("書き出しを止めました"));
    let apart = [cube(0., 10.), cube(20., 30.)];
    assert!(prepare_bodies(&apart, &strict).is_ok());
}
