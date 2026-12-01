use nodes::import::parse_obj;
use nodes::mesh_fabrication::{audit, split_islands};
use nodes::model::{Mesh, Tree, Value};
use nodes::persistence::export_obj;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Dir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "nodes-obj-named-bodies-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn tetra(sign: f64) -> Mesh {
    Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., sign, 0.], [0., 0., sign]],
        triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    }
}

fn export_fixture() -> String {
    let tmp = Dir::new();
    let path = tmp.0.join("edge-touching.obj");
    let tree = Tree {
        branches: BTreeMap::from([(
            vec![0],
            vec![
                Value::Mesh(tetra(1.).into()),
                Value::Mesh(tetra(-1.).into()),
            ],
        )]),
    };
    export_obj(&path, &[tree]).unwrap();
    fs::read_to_string(path).unwrap()
}

#[test]
fn obj_round_trip_preserves_separate_named_bodies_touching_at_an_edge() {
    let text = export_fixture();
    assert_eq!(
        text.lines().filter(|line| line.starts_with("o ")).count(),
        2
    );
    let input = parse_obj(text.as_bytes(), &|| false).unwrap();
    assert_eq!((input.vertices.len(), input.triangles.len()), (8, 8));
    let summary = audit(&input, &|| false).unwrap();
    assert_eq!((summary.non_manifold_edges, summary.boundary_edges), (0, 0));
    let bodies = split_islands(&input, &|| false).unwrap();
    assert_eq!(bodies.len(), 2);
    for body in bodies {
        assert_eq!((body.vertices.len(), body.triangles.len()), (4, 4));
    }
}

#[test]
fn explicit_global_indices_can_still_join_faces_from_different_obj_objects() {
    let text = export_fixture()
        .replace("f 5 7 6", "f 1 7 2")
        .replace("f 5 6 8", "f 1 2 8")
        .replace("f 5 8 7", "f 1 8 7")
        .replace("f 6 7 8", "f 2 7 8");
    let input = parse_obj(text.as_bytes(), &|| false).unwrap();
    assert_eq!((input.vertices.len(), input.triangles.len()), (6, 8));
    assert_eq!(audit(&input, &|| false).unwrap().non_manifold_edges, 1);
    assert_eq!(split_islands(&input, &|| false).unwrap().len(), 1);
}

#[test]
fn obj_without_named_objects_retains_legacy_weld_behavior() {
    let text = export_fixture()
        .lines()
        .filter(|line| !line.starts_with("o "))
        .collect::<Vec<_>>()
        .join("\n");
    let input = parse_obj(text.as_bytes(), &|| false).unwrap();
    assert_eq!(input.vertices.len(), 6);
    assert_eq!(audit(&input, &|| false).unwrap().non_manifold_edges, 1);
}
