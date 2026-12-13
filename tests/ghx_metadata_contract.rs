use std::fs;
use std::path::PathBuf;

use nodes::ghx;

const FIXTURE: &str = include_str!("fixtures/ghx-metadata-contract/document-and-sliders.ghx");

fn report_json(source: &str) -> serde_json::Value {
    serde_json::to_value(ghx::inspect(source.as_bytes()).expect("valid GHX fixture"))
        .expect("inspection report is JSON-serializable")
}

#[test]
fn inspect_preserves_supported_names_nicknames_positions_and_original_document() {
    let report = report_json(FIXTURE);
    let objects = report["objects"].as_array().unwrap();
    assert_eq!(objects.len(), 2);
    assert_eq!(report["summary"]["mapped_candidates"], 2);
    assert_eq!(report["summary"]["unmapped_objects"], 0);
    assert_eq!(report["summary"]["connections"], 0);
    assert_eq!(report["source_xml"].as_str(), Some(FIXTURE));
    assert_eq!(objects[0]["name"], "Number Slider");
    assert_eq!(objects[0]["nickname"], "半径 & height");
    assert_eq!(objects[0]["position"], serde_json::json!([-125.5, 89.25]));
    assert_eq!(objects[0]["slider_value"], 7.5);
    assert_eq!(objects[1]["name"], "Number Slider");
    assert_eq!(objects[1]["nickname"], "Second slider");
    assert_eq!(objects[1]["position"], serde_json::json!([250.125, -310.5]));
    assert_eq!(objects[1]["slider_value"], 2.0);

    // Public report retains otherwise uninterpreted container descriptions in details.
    // details is the Object chunk: its children are the <items> and <chunks>
    // wrappers in document order, so find the <chunks> wrapper by tag.
    let chunks = objects[0]["details"]["children"]
        .as_array()
        .unwrap()
        .iter()
        .find(|part| part["tag"] == "chunks")
        .expect("object chunks");
    let items = &chunks["children"];
    let container = items
        .as_array()
        .unwrap()
        .iter()
        .find(|part| part["tag"] == "chunk" && part["attributes"]["name"] == "Container")
        .expect("serialized object container");
    let container_items = container["children"]
        .as_array()
        .unwrap()
        .iter()
        .find(|part| part["tag"] == "items")
        .unwrap();
    assert!(
        container_items["children"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["attributes"]["name"] == "Description"
                && item["text"] == "User slider description & 文書")
    );
    assert!(
        report["source_xml"]
            .as_str()
            .unwrap()
            .contains("DocumentID")
    );
    assert!(
        report["source_xml"]
            .as_str()
            .unwrap()
            .contains("Metadata roundtrip source")
    );
}

#[test]
fn native_conversion_carries_only_supported_names_and_positions() {
    let project = ghx::convert(FIXTURE.as_bytes()).expect("two supported sliders convert");
    assert_eq!(project.graph.nodes.len(), 2);
    assert_eq!(project.graph.nodes[0].name, "半径 & height");
    assert_eq!(project.graph.nodes[1].name, "Second slider");
    assert_eq!(project.graph.nodes[0].position, [-125.5, 89.25]);
    assert_eq!(project.graph.nodes[1].position, [250.125, -310.5]);
    // Do not assert GHX Description / DefinitionProperties survives native conversion:
    // the current Project/Graph mapping deliberately does not model those fields.
}

#[test]
fn inspection_file_emits_original_ghx_without_becoming_a_ghx_exporter() {
    let mut input = std::env::temp_dir();
    input.push(format!(
        "nodes-ghx-meta-{}-{}.ghx",
        std::process::id(),
        "source"
    ));
    let mut output = PathBuf::from(&input);
    output.set_extension("json");
    let _ = fs::remove_file(&input);
    let _ = fs::remove_file(&output);
    fs::write(&input, FIXTURE).unwrap();
    let result = ghx::inspect_file(&input, &output);
    let _ = fs::remove_file(&input);
    assert!(result.is_ok(), "{result:?}");
    let bytes = fs::read(&output).unwrap();
    let _ = fs::remove_file(&output);
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(value["source_xml"].as_str(), Some(FIXTURE));
    // Reconstructable source XML is inspection evidence, NOT a native .ghx writer.
}
