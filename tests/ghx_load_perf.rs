//! Self-authored GHX inspection workloads; no Grasshopper-generated assets.
//! See the PR description for same-fixture, same-machine comparison commands.

use nodes::ghx;
use std::fmt::Write as _;
use std::hint::black_box;
use std::time::{Duration, Instant};
use xml::reader::EventReader;

const UNKNOWN: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const SLIDER: &str = "57da07bd-ecab-415d-9d86-af36d7073abc";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Groups,
    Strings,
    Ports,
    Duplicate,
    Sliders,
}

#[derive(Clone, Copy)]
struct Case {
    label: &'static str,
    count: usize,
    shape: Shape,
}

const CASES: &[Case] = &[
    Case {
        label: "groups-100",
        count: 100,
        shape: Shape::Groups,
    },
    Case {
        label: "groups-1000",
        count: 1_000,
        shape: Shape::Groups,
    },
    Case {
        label: "groups-10000",
        count: 10_000,
        shape: Shape::Groups,
    },
    Case {
        label: "strings-1000",
        count: 1_000,
        shape: Shape::Strings,
    },
    Case {
        label: "ports-100",
        count: 100,
        shape: Shape::Ports,
    },
    Case {
        label: "ports-1000",
        count: 1_000,
        shape: Shape::Ports,
    },
    Case {
        label: "ports-2000",
        count: 2_000,
        shape: Shape::Ports,
    },
    Case {
        label: "sliders-1000",
        count: 1_000,
        shape: Shape::Sliders,
    },
    Case {
        label: "duplicate-10000",
        count: 10_000,
        shape: Shape::Duplicate,
    },
];

fn guid(object: usize, slot: usize) -> String {
    let value = object * 4 + slot;
    format!("00000000-0000-4000-8000-{value:012x}")
}

fn item(out: &mut String, name: &str, value: &str) {
    write!(out, "<item name=\"{name}\">{value}</item>").unwrap();
}

