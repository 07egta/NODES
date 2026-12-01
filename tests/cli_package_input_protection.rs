use nodes::{
    cluster,
    model::{Graph, NodeKind},
};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn run(command: &str, args: &[&Path]) -> (i32, Value) {
    let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg(command)
        .args(args)
        .output()
        .unwrap();
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["cli_version"], 1);
    (output.status.code().unwrap(), response)
}

#[test]
fn package_commands_protect_original_artifacts_at_direct_and_aliased_paths() {
    let path = std::env::temp_dir().join(format!("nodes-package-input-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(path.clone());
    let manifest = path.join("manifest.json");
    let part = path.join("number.morphpart");
    let package = path.join("number.nodespkg");
    let another = path.join("relative");
    fs::create_dir(&another).unwrap();
    let manifest_bytes = serde_json::to_vec(&json!({
        "id": "fixture.number", "version": "1.0.0", "title": "数値部品",
        "author": "QA fixture", "description": "", "license": "MIT"
    }))
    .unwrap();
    fs::write(&manifest, &manifest_bytes).unwrap();
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let instance = cluster::group_nodes(&mut graph, &[number], "Number part").unwrap();
    let root = graph.node(instance).unwrap().cluster.unwrap();
    let part_bytes = cluster::export_part(&graph, root).unwrap();
    fs::write(&part, part_bytes.as_bytes()).unwrap();
    assert_eq!(run("pack-part", &[&manifest, &part, &package]).0, 0);
    let archive_bytes = fs::read(&package).unwrap();

    for (input, command) in [
        (&manifest, "pack-part"),
        (&part, "pack-part"),
        (&package, "unpack-part"),
    ] {
        let alias = another.join("..").join(input.file_name().unwrap());
        assert_eq!(
            fs::canonicalize(input).unwrap(),
            fs::canonicalize(&alias).unwrap()
        );
        for destination in [input, &alias] {
            let args = if command == "pack-part" {
                vec![manifest.as_path(), part.as_path(), destination.as_path()]
            } else {
                vec![package.as_path(), destination.as_path()]
            };
            let (status, response) = run(command, &args);
            assert_eq!(status, 1, "{command}: {response}");
            assert_eq!(response["error"]["code"], "invalid_destination");
            assert_eq!(fs::read(&manifest).unwrap(), manifest_bytes);
            assert_eq!(fs::read(&part).unwrap(), part_bytes.as_bytes());
            assert_eq!(fs::read(&package).unwrap(), archive_bytes);
        }
    }
    let restored = path.join("restored.morphpart");
    fs::write(&restored, b"unrelated output may be explicitly replaced").unwrap();
    assert_eq!(run("unpack-part", &[&package, &restored]).0, 0);
    assert_eq!(fs::read(&restored).unwrap(), part_bytes.as_bytes());
    assert_eq!(run("inspect-package", &[&package]).0, 0);
}
