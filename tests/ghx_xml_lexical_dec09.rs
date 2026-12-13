//! GHX import contracts for XML lexical forms and connected scalar defaults.
//! The authored fixture is not a Rhino/GH_IO-generated export.
use nodes::engine::Evaluator;
use nodes::ghx;
use nodes::model::{NodeKind, Value};
use serde_json::Value as JsonValue;

const XML: &str = include_str!("fixtures/ghx-xml-lexical-dec09/ordered-text.ghx");
const ADD: &str = "a0d62394-a118-422d-abb3-6af115c75b25";
const NICKNAME: &str = "前 & <座標>🚀";

fn guid(n: u8) -> String {
    format!("abc00000-0000-4000-8000-{n:012}")
}

fn named_item<'a>(element: &'a JsonValue, name: &str) -> Option<&'a JsonValue> {
    if element["tag"] == "item" && element["attributes"]["name"] == name {
        return Some(element);
    }
    element["children"]
        .as_array()?
        .iter()
        .find_map(|child| named_item(child, name))
}

#[test]
fn indexed_graph_and_decoded_text_keep_distinct_archive_and_native_meaning() {
    let report = ghx::inspect(XML.as_bytes()).unwrap();
    assert_eq!(report.source_xml, XML);
    assert_eq!(report.summary.objects, 3);
    assert_eq!(report.summary.mapped_candidates, 3);
    assert_eq!(report.summary.connections, 3);
    assert_eq!(report.summary.resolved_connections, 3);
    assert_eq!(report.summary.unresolved_connections, 0);
    assert!(report.diagnostics.is_empty());
    for (i, object) in report.objects.iter().enumerate() {
        assert_eq!(object.index, i);
        assert_eq!(object.instance_guid, guid((i + 1) as u8));
    }
    let add = &report.objects[2];
    assert_eq!(add.candidate_node, Some(NodeKind::Add));
    assert_eq!(add.nickname, NICKNAME);
    assert_eq!(add.preview, Some(false));
    assert_eq!(add.position, Some([-25.5, 130.25]));
    assert_eq!(report.objects[1].nickname, "");
    assert_eq!(add.inputs.len(), 2);
    assert_eq!(add.outputs.len(), 1);
    assert_eq!(add.inputs[0].instance_guid, guid(4));
    assert_eq!(add.inputs[1].instance_guid, guid(5));
    assert_eq!(add.inputs[1].nickname, "入力B");
    assert_eq!(add.outputs[0].instance_guid, guid(6));
    assert_eq!(add.inputs[0].sources, [guid(1)]);
    assert_eq!(add.inputs[1].sources, [guid(2), guid(1)]);
    for (wire, (source, input, order)) in
        report
            .connections
            .iter()
            .zip([(0, 0, 0), (1, 1, 0), (0, 1, 1)])
    {
        assert_eq!(wire.source_object, Some(source));
        assert_eq!(wire.source_port, None);
        assert_eq!(wire.source_guid, guid((source + 1) as u8));
        assert_eq!(wire.target_object, 2);
        assert_eq!(wire.target_port, Some(input));
        assert_eq!(wire.source_order, order);
    }

    let json = serde_json::to_value(&report).unwrap();
    let details = &json["objects"][2]["details"];
    assert_eq!(
        named_item(details, "NickName").unwrap()["text"],
        format!("  {NICKNAME}  ")
    );
    assert_eq!(
        named_item(details, "Description").unwrap()["text"],
        "  行\n二 \"quoted\" 'single'  "
    );
    assert_eq!(named_item(details, "number").unwrap()["text"], "-1.25");
    assert_eq!(json["source_xml"], XML);
    assert!(XML.contains("<![CDATA[<座標>]]>"));
}