fn archive(case: Case) -> Vec<u8> {
    let mut out = String::from(
        r#"<?xml version="1.0" encoding="utf-8"?><Archive><chunks><chunk name="Definition"><chunks><chunk name="DefinitionObjects"><items>"#,
    );
    item(&mut out, "ObjectCount", &case.count.to_string());
    out.push_str("</items><chunks>");
    let nickname = "日本語 &amp; ".repeat(128);

    for i in 0..case.count {
        write!(out, r#"<chunk name="Object" index="{i}"><items>"#).unwrap();
        let (component, name) = match case.shape {
            Shape::Ports => (UNKNOWN, "Synthetic component"),
            Shape::Sliders => (SLIDER, "Number Slider"),
            _ => (UNKNOWN, "Group"),
        };
        item(&mut out, "GUID", component);
        item(&mut out, "Name", name);
        out.push_str(r#"</items><chunks><chunk name="Container"><items>"#);
        let object = if case.shape == Shape::Duplicate && i == case.count - 1 {
            0
        } else {
            i
        };
        item(&mut out, "InstanceGuid", &guid(object, 0));
        if case.shape == Shape::Strings {
            item(&mut out, "NickName", &nickname);
        }
        out.push_str("</items>");

        if case.shape == Shape::Ports {
            out.push_str(r#"<chunks><chunk name="ParameterData"><items>"#);
            item(&mut out, "InputCount", if i == 0 { "0" } else { "1" });
            item(&mut out, "OutputCount", "2");
            out.push_str("</items><chunks>");
            if i > 0 {
                out.push_str(r#"<chunk name="InputParam" index="0"><items>"#);
                item(&mut out, "InstanceGuid", &guid(i, 1));
                item(&mut out, "SourceCount", "2");
                // Physical XML order differs from archived source order.
                for index in [1, 0] {
                    let source = guid(i - 1, 3 - index);
                    write!(out, r#"<item name="Source" index="{index}">"#).unwrap();
                    out.push_str(&source);
                    out.push_str("</item>");
                }
                out.push_str("</items></chunk>");
            }
            for index in [1, 0] {
                write!(out, r#"<chunk name="OutputParam" index="{index}">"#).unwrap();
                out.push_str("<items>");
                item(&mut out, "InstanceGuid", &guid(i, index + 2));
                item(&mut out, "SourceCount", "0");
                out.push_str("</items></chunk>");
            }
            out.push_str("</chunks></chunk></chunks>");
        } else if case.shape == Shape::Sliders {
            out.push_str(r#"<chunks><chunk name="Attributes"><items>"#);
            out.push_str(r#"<item name="Pivot"><X>50</X><Y>100</Y></item>"#);
            out.push_str(r#"</items></chunk><chunk name="Slider"><items>"#);
            item(&mut out, "Min", "0");
            item(&mut out, "Max", "10");
            item(&mut out, "Value", "7");
            out.push_str("</items></chunk></chunks>");
        }
        out.push_str("</chunk></chunks></chunk>");
    }
    out.push_str("</chunks></chunk></chunks></chunk></chunks></Archive>");
    let bytes = out.into_bytes();
    assert!(bytes.len() <= ghx::MAX_BYTES);
    bytes
}

fn verify(case: Case, bytes: &[u8], result: Result<ghx::Report, String>) {
    if case.shape == Shape::Duplicate {
        assert!(
            result
                .expect_err("duplicate GUID must be rejected")
                .contains("duplicate object GUID")
        );
        return;
    }

    let report = result.expect("generated archive must inspect");
    assert!(
        report.source_xml.as_bytes() == bytes,
        "exact source changed"
    );
    assert_eq!(report.summary.objects, case.count);
    assert_eq!(report.objects.len(), case.count);
    let unmapped = if case.shape == Shape::Sliders {
        0
    } else {
        case.count
    };
    assert_eq!(report.summary.unmapped_objects, unmapped);
    assert_eq!(report.summary.unresolved_connections, 0);
    let expected_nickname = "日本語 & ".repeat(128);
    for (i, object) in report.objects.iter().enumerate() {
        assert_eq!(object.index, i);
        assert_eq!(object.instance_guid, guid(i, 0));
        if case.shape == Shape::Strings {
            assert_eq!(object.nickname, expected_nickname.trim());
        }
        if case.shape == Shape::Ports {
            assert_eq!(object.inputs.len(), if i == 0 { 0 } else { 1 });
            assert_eq!(object.outputs.len(), 2);
            for (index, port) in object.outputs.iter().enumerate() {
                assert_eq!(port.index, Some(index));
                assert_eq!(port.instance_guid, guid(i, index + 2));
            }
        } else if case.shape == Shape::Sliders {
            assert!(object.inputs.is_empty());
            assert_eq!(object.outputs.len(), 1);
            assert_eq!(object.outputs[0].index, None);
            assert_eq!(object.outputs[0].instance_guid, guid(i, 0));
            assert_eq!(object.slider_value, Some(7.0));
        } else {
            assert!(object.inputs.is_empty());
            assert!(object.outputs.is_empty());
        }
    }

    let wires = if case.shape == Shape::Ports {
        2 * (case.count - 1)
    } else {
        0
    };
    assert_eq!(report.summary.connections, wires);
    assert_eq!(report.summary.resolved_connections, wires);
    assert_eq!(report.connections.len(), wires);
    for (i, pair) in report.connections.as_chunks::<2>().0.iter().enumerate() {
        for (order, wire) in pair.iter().enumerate() {
            assert_eq!(wire.source_object, Some(i));
            assert_eq!(wire.source_port, Some(1 - order));
            assert_eq!(wire.source_guid, guid(i, 3 - order));
            assert_eq!(wire.target_object, i + 1);
            assert_eq!(wire.target_port, Some(0));
            assert_eq!(wire.source_order, order);
        }
    }
}

#[test]
fn generated_ghx_archives_preserve_inspection_contract() {
    for &case in CASES {
        let bytes = archive(case);
        verify(case, &bytes, ghx::inspect(&bytes));
        if case.shape == Shape::Sliders {
            let project = ghx::convert(&bytes).expect("scalar slider conversion");
            assert_eq!(project.graph.nodes.len(), case.count);
        }
    }
}

fn xml_events_only(bytes: &[u8]) {
    // Tokenization proxy, NOT the production xml_tree phase: it intentionally
    // omits retained tree construction, validation and reference resolution.
    for event in EventReader::new(black_box(bytes)) {
        drop(black_box(event.expect("valid XML")));
    }
}

fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000.0
}

#[test]
#[ignore = "manual same-machine inspection benchmark"]
fn benchmark_ghx_load() {
    let selected = std::env::var("NODES_GHX_PERF_CASE").ok();
    let mut ran = false;
    println!(concat!(
        "case,objects,xml_bytes,inspect_min_ms,inspect_p50_ms,",
        "inspect_max_ms,xml_events_p50_ms,convert_p50_ms"
    ));
    for &case in CASES {
        if selected.as_deref().is_some_and(|name| name != case.label) {
            continue;
        }
        ran = true;
        let bytes = archive(case);
        verify(case, &bytes, ghx::inspect(&bytes));
        xml_events_only(&bytes);

        let mut inspect = Vec::with_capacity(7);
        let mut xml = Vec::with_capacity(7);
        let mut convert = Vec::with_capacity(7);
        for _ in 0..7 {
            let start = Instant::now();
            let report = ghx::inspect(black_box(bytes.as_slice()));
            inspect.push(start.elapsed());
            verify(case, &bytes, report);

            let start = Instant::now();
            xml_events_only(&bytes);
            xml.push(start.elapsed());

            if case.shape == Shape::Sliders {
                let start = Instant::now();
                let project = ghx::convert(black_box(bytes.as_slice()));
                convert.push(start.elapsed());
                assert_eq!(
                    project.expect("scalar conversion").graph.nodes.len(),
                    case.count
                );
            }
        }
        inspect.sort_unstable();
        xml.sort_unstable();
        convert.sort_unstable();
        let convert_ms = convert
            .get(3)
            .map_or_else(|| "NA".to_owned(), |&time| format!("{:.3}", millis(time)));
        println!(
            "{},{},{},{:.3},{:.3},{:.3},{:.3},{}",
            case.label,
            case.count,
            bytes.len(),
            millis(inspect[0]),
            millis(inspect[3]),
            millis(inspect[6]),
            millis(xml[3]),
            convert_ms,
        );
    }
    assert!(ran, "unknown NODES_GHX_PERF_CASE");
}
