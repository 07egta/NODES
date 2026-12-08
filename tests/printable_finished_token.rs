//! End-to-end finished-object fixture: stock main graph -> STL -> stock STL parser.
//! This verifies geometry, not slicer suitability or a physical print.
use nodes::{
    import,
    model::{Tree, Value},
    persistence,
};
use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    process::Command,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let tick = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let path = std::env::temp_dir().join(format!(
            "nodes-printable-token-{}-{}",
            std::process::id(),
            tick.as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn stock_project_exports_closed_desk_token_that_reimports_with_exact_dimensions() {
    let project_bytes = include_bytes!("../examples/printable/desk-token-24x18x6.morph");
    let project = persistence::decode_project(project_bytes).unwrap();
    assert_eq!(project.graph.nodes.len(), 2);
    assert_eq!(project.graph.node(0).unwrap().kind, nodes::model::NodeKind::Box);

    let temp = Scratch::new();
    let input = temp.0.join("desk-token.morph");
    let output = temp.0.join("desk-token.stl");
    fs::write(&input, project_bytes).unwrap();

    let cli = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg("export-stl")
        .arg(&input)
        .arg(&output)
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&cli.stdout),
        String::from_utf8_lossy(&cli.stderr)
    );
    let response: serde_json::Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert_eq!(response["ok"], true);
    assert_eq!(response["result"]["mesh_count"], 1);
    assert_eq!(response["result"]["triangles"], 12);
    assert_eq!(response["result"]["printability_verified"], false);

    let stl = fs::read(&output).unwrap();
    assert_eq!(stl.len(), 84 + 50 * 12);
    let mesh = import::parse_stl(&stl, &|| false).unwrap();
    assert_eq!(mesh.triangles.len(), 12);

    let mut edges: HashMap<(u32, u32), (usize, i32)> = HashMap::new();
    for face in &mesh.triangles {
        for (a, b) in [
            (face[0], face[1]),
            (face[1], face[2]),
            (face[2], face[0]),
        ] {
            assert_ne!(a, b);
            let key = (a.min(b), a.max(b));
            let entry = edges.entry(key).or_insert((0, 0));
            entry.0 += 1;
            entry.1 += if a < b { 1 } else { -1 };
        }
    }
    assert_eq!(edges.len(), 18);
    assert!(
        edges
            .values()
            .all(|&(count, direction)| count == 2 && direction == 0)
    );

    let stats = persistence::mesh_stats(&[Tree::single(Value::Mesh(Arc::new(mesh)))]).unwrap();
    assert!(stats.is_closed());
    assert_eq!(
        stats.bounds.unwrap(),
        [[-12.0, -9.0, 0.0], [12.0, 9.0, 6.0]]
    );
    assert!((stats.signed_volume_mm3 - 2592.0).abs() < 1e-8);
    assert_eq!(fs::read(&input).unwrap(), project_bytes);
}
