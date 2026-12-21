//! Non-executable migration assistance layered over the existing GHX importer.
//! A candidate is not evidence of numerical or Data Tree equivalence.
use crate::ghx::{self, Object, Port, Report};
use crate::model::{NodeId, NodeKind};
use crate::persistence::{self, Project};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::path::Path;

const NIL_GUID: &str = "00000000-0000-0000-0000-000000000000";
const MAX_CANDIDATES: usize = 4;
const MAX_REPORT_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Disposition {
    StructurallyConverted,
    CandidateOnly,
    Placeholder,
}

#[derive(Debug, Serialize)]
pub struct PortMapping {
    pub source_guid: String,
    pub source_index: Option<usize>,
    /// A potential input key (or "primary" output); absent if unverified.
    pub native_port: Option<&'static str>,
    pub confirmed_in_conversion: bool,
    /// Actual upstream native node, including a generated MergeTree if present.
    pub native_upstream: Option<NodeId>,
}

#[derive(Debug, Serialize)]
pub struct NodeMigration {
    pub source_index: usize,
    pub instance_guid: String,
    pub disposition: Disposition,
    pub native_node_id: Option<NodeId>,
    /// Exact archived GUID match first, otherwise manual name matches only.
    pub candidate_basis: &'static str,
    pub candidates: Vec<NodeKind>,
    pub candidate_count: usize,
    pub inputs: Vec<PortMapping>,
    pub outputs: Vec<PortMapping>,
    pub warnings: Vec<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct LibraryDependency {
    pub library_guid: String,
    pub source_indices: Vec<usize>,
    /// No installed-plugin scan is performed. Nonzero does not prove missing.
    pub status: &'static str,
}

#[derive(Debug, Serialize)]
pub struct GeneratedNode {
    pub native_node_id: NodeId,
    pub kind: NodeKind,
    pub inputs: BTreeMap<String, NodeId>,
}

#[derive(Debug, Serialize)]
pub struct MigrationReport {
    pub format: &'static str,
    pub structural_conversion_succeeded: bool,
    pub native_mapping_verified: bool,
    pub evaluation_performed: bool,
    pub approximation_applied: bool,
    pub conversion_error: Option<String>,
    pub nodes: Vec<NodeMigration>,
    pub generated_nodes: Vec<GeneratedNode>,
    pub library_dependencies: Vec<LibraryDependency>,
    pub warnings: Vec<&'static str>,
    /// The authoritative inert archive, including all object/port details,
    /// connection endpoints and order, and exact original XML.
    pub source: Report,
}

fn normalized(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn name_index() -> BTreeMap<String, BTreeSet<NodeKind>> {
    let mut index = BTreeMap::<String, BTreeSet<NodeKind>>::new();
    for kind in NodeKind::library() {
        for name in [kind.spec().label.to_owned(), format!("{kind:?}")] {
            let key = normalized(&name);
            if !key.is_empty() {
                index.entry(key).or_default().insert(kind);
            }
        }
    }
    index
}

fn guid_input(kind: NodeKind, port: &Port) -> Option<&'static str> {
    let i = port.index?;
    match kind {
        NodeKind::Point => {
            let key = *["x", "y", "z"].get(i)?;
            let name = normalized(&port.name);
            (name == key || name == format!("{key}coordinate")).then_some(key)
        }
        NodeKind::Add | NodeKind::Subtract | NodeKind::Multiply => {
            let key = *["a", "b"].get(i)?;
            (normalized(&port.name) == key).then_some(key)
        }
        _ => None,
    }
}

fn name_input(kind: NodeKind, port: &Port) -> Option<&'static str> {
    let name = normalized(&port.name);
    if name.is_empty() {
        return None;
    }
    let mut matches = kind
        .spec()
        .inputs
        .iter()
        .filter(|p| name == normalized(p.key) || name == normalized(p.label));
    let key = matches.next()?.key;
    matches.next().is_none().then_some(key)
}

fn port_mapping(
    port: &Port,
    native_port: Option<&'static str>,
    native: Option<&crate::model::Node>,
) -> PortMapping {
    PortMapping {
        source_guid: port.instance_guid.clone(),
        source_index: port.index,
        native_port,
        confirmed_in_conversion: native.is_some() && native_port.is_some(),
        native_upstream: native
            .and_then(|n| native_port.and_then(|key| n.inputs.get(key).copied())),
    }
}

