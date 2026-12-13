//! A reviewed, wire-only bridge from archived GHX endpoints to native PortRef.
//! This module never guesses component semantics or silently rewrites a fan-in.
use super::{Report, SLIDER, inspect};
use crate::model::{Graph, NodeId};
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
    /// Parameter class ID from ParameterData; never a wire endpoint ID.
    pub source_parameter_type_guid: Option<String>,
    pub source_evidence: SourceEvidence,
    pub target_object_guid: String,
    pub target_port_guid: String,
    pub target_port_index: Option<usize>,
    pub target_parameter_type_guid: Option<String>,
    /// Direct sources on an indexed component are ambiguous, not standalone parameters.
    pub target_is_unambiguous: bool,
    pub source_order: usize,
}

/// The original inspection remains authoritative for all non-wire information,
/// including unknown objects, raw parameters, tree modifiers and source XML.
#[derive(Debug, Serialize)]
pub struct EndpointArchive {
    pub inspection: Report,
    /// Modern parameter class IDs keyed by actual port instance GUID, including
    /// unconnected ports. Multiple instances may have the same class ID.
    pub parameter_type_guids: BTreeMap<String, String>,
    pub wires: Vec<EndpointWire>,
}

fn has_component_layout(object: &super::Object) -> Result<bool, String> {
    Ok(object.details.chunk("Container")?.is_some_and(|c| {
        c.chunks()
            .any(|e| matches!(e.name(), "ParameterData" | "param_input" | "param_output"))
    }))
}

/// Keep modern InputId/OutputId class IDs separate from InstanceGuid.
fn parameter_type_guids(inspection: &Report) -> Result<BTreeMap<String, String>, String> {
    let mut types = BTreeMap::new();
    for object in &inspection.objects {
        let Some(container) = object.details.chunk("Container")? else {
            continue;
        };
        let Some(data) = container.chunk("ParameterData")? else {
            continue;
        };
        for (field, ports) in [("InputId", &object.inputs), ("OutputId", &object.outputs)] {
            for item in data.items().filter(|item| item.name() == field) {
                let index = item.index()?;
                let port = ports
                    .get(index)
                    .filter(|port| port.index == Some(index))
                    .ok_or_else(|| format!("{field} refers to a missing GHX port"))?;
                if !item.children.is_empty() {
                    return Err(format!("invalid GHX {field}"));
                }
                let type_guid = super::guid(&item.text)?;
                if types
                    .insert(port.instance_guid.clone(), type_guid)
                    .is_some()
                {
                    return Err(format!("duplicate GHX {field} index"));
                }
            }
        }
    }
    Ok(types)
}

/// Read-only endpoint inventory. A fabricated or unverified implicit output
/// in the older inspector is not evidence for a native connection.
pub fn inspect_endpoints(bytes: &[u8]) -> Result<EndpointArchive, String> {
    let inspection = inspect(bytes)?;
    let parameter_type_guids = parameter_type_guids(&inspection)?;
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
        let target_is_unambiguous = input.index.is_some() || !has_component_layout(target)?;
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
                            && !has_component_layout(object)? =>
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
            source_parameter_type_guid: if evidence == SourceEvidence::ArchivedPort {
                parameter_type_guids.get(&connection.source_guid).cloned()
            } else {
                None
            },
            source_evidence: evidence,
            target_object_guid: target.instance_guid.clone(),
            target_port_guid: input.instance_guid.clone(),
            target_port_index: input.index,
            target_parameter_type_guid: parameter_type_guids.get(&input.instance_guid).cloned(),
            target_is_unambiguous,
            source_order: connection.source_order,
        });
    }
    Ok(EndpointArchive {
        inspection,
        parameter_type_guids,
        wires,
    })
}

#[derive(Clone, Debug)]
pub struct TargetBinding {
    pub node: NodeId,
    pub input: String,
}

fn validate_archive(archive: &EndpointArchive, allow_fan_in: bool) -> Result<(), String> {
    if archive
        .inspection
        .diagnostics
        .iter()
        .any(|message| message == "cyclic GHX graph; conversion forbidden")
    {
        return Err("cyclic GHX graph".into());
    }
    let mut next_slots = BTreeMap::new();
    for wire in &archive.wires {
        if !wire.target_is_unambiguous {
            return Err(format!("ambiguous GHX target: {}", wire.target_port_guid));
        }
        let slot = next_slots.entry(&wire.target_port_guid).or_insert(0);
        if !allow_fan_in && *slot != 0 {
            return Err(format!(
                "ordered fan-in requires native multi-input support: {}",
                wire.target_port_guid
            ));
        }
        if wire.source_order != *slot {
            return Err("noncontiguous GHX source slots".into());
        }
        *slot += 1;
        if !matches!(
            wire.source_evidence,
            SourceEvidence::ArchivedPort | SourceEvidence::StandaloneSlider
        ) {
            return Err(format!("unverified GHX source: {}", wire.source_guid));
        }
    }
    Ok(())
}