#[test]
fn native_conversion_preserves_wired_default_and_ordered_fanin() {
    let project = ghx::convert(XML.as_bytes()).unwrap();
    let graph = &project.graph;
    let nodes = &graph.nodes;
    assert_eq!(nodes.len(), 4);
    assert_eq!(nodes[0].kind, NodeKind::Number);
    assert_eq!(nodes[1].kind, NodeKind::Number);
    assert_eq!(nodes[0].params["value"], 3.25);
    assert_eq!(nodes[1].params["value"], 7.5);
    assert_eq!(nodes[1].name, "Number Slider");
    assert_eq!(nodes[2].kind, NodeKind::Add);
    assert_eq!(nodes[2].name, NICKNAME);
    assert_eq!(nodes[2].position, [-25.5, 130.25]);
    assert!(!nodes[2].preview);
    assert_eq!(nodes[2].params["a"], -1.25);
    assert_eq!(nodes[2].inputs["a"], nodes[0].id);
    assert_eq!(nodes[2].inputs["b"], nodes[3].id);
    assert_eq!(nodes[3].kind, NodeKind::MergeTree);
    assert_eq!(nodes[3].inputs["a"], nodes[1].id);
    assert_eq!(nodes[3].inputs["b"], nodes[0].id);
    let evaluation = Evaluator::default().evaluate(graph, &|| false);
    let result = evaluation.outputs[&nodes[2].id].as_ref().unwrap();
    assert_eq!(result.branches.len(), 1);
    let values: Vec<_> = result.branches.values().flatten().cloned().collect();
    assert_eq!(values, [Value::Number(10.75), Value::Number(6.5)]);

    // The source is live before disconnect; the archived scalar becomes
    // observable only after the same native input is disconnected.
    let add_id = nodes[2].id;
    let mut disconnected = graph.clone();
    disconnected.disconnect(add_id, "a");
    assert_eq!(disconnected.node(add_id).unwrap().params["a"], -1.25);
    let evaluation = Evaluator::default().evaluate(&disconnected, &|| false);
    let result = evaluation.outputs[&add_id].as_ref().unwrap();
    let values: Vec<_> = result.branches.values().flatten().cloned().collect();
    assert_eq!(values, [Value::Number(6.25), Value::Number(2.0)]);
}

#[test]
fn opaque_text_is_inspectable_but_unknown_component_cannot_convert() {
    let unknown = XML
        .replace(ADD, "abc00000-0000-4000-8000-000000000099")
        .replace(
            "<item name=\"Hidden\">true</item>",
            "<item name=\"UserText\">  行&#10;<![CDATA[<raw>&]]>  </item>",
        );
    let report = ghx::inspect(unknown.as_bytes()).unwrap();
    assert_eq!(report.source_xml, unknown);
    assert_eq!(report.objects[2].name, "Addition");
    assert_eq!(report.objects[2].candidate_node, None);
    assert_eq!(
        report.objects[2].panel_text.as_deref(),
        Some("  行\n<raw>&  ")
    );
    assert_eq!(report.summary.unmapped_objects, 1);
    assert_eq!(report.summary.resolved_connections, 3);
    assert!(
        ghx::convert(unknown.as_bytes())
            .unwrap_err()
            .contains("unsupported object #2")
    );
}

#[test]
fn malformed_xml_and_ambiguous_fields_fail_before_conversion() {
    let cases = [
        (XML.replace("&#x1F680;", "&undefined;"), "invalid GHX XML"),
        (
            XML.replace(
                "<item name=\"Hidden\">true</item>",
                "<item name=\"NickName\">duplicate</item>",
            ),
            "duplicate field NickName",
        ),
        (
            XML.replace(
                "<item name=\"SourceCount\">2</item>",
                "<item name=\"SourceCount\">3</item>",
            ),
            "inconsistent SourceCount",
        ),
        (
            XML.replace("入力&#66;", "<child/>"),
            "expected scalar item NickName",
        ),
    ];
    for (xml, expected) in cases {
        assert_ne!(xml, XML);
        let error = ghx::inspect(xml.as_bytes()).unwrap_err();
        assert!(error.contains(expected), "{error}");
        assert!(ghx::convert(xml.as_bytes()).is_err());
    }
}

#[test]
fn preserved_settings_do_not_imply_successful_native_conversion() {
    let cases = [
        (
            XML.replace(">-1.25</item>", ">NaN</item>"),
            "non-finite GHX number",
        ),
        (
            XML.replace(
                "<item name=\"NickName\">  入力&#66;  </item>",
                "<item name=\"DataMapping\">2</item>",
            ),
            "unmapped setting DataMapping",
        ),
    ];
    for (xml, expected) in cases {
        assert_ne!(xml, XML);
        let report = ghx::inspect(xml.as_bytes()).unwrap();
        assert_eq!(report.source_xml, xml);
        assert_eq!(report.summary.mapped_candidates, 3);
        assert_eq!(report.summary.resolved_connections, 3);
        assert!(report.diagnostics.is_empty());
        let error = ghx::convert(xml.as_bytes()).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
}
