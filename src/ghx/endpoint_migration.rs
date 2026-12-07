//! A reviewed, wire-only bridge from archived GHX endpoints to native PortRef.
//! This module never guesses component semantics or silently rewrites a fan-in.
use super::{Report, SLIDER, inspect};
use crate::model::NodeId;
use crate::multi_port::{PortProject, PortRef, Wire};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceEvidence {
    ArchivedPort,
    StandaloneSlider,
    UnverifiedStandalone,
    Missing,
}

#[derive(Debug, Serialize)]
pub struct EndpointWire {
    pub source_guid: String,
    pub source_object_guid: Option<String>,
    pub source_port_index: Option<usize>,
    pub source_evidence: SourceEvidence,
    pub target_object_guid: String,
    pub target_port_guid: String,
    pub target_port_index: Option<usize>,
    /// Direct sources on an indexed component are ambiguous, not standalone parameters.
    pub target_is_unambiguous: bool,
    pub source_order: usize,
}

/// The original inspection remains authoritative for all non-wire information,
/// including unknown objects, raw parameters, tree modifiers and source XML.
#[derive(Debug, Serialize)]
pub struct EndpointArchive {
    pub inspection: Report,
    pub wires: Vec<EndpointWire>,
}

/// Read-only endpoint inventory. A fabricated or unverified implicit output
/// in the older inspector is not evidence for a native connection.
pub fn inspect_endpoints(bytes: &[u8]) -> Result<EndpointArchive, String> {
    let inspection = inspect(bytes)?;
    let mut wires = Vec::with_capacity(inspection.connections.len());
    for connection in &inspection.connections {
        let target = inspection
            .objects
            .get(connection.target_object)
            .ok_or("missing GHX target object")?;
        let input = target
            .inputs
            .iter()
            .find(|p| p.index == connection.target_port)
            .ok_or("missing GHX target port")?;
        let target_is_unambiguous = input.index.is_some()
            || target.details.chunk("Container")?.is_some_and(|c| {
                !c.chunks().any(|e| {
                    matches!(
                        e.name(),
                        "ParameterData" | "param_input" | "param_output"
                    )
                })
            });
        let source = connection
            .source_object
            .and_then(|index| inspection.objects.get(index));
        let evidence = match source {
            None => SourceEvidence::Missing,
            Some(object) => {
                let output = object.outputs.iter().find(|p| {
                    p.index == connection.source_port && p.instance_guid == connection.source_guid
                });
                match output {
                    Some(p) if p.index.is_some() => SourceEvidence::ArchivedPort,
                    Some(_)
                        if object.component_guid == SLIDER
                            && object.inputs.is_empty()
                            && object.outputs.len() == 1
                            && object.slider_value.is_some()
                            && object.details.chunk("Container")?.is_some_and(|c| {
                                !c.chunks().any(|e| {
                                    matches!(
                                        e.name(),
                                        "ParameterData" | "param_input" | "param_output"
                                    )
                                })
                            }) =>
                    {
                        SourceEvidence::StandaloneSlider
                    }
                    Some(_) => SourceEvidence::UnverifiedStandalone,
                    None => SourceEvidence::Missing,
                }
            }
        };
        wires.push(EndpointWire {
            source_guid: connection.source_guid.clone(),
            source_object_guid: source.map(|o| o.instance_guid.clone()),
            source_port_index: connection.source_port,
            source_evidence: evidence,
            target_object_guid: target.instance_guid.clone(),
            target_port_guid: input.instance_guid.clone(),
            target_port_index: input.index,
            target_is_unambiguous,
            source_order: connection.source_order,
        });
    }
    Ok(EndpointArchive { inspection, wires })
}

#[derive(Clone, Debug)]
pub struct TargetBinding {
    pub node: NodeId,
    pub input: String,
}

/// Apply only explicitly reviewed GUID bindings to a prepared native project.
/// The caller is responsible for component semantics, defaults and modifiers;
/// this is not an automatic GHX converter. Unknown objects remain in the
/// returned archive, never become executable components. The existing
/// single-source native contract cannot represent fan-in: reject it before
/// writing anything, retaining the order in inspect_endpoints instead.
/// Neither the input archive nor the supplied project is modified.
pub fn bind_reviewed_wires(
    bytes: &[u8],
    project: &PortProject,
    sources: &BTreeMap<String, PortRef>,
    targets: &BTreeMap<String, TargetBinding>,
) -> Result<(EndpointArchive, PortProject), String> {
    let archive = inspect_endpoints(bytes)?;
    if archive
        .inspection
        .diagnostics
        .iter()
        .any(|message| message == "cyclic GHX graph; conversion forbidden")
    {
        return Err("cyclic GHX graph".into());
    }
    let mut seen = BTreeSet::new();
    for wire in &archive.wires {
        if !wire.target_is_unambiguous {
            return Err(format!("ambiguous GHX target: {}", wire.target_port_guid));
        }
        if wire.source_order != 0 || !seen.insert(&wire.target_port_guid) {
            return Err(format!(
                "ordered fan-in requires native multi-input support: {}",
                wire.target_port_guid
            ));
        }
        if !matches!(
            wire.source_evidence,
            SourceEvidence::ArchivedPort | SourceEvidence::StandaloneSlider
        ) {
            return Err(format!("unverified GHX source: {}", wire.source_guid));
        }
    }

    project.validate()?;
    let mut candidate = project.clone();
    let mut occupied: BTreeSet<_> = candidate
        .wires
        .iter()
        .map(|wire| (wire.to, wire.input.clone()))
        .collect();
    let mut native_sources = BTreeMap::new();
    for wire in &archive.wires {
        let from = *sources
            .get(&wire.source_guid)
            .ok_or_else(|| format!("missing reviewed source binding: {}", wire.source_guid))?;
        if let Some(previous) = native_sources.insert(from, wire.source_guid.as_str())
            && previous != wire.source_guid
        {
            return Err("distinct GHX outputs cannot share one native endpoint".into());
        }
        let target = targets
            .get(&wire.target_port_guid)
            .ok_or_else(|| format!("missing reviewed target binding: {}", wire.target_port_guid))?;
        let node = candidate
            .project
            .graph
            .node(target.node)
            .ok_or("unknown native target")?;
        if node.baked.is_some() {
            return Err("cannot connect a baked native target".into());
        }
        let input = node.kind.canonical_input_key(&target.input).to_owned();
        if !occupied.insert((target.node, input.clone())) {
            return Err("native input already occupied or aliased by another GHX port".into());
        }
        candidate.wires.push(Wire {
            from,
            to: target.node,
            input,
        });
    }
    candidate.validate()?;
    Ok((archive, candidate))
}