// The existing converter creates archived objects first, in inspection order,
// then synthetic wire helpers. Fail closed if that contract changes.
fn mapping_verified(source: &Report, project: &Project) -> bool {
    project.graph.nodes.len() >= source.objects.len()
        && source
            .objects
            .iter()
            .zip(&project.graph.nodes)
            .enumerate()
            .all(|(i, (o, n))| {
                let name = if o.nickname.is_empty() {
                    &o.name
                } else {
                    &o.nickname
                };
                o.index == i
                    && NodeId::try_from(i).ok() == Some(n.id)
                    && Some(n.kind) == o.candidate_node
                    && Some(n.position) == o.position
                    && &n.name == name
            })
        && project.graph.nodes[source.objects.len()..]
            .iter()
            .all(|n| n.kind == NodeKind::MergeTree)
}

fn node_migration(
    object: &Object,
    native: Option<&crate::model::Node>,
    index: &BTreeMap<String, BTreeSet<NodeKind>>,
) -> NodeMigration {
    let (candidate_basis, candidates, candidate_count) = if let Some(kind) = object.candidate_node {
        ("archived_guid", vec![kind], 1)
    } else if let Some(kinds) = index.get(&normalized(&object.name)) {
        (
            "name_only_unverified",
            kinds.iter().take(MAX_CANDIDATES).copied().collect(),
            kinds.len(),
        )
    } else {
        ("none", Vec::new(), 0)
    };
    let disposition = if native.is_some() {
        Disposition::StructurallyConverted
    } else if object.candidate_node.is_some() {
        Disposition::CandidateOnly
    } else {
        Disposition::Placeholder
    };
    let mut warnings = Vec::new();
    if native.is_none() {
        warnings.push("not_materialized_original_retained_in_source");
    }
    if object.candidate_node.is_none() {
        warnings.push("unsupported_component_manual_replacement_required");
    }
    if candidate_basis == "name_only_unverified" {
        warnings.push("name_match_does_not_establish_behavior_or_port_compatibility");
    }
    if object
        .library_guid
        .as_deref()
        .is_some_and(|g| g != NIL_GUID)
    {
        warnings.push("library_dependency_unverified");
    }
    if object.slider_value.is_some() {
        warnings.push("slider_range_step_and_display_settings_not_migrated");
    }
    if object.toggle_value.is_some()
        || object.panel_text.is_some()
        || !object.group_members.is_empty()
    {
        warnings.push("toggle_panel_or_group_data_retained_in_archive_only");
    }
    if object.inputs.iter().any(|p| p.sources.len() > 1) {
        warnings.push("multi_source_input_order_retained_review_tree_semantics");
    }
    let inputs = object
        .inputs
        .iter()
        .map(|p| {
            let key = if let Some(kind) = object.candidate_node {
                guid_input(kind, p)
            } else if candidates.len() == 1 && candidate_count == 1 {
                name_input(candidates[0], p)
            } else {
                None
            };
            port_mapping(p, key, native)
        })
        .collect();
    let outputs = object
        .outputs
        .iter()
        .map(|p| {
            let key = (object.outputs.len() == 1
                && match object.candidate_node {
                    Some(NodeKind::Number) => p.index.is_none(),
                    Some(
                        NodeKind::Point | NodeKind::Add | NodeKind::Subtract | NodeKind::Multiply,
                    ) => p.index == Some(0),
                    _ => false,
                })
            .then_some("primary");
            // An output is not an input, even if a future input is named primary.
            let mut mapping = port_mapping(p, key, native);
            mapping.native_upstream = None;
            mapping
        })
        .collect();
    NodeMigration {
        source_index: object.index,
        instance_guid: object.instance_guid.clone(),
        disposition,
        native_node_id: native.map(|n| n.id),
        candidate_basis,
        candidates,
        candidate_count,
        inputs,
        outputs,
        warnings,
    }
}