fn map_reviewed_wires(
    archive: &EndpointArchive,
    graph: &Graph,
    sources: &BTreeMap<String, PortRef>,
    targets: &BTreeMap<String, TargetBinding>,
) -> Result<Vec<Wire>, String> {
    let mut wires = Vec::with_capacity(archive.wires.len());
    let mut native_sources = BTreeMap::new();
    let mut native_targets = BTreeMap::new();
    let mut seen_routes = BTreeSet::new();
    for wire in &archive.wires {
        let from = *sources
            .get(&wire.source_guid)
            .ok_or_else(|| format!("missing reviewed source binding: {}", wire.source_guid))?;
        if graph.node(from.node).is_none() {
            return Err("unknown native source node".into());
        }
        if let Some(previous) = native_sources.insert(from, wire.source_guid.as_str())
            && previous != wire.source_guid
        {
            return Err("distinct GHX outputs cannot share one native endpoint".into());
        }
        let target = targets
            .get(&wire.target_port_guid)
            .ok_or_else(|| format!("missing reviewed target binding: {}", wire.target_port_guid))?;
        let node = graph.node(target.node).ok_or("unknown native target")?;
        if node.baked.is_some() {
            return Err("cannot connect a baked native target".into());
        }
        let input = node.kind.canonical_input_key(&target.input);
        if !node.kind.spec().inputs.iter().any(|spec| spec.key == input) {
            return Err("unknown native input".into());
        }
        if let Some(previous) =
            native_targets.insert((target.node, input), wire.target_port_guid.as_str())
            && previous != wire.target_port_guid
        {
            return Err("native input aliased by another GHX port".into());
        }
        if !seen_routes.insert((from, target.node, input)) {
            return Err("duplicate native route for one GHX input".into());
        }
        wires.push(Wire {
            from,
            to: target.node,
            input: input.to_owned(),
        });
    }
    Ok(wires)
}

/// Produce ordered, explicitly reviewed native wires without changing a graph.
/// This is a handoff to the native ordered graph model (#1042), not an
/// executable graph. The consumer must atomically validate the complete
/// candidate (including output declarations, types, existing routes and cycles)
/// using the graph model before publishing or evaluating it. No port is
/// selected by name or primary fallback, and no input is overwritten here.
pub fn plan_reviewed_wires(
    bytes: &[u8],
    graph: &Graph,
    sources: &BTreeMap<String, PortRef>,
    targets: &BTreeMap<String, TargetBinding>,
) -> Result<(EndpointArchive, Vec<Wire>), String> {
    let archive = inspect_endpoints(bytes)?;
    validate_archive(&archive, true)?;
    let wires = map_reviewed_wires(&archive, graph, sources, targets)?;
    Ok((archive, wires))
}

/// Apply reviewed bindings to the current single-source tagged project.
/// The caller is responsible for component semantics, defaults and modifiers;
/// this is not an automatic GHX converter. Unknown objects remain inert in
/// the archive. Fan-in remains available to the native model through the
/// separate planning API; this older project contract must refuse it.
/// Neither the input archive nor the supplied project is modified.
pub fn bind_reviewed_wires(
    bytes: &[u8],
    project: &PortProject,
    sources: &BTreeMap<String, PortRef>,
    targets: &BTreeMap<String, TargetBinding>,
) -> Result<(EndpointArchive, PortProject), String> {
    let archive = inspect_endpoints(bytes)?;
    validate_archive(&archive, false)?;
    project.validate()?;
    let wires = map_reviewed_wires(&archive, &project.project.graph, sources, targets)?;
    let mut occupied: BTreeSet<_> = project
        .wires
        .iter()
        .map(|wire| (wire.to, wire.input.as_str()))
        .collect();
    for wire in &wires {
        if !occupied.insert((wire.to, wire.input.as_str())) {
            return Err("native input already occupied".into());
        }
    }
    let mut candidate = project.clone();
    candidate.wires.extend(wires);
    candidate.validate()?;
    // Lowering ignores the side input for Dispatch A/B. A reviewed route
    // can still close a native cycle through existing wires in the project.
    project.reject_new_node_cycle(&candidate)?;
    Ok((archive, candidate))
}
