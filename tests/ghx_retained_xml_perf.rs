//! Retention-focused synthetic GHX archive; no third-party sample or plugin code.
use nodes::ghx::{self, Report};
use serde_json::Value;
use std::fmt::Write as _;
use std::hint::black_box;
use std::time::Instant;

const PAYLOAD: &str = "日本語 & <metadata>";
const UNKNOWN: &str = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";

fn id(object: usize, slot: usize) -> String {
    format!("11111111-2222-3333-4444-{:012x}", object * 4 + slot)
}

fn archive(count: usize) -> String {
    let mut xml = String::new();
    write!(
        xml,
        r#"<Archive><chunks><chunk name="Definition"><chunks><chunk name="DefinitionObjects"><items><item name="ObjectCount">{count}</item></items><chunks>"#
    )
    .unwrap();
    let payload = PAYLOAD.repeat(64);
    for i in 0..count {
        let object = id(i, 0);
        let input = id(i, 1);
        let output_a = id(i, 2);
        let output_b = id(i, 3);
        // Reverse the physical output and source order. Indices, not XML
        // appearance, determine the archived endpoint order.
        write!(
            xml,
            r#"<chunk name="Object" index="{i}"><items><item name="GUID">{UNKNOWN}</item><item name="Name">Plugin &amp; Metadata</item></items><chunks><chunk name="Container"><items><item name="InstanceGuid">{object}</item><item name="NickName">日本語 &lt;名&gt;</item><item name="UserText"><![CDATA[{payload}]]></item></items><chunks><chunk name="ParameterData"><items><item name="InputCount">1</item><item name="OutputCount">2</item></items><chunks><chunk name="OutputParam" index="1"><items><item name="InstanceGuid">{output_b}</item><item name="Name">B</item><item name="PluginPayload"><![CDATA[{payload}]]></item></items></chunk><chunk name="OutputParam" index="0"><items><item name="InstanceGuid">{output_a}</item><item name="Name">A</item><item name="PluginPayload"><![CDATA[{payload}]]></item></items></chunk><chunk name="InputParam" index="0"><items><item name="InstanceGuid">{input}</item><item name="Name">In</item><item name="PluginPayload"><![CDATA[{payload}]]></item>"#
        )
        .unwrap();
        if i == 0 {
            xml.push_str(r#"<item name="SourceCount">0</item>"#);
        } else {
            let a = id(i - 1, 2);
            let b = id(i - 1, 3);
            write!(
                xml,
                r#"<item name="SourceCount">2</item><item name="Source" index="1">{a}</item><item name="Source" index="0">{b}</item>"#
            )
            .unwrap();
        }
        xml.push_str("</items></chunk></chunks></chunk></chunks></chunk></chunks></chunk>");
    }
    xml.push_str("</chunks></chunk></chunks></chunk></chunks></Archive>");
    assert!(xml.len() <= ghx::MAX_BYTES);
    xml
}

fn named<'a>(element: &'a Value, wrapper: &str, name: &str) -> &'a Value {
    element["children"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["tag"] == wrapper)
        .unwrap()["children"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["attributes"]["name"] == name)
        .unwrap()
}

fn check(report: &Report, xml: &str, count: usize) {
    assert_eq!(report.format, "nodes-ghx-inspection-v1");
    assert_eq!(report.source_xml, xml);
    assert_eq!(report.summary.objects, count);
    assert_eq!(report.summary.unmapped_objects, count);
    assert_eq!(report.summary.mapped_candidates, 0);
    assert_eq!(report.summary.connections, 2 * (count - 1));
    assert_eq!(report.summary.resolved_connections, 2 * (count - 1));
    assert_eq!(report.summary.unresolved_connections, 0);
    assert_eq!(report.diagnostics.len(), count);
    let payload = PAYLOAD.repeat(64);
    for (i, object) in report.objects.iter().enumerate() {
        assert_eq!(object.index, i);
        assert_eq!(object.instance_guid, id(i, 0));
        assert_eq!(object.name, "Plugin & Metadata");
        assert_eq!(object.nickname, "日本語 <名>");
        assert_eq!(object.panel_text.as_deref(), Some(payload.as_str()));
        assert!(object.candidate_node.is_none());
        assert_eq!(object.inputs.len(), 1);
        assert_eq!(object.outputs.len(), 2);
        assert_eq!(object.outputs[0].index, Some(0));
        assert_eq!(object.outputs[1].index, Some(1));
        assert_eq!(object.outputs[0].instance_guid, id(i, 2));
        assert_eq!(object.outputs[1].instance_guid, id(i, 3));
        if i != 0 {
            for (order, port) in [(0, 1), (1, 0)] {
                let wire = &report.connections[(i - 1) * 2 + order];
                assert_eq!(wire.source_object, Some(i - 1));
                assert_eq!(wire.source_port, Some(port));
                assert_eq!(wire.target_object, i);
                assert_eq!(wire.target_port, Some(0));
                assert_eq!(wire.source_order, order);
                assert_eq!(wire.source_guid, id(i - 1, port + 2));
            }
        }
    }
    // The report schema exposes full object and port details, not pointers.
    // Independently check both copies of the serialized opaque payload.
    for i in [0, count - 1] {
        let json = serde_json::to_value(&report.objects[i]).unwrap();
        let container = named(&json["details"], "chunks", "Container");
        let parameters = named(container, "chunks", "ParameterData");
        let chunks = parameters["children"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["tag"] == "chunks")
            .unwrap()["children"]
            .as_array()
            .unwrap();
        for (archived, port) in [
            (&chunks[0], &json["outputs"][1]),
            (&chunks[1], &json["outputs"][0]),
            (&chunks[2], &json["inputs"][0]),
        ] {
            assert_eq!(&port["details"], archived);
            assert_eq!(
                named(&port["details"], "items", "PluginPayload")["text"],
                payload.as_str()
            );
        }
        assert_eq!(
            named(container, "items", "UserText")["text"],
            payload.as_str()
        );
    }
}

#[test]
fn retained_large_archive_preserves_details_and_endpoint_order() {
    // About 6 MiB of XML, with long opaque payloads on both ports and objects.
    let xml = archive(800);
    let report = ghx::inspect(xml.as_bytes()).unwrap();
    check(&report, &xml, 800);
    assert!(ghx::convert(xml.as_bytes()).is_err());
}

#[test]
#[ignore = "opt-in release benchmark; compare identical fixture on base and head"]
fn benchmark_retained_ghx() {
    let selected = std::env::var("NODES_GHX_RETENTION_COUNT").ok();
    for count in [100, 400, 800] {
        if let Some(value) = &selected
            && value != &count.to_string()
        {
            continue;
        }
        let xml = archive(count);
        let report = ghx::inspect(xml.as_bytes()).unwrap();
        check(&report, &xml, count);
        drop(report);
        let mut elapsed = Vec::with_capacity(7);
        for _ in 0..7 {
            let start = Instant::now();
            let report = ghx::inspect(black_box(xml.as_bytes())).unwrap();
            black_box(&report);
            elapsed.push(start.elapsed());
            drop(report);
        }
        elapsed.sort_unstable();
        println!(
            "objects={count} xml_bytes={} inspect_ms min={:.3} median={:.3} max={:.3}",
            xml.len(),
            elapsed[0].as_secs_f64() * 1000.0,
            elapsed[3].as_secs_f64() * 1000.0,
            elapsed[6].as_secs_f64() * 1000.0
        );
    }
}