fn build(source: Report, conversion: Result<Project, String>) -> MigrationReport {
    let structural_conversion_succeeded = conversion.is_ok();
    let project = conversion.as_ref().ok();
    let native_mapping_verified = project.is_some_and(|p| mapping_verified(&source, p));
    let native = project.filter(|_| native_mapping_verified);
    let index = name_index();
    let nodes = source
        .objects
        .iter()
        .enumerate()
        .map(|(i, o)| node_migration(o, native.map(|p| &p.graph.nodes[i]), &index))
        .collect();
    let generated_nodes = native.map_or_else(Vec::new, |p| {
        p.graph.nodes[source.objects.len()..]
            .iter()
            .map(|n| GeneratedNode {
                native_node_id: n.id,
                kind: n.kind,
                inputs: n.inputs.clone(),
            })
            .collect()
    });
    let mut libraries = BTreeMap::<String, Vec<usize>>::new();
    for object in &source.objects {
        if let Some(guid) = object.library_guid.as_deref().filter(|g| *g != NIL_GUID) {
            libraries
                .entry(guid.to_owned())
                .or_default()
                .push(object.index);
        }
    }
    let library_dependencies = libraries
        .into_iter()
        .map(|(library_guid, source_indices)| LibraryDependency {
            library_guid,
            source_indices,
            status: "availability_unknown_not_loaded",
        })
        .collect();
    let mut warnings = vec![
        "structural_conversion_is_not_evaluated_equivalence",
        "no_automatic_approximation_or_candidate_substitution",
        "source_xml_and_unmigrated_settings_retained_in_inert_report",
        "review_tree_matching_geometry_units_and_tolerances_before_use",
        "presentation_and_slider_ui_metadata_not_fully_transferred",
        "plugin_availability_not_scanned",
    ];
    if !structural_conversion_succeeded {
        warnings.push("strict_conversion_refused_no_native_graph_materialized");
    } else if !native_mapping_verified {
        warnings.push("native_mapping_unverified_no_ids_reported");
    }
    MigrationReport {
        format: "nodes-ghx-migration-v1",
        structural_conversion_succeeded,
        native_mapping_verified,
        evaluation_performed: false,
        approximation_applied: false,
        conversion_error: conversion.err(),
        nodes,
        generated_nodes,
        library_dependencies,
        warnings,
        source,
    }
}

/// Uses the existing bounded file reader and strict conversion; never evaluates
/// nodes, loads plugins or modifies the source. Refusal still yields a report.
pub fn prepare_migration(input: &Path) -> Result<MigrationReport, String> {
    let (source, conversion) = ghx::prepare_import(input)?;
    Ok(build(source, conversion))
}

struct LimitedWriter<W> {
    inner: W,
    remaining: usize,
}

impl<W: Write> Write for LimitedWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.remaining {
            return Err(io::Error::other("migration report exceeds 64 MiB"));
        }
        let count = self.inner.write(bytes)?;
        self.remaining -= count;
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Atomically save an inert, bounded JSON sidecar. Existing destinations survive
/// parsing/serialization errors. The report is not a .morph project.
pub fn write_report(input: &Path, output: &Path) -> Result<(), String> {
    if !output
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("json"))
    {
        return Err("migration report destination must be .json".into());
    }
    if input == output
        || matches!((std::fs::canonicalize(input), std::fs::canonicalize(output)),
            (Ok(source), Ok(target)) if source == target)
    {
        return Err("migration report must not replace the source".into());
    }
    let report = prepare_migration(input)?;
    persistence::atomic_write(output, |file| {
        let mut writer = LimitedWriter {
            inner: file,
            remaining: MAX_REPORT_BYTES,
        };
        serde_json::to_writer(&mut writer, &report).map_err(io::Error::other)?;
        writer.write_all(b"\n")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADD: &str = include_str!("../examples/interop/scalar-add.ghx");
    const ORDERED: &str = include_str!("../tests/fixtures/ghx/ordered.ghx");

    fn report(xml: &str) -> MigrationReport {
        build(
            ghx::inspect(xml.as_bytes()).unwrap(),
            ghx::convert(xml.as_bytes()),
        )
    }

    #[test]
    fn guid_mapping_and_actual_native_inputs() {
        let r = report(ADD);
        assert!(r.structural_conversion_succeeded && r.native_mapping_verified);
        assert_eq!(r.source.source_xml, ADD);
        assert_eq!(r.nodes.len(), 2);
        assert_eq!(r.nodes[0].native_node_id, Some(0));
        assert_eq!(r.nodes[1].native_node_id, Some(1));
        assert_eq!(r.nodes[1].inputs[0].native_port, Some("a"));
        assert_eq!(r.nodes[1].inputs[1].native_port, Some("b"));
        assert_eq!(r.nodes[1].inputs[0].native_upstream, Some(0));
        assert!(r.nodes[1].outputs[0].confirmed_in_conversion);
        assert!(!r.evaluation_performed && !r.approximation_applied);
    }

    #[test]
    fn ordered_wire_helper_is_not_an_original_object() {
        let r = report(ORDERED);
        assert!(r.native_mapping_verified);
        assert_eq!(r.nodes.len(), 4);
        assert_eq!(r.generated_nodes.len(), 1);
        let helper = &r.generated_nodes[0];
        assert_eq!(helper.kind, NodeKind::MergeTree);
        assert_eq!(helper.inputs["a"], 0);
        assert_eq!(helper.inputs["b"], 1);
        assert_eq!(
            r.nodes[3].inputs[0].native_upstream,
            Some(helper.native_node_id)
        );
        assert_eq!(r.source.connections[0].source_order, 0);
        assert_eq!(r.source.connections[1].source_order, 1);
    }

    #[test]
    fn unknown_component_and_library_are_inert_and_not_dropped() {
        let xml = ADD
            .replace(
                "a0d62394-a118-422d-abb3-6af115c75b25",
                "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa",
            )
            .replace(
                "<item name=\"Name\">Addition</item>",
                "<item name=\"Name\">Add</item>",
            )
            .replace(
                "<item name=\"GUID\">aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa</item>",
                concat!(
                    "<item name=\"GUID\">aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa</item>",
                    "<item name=\"Lib\">bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb</item>"
                ),
            );
        let r = report(&xml);
        assert!(!r.structural_conversion_succeeded);
        assert_eq!(r.source.source_xml, xml);
        assert_eq!(r.source.connections.len(), 2);
        assert!(matches!(r.nodes[0].disposition, Disposition::CandidateOnly));
        assert!(matches!(r.nodes[1].disposition, Disposition::Placeholder));
        assert!(r.nodes.iter().all(|n| n.native_node_id.is_none()));
        assert_eq!(r.nodes[1].candidate_basis, "name_only_unverified");
        assert!(r.nodes[1].candidates.contains(&NodeKind::Add));
        assert!(!r.nodes[1].inputs[0].confirmed_in_conversion);
        assert_eq!(r.library_dependencies[0].source_indices, vec![1]);
        assert_eq!(
            r.library_dependencies[0].status,
            "availability_unknown_not_loaded"
        );
        assert!(r.conversion_error.is_some());
    }

    #[test]
    fn missing_wire_remains_in_source_and_prevents_conversion() {
        let xml = ADD.replace(
            "<item name=\"Source\" index=\"0\">11111111-1111-1111-1111-111111111111</item>",
            "<item name=\"Source\" index=\"0\">cccccccc-cccc-cccc-cccc-cccccccccccc</item>",
        );
        let r = report(&xml);
        assert!(!r.structural_conversion_succeeded);
        assert_eq!(r.source.summary.unresolved_connections, 2);
        assert!(
            r.source
                .connections
                .iter()
                .all(|w| w.source_object.is_none())
        );
        assert_eq!(r.source.source_xml, xml);
    }

    #[test]
    fn mapping_fails_closed_if_conversion_order_changes() {
        let source = ghx::inspect(ADD.as_bytes()).unwrap();
        let mut project = ghx::convert(ADD.as_bytes()).unwrap();
        project.graph.nodes.swap(0, 1);
        let r = build(source, Ok(project));
        assert!(r.structural_conversion_succeeded);
        assert!(!r.native_mapping_verified);
        assert!(r.nodes.iter().all(|n| n.native_node_id.is_none()));
    }

    #[test]
    fn file_report_is_atomic_and_preserves_source() {
        let directory = std::env::temp_dir().join(format!(
            "nodes-ghx-migration-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&directory).unwrap();
        let input = directory.join("work.ghx");
        let output = directory.join("report.json");
        std::fs::write(&input, ADD).unwrap();
        write_report(&input, &output).unwrap();
        let saved = std::fs::read(&output).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&saved).unwrap();
        assert_eq!(json["format"], "nodes-ghx-migration-v1");
        assert_eq!(json["source"]["source_xml"], ADD);
        assert_eq!(std::fs::read_to_string(&input).unwrap(), ADD);
        std::fs::write(&input, "<invalid/>").unwrap();
        assert!(write_report(&input, &output).is_err());
        assert_eq!(std::fs::read(&output).unwrap(), saved);
        assert!(write_report(&input, &input).is_err());
        let binary = directory.join("work.gh");
        std::fs::write(&binary, ADD).unwrap();
        assert!(write_report(&binary, &output).is_err());
        assert_eq!(std::fs::read(&output).unwrap(), saved);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn report_writer_limit_is_enforced() {
        let mut writer = LimitedWriter {
            inner: Vec::new(),
            remaining: 3,
        };
        writer.write_all(b"abc").unwrap();
        assert!(writer.write_all(b"d").is_err());
        assert_eq!(writer.inner.as_slice(), b"abc");
    }
}
