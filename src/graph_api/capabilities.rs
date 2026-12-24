//! Discovery and typed adapters over Graph API v1 and the experimental port project.
//! Never widens the untrusted graph allowlist or pretends a declared port is a
//! native v1 socket. Independent CAD object commands await the shared registry.
use crate::annotations;
use crate::data_tree::{MATCH_PARAM, PORT_PREFIX, WIRE_PREFIX};
use crate::model::{Graph, MAX_NODES, NodeId, NodeKind};
use crate::multi_port::{self, PRIMARY_PORT, PortId, PortProject, PortRef};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, BTreeSet};

pub const VERSION: u32 = 2;

fn input_unit(kind: NodeKind, input: &crate::model::InputSpec) -> Option<&'static str> {
    // Match the reviewed, Japanese-first help contract in #1324. An Any
    // port can hold numbers but does not have a single declared unit.
    if input.kind != crate::model::DataType::Number {
        return None;
    }
    let annotation = input
        .label
        .strip_suffix(')')
        .or_else(|| input.label.strip_suffix('）'))
        .and_then(|label| label.rsplit_once(['(', '（']))
        .map(|(_, unit)| unit);
    match annotation {
        Some("rad" | "ラジアン") => return Some("rad"),
        Some("deg" | "度") => return Some("deg"),
        Some("mm" | "ミリメートル") => return Some("mm"),
        _ => {}
    }
    match (kind, input.key) {
        (NodeKind::Point | NodeKind::Move, "x" | "y" | "z")
        | (NodeKind::Circle | NodeKind::Sphere | NodeKind::Cylinder | NodeKind::Cone, "radius")
        | (NodeKind::Box, "width" | "depth" | "height")
        | (NodeKind::Cylinder | NodeKind::Cone, "height") => Some("mm"),
        (
            NodeKind::Rotate | NodeKind::Twist | NodeKind::Revolve | NodeKind::RadialArray,
            "angle",
        )
        | (NodeKind::Sine | NodeKind::Wave, "phase")
        | (NodeKind::Radians, "x") => Some("deg"),
        (NodeKind::Degrees, "x") => Some("rad"),
        (NodeKind::Scale, "factor") | (NodeKind::ScaleXyz, "sx" | "sy" | "sz") => Some("1"),
        (NodeKind::Rotate, "axis") => Some("index"),
        (NodeKind::Circle, "segments") | (NodeKind::RadialArray, "count") => Some("count"),
        _ => None,
    }
}

fn number_schema(input: &crate::model::InputSpec) -> Option<Json> {
    input.default.map(|default| {
        json!({
            "type": if input.integer { "integer" } else { "number" },
            "minimum": input.min,
            "maximum": input.max,
            "default": default
        })
    })
}

/// Policy membership alone is not a guarantee that the default authored node
/// can be added: for example, a node may carry a nonempty default script.
fn default_add_supported(kind: NodeKind) -> bool {
    if !super::permitted(kind) {
        return false;
    }
    let mut graph = Graph::default();
    graph.add(kind, [0., 0.]).is_ok() && super::validate_safe(&graph).is_ok()
}

fn setting(kind: NodeKind, id: &str, scope: &str, choices: &[(u32, &str)]) -> Option<Json> {
    let accepted: Vec<_> = choices
        .iter()
        .filter(|(value, _)| {
            matches!(
                crate::data_tree_nodes::validate_parameter(kind, id, f64::from(*value)),
                Ok(true)
            )
        })
        .map(|(value, name)| json!({"value": value, "name": name}))
        .collect();
    if accepted.is_empty() {
        return None;
    }
    let values: Vec<_> = accepted
        .iter()
        .map(|choice| choice["value"].clone())
        .collect();
    Some(json!({
        "id": id,
        "scope": scope,
        "choices": accepted,
        "numeric_schema": {"type": "integer", "enum": values, "default": 0},
        "native_v1_set": super::permitted(kind)
    }))
}

fn settings(kind: NodeKind) -> Vec<Json> {
    let mut result = Vec::new();
    result.extend(setting(
        kind,
        MATCH_PARAM,
        "evaluation",
        &[(0, "longest"), (1, "shortest"), (2, "cross")],
    ));
    for input in kind.spec().inputs {
        result.extend(setting(
            kind,
            &format!("{PORT_PREFIX}{}", input.key),
            "evaluation",
            &[
                (0, "none"),
                (1, "flatten"),
                (2, "graft"),
                (3, "simplify"),
                (4, "reverse"),
                (5, "reparameterize"),
            ],
        ));
        result.extend(setting(
            kind,
            &format!("{WIRE_PREFIX}{}", input.key),
            "presentation",
            &[(0, "default"), (1, "faint"), (2, "hidden")],
        ));
    }
    result
}

// Describe the existing tagged graph adapters, not the staged native graph API.
fn output_description(kind: NodeKind, id: PortId) -> &'static str {
    if id == PRIMARY_PORT {
        return if kind == NodeKind::SetDispatch {
            "Legacy partition selected by the side input; not both lists."
        } else {
            "Original node result, with the existing declared type."
        };
    }
    if kind == NodeKind::SetDispatch {
        return match id {
            multi_port::DISPATCH_A_PORT => "Items selected by the true pattern.",
            multi_port::DISPATCH_B_PORT => "Items selected by the false pattern.",
            _ => "Unreviewed secondary output.",
        };
    }
    if kind == NodeKind::SurfaceDomain {
        // Port ids are per kind; id 1 here is the V domain, not an X projection.
        return match id {
            multi_port::SURFACE_DOMAIN_V_PORT => "V parameter domain of each surface.",
            _ => "Unreviewed secondary output.",
        };
    }
    match id {
        multi_port::X_PORT => "X component of each point or vector tuple.",
        multi_port::Y_PORT => "Y component of each point or vector tuple.",
        multi_port::Z_PORT => "Z component of each point or vector tuple.",
        _ => "Unreviewed secondary output.",
    }
}

fn grasshopper_outputs(kind: NodeKind, count: usize) -> Json {
    // Public GH1 signatures are reference metadata only, not runtime verification.
    let (reference, expected, difference) = match kind {
        NodeKind::Point => (
            "https://grasshopperdocs.com/components/grasshoppervector/constructPoint.html",
            json!([{"name": "Point", "id": "Pt", "type": "Point"}]),
            "NODES3D additionally exposes XYZ projections; GH1 separates point deconstruction.",
        ),
        NodeKind::ConstructVector => (
            "https://grasshopperdocs.com/components/grasshoppervector/vectorXYZ.html",
            json!([
                {"name": "Vector", "id": "V", "type": "Vector"},
                {"name": "Length", "id": "L", "type": "Number"}
            ]),
            "NODES3D uses Point tuples and XYZ projections; GH1 Length is not a declared port.",
        ),
        NodeKind::SetDispatch => (
            "https://grasshopperdocs.com/components/grasshoppersets/dispatch.html",
            json!([
                {"name": "List A", "id": "A", "type": "Generic Data"},
                {"name": "List B", "id": "B", "type": "Generic Data"}
            ]),
            "NODES3D keeps an extra side-selected primary; named A/B require the tagged graph.",
        ),
        _ => {
            return json!({
                "status": if count > 1 { "unreviewed_projection" } else { "not_reviewed" },
                "reference": null,
                "outputs": null,
                "difference": if count > 1 {
                    "XYZ tuple projections do not establish GH1 component output parity."
                } else {
                    "No component-level output comparison recorded."
                },
                "runtime_verified": false
            });
        }
    };
    json!({
        "status": "signature_differs",
        "reference": reference,
        "outputs": expected,
        "difference": difference,
        "runtime_verified": false
    })
}

/// Complete registry, including unavailable kinds. Discovery is not authorization.
pub fn catalog() -> Json {
    // Discover connection compatibility from the same type predicate as Graph::connect.
    // Include declared secondary types without implying they are native v1 sockets.
    let mut source_types = Vec::new();
    for kind in NodeKind::all() {
        for output in multi_port::declared_outputs(*kind) {
            if !source_types.contains(&output.kind) {
                source_types.push(output.kind);
            }
        }
    }
    let nodes: Vec<_> = NodeKind::all()
        .iter()
        .copied()
        .map(|kind| {
            let spec = kind.spec();
            let permitted = super::permitted(kind);
            let addable = default_add_supported(kind);
            let inputs: Vec<_> = spec
                .inputs
                .iter()
                .enumerate()
                .map(|(index, input)| {
                    let access = crate::node_access::for_input(kind, index);
                    let unit = input_unit(kind, input);
                    let accepted_source_types: Vec<_> = source_types
                        .iter()
                        .copied()
                        .filter(|source| input.kind.accepts(*source))
                        .collect();
                    json!({
                        "id": input.key,
                        "label": input.label,
                        "type": input.kind,
                        "type_label_ja": input.kind.label(),
                        "unit": unit,
                        "unit_status": if unit.is_some() { "reviewed" } else { "not_declared" },
                        "access": access.map_or("Unknown", |a| a.label()),
                        "access_description": access.map_or("", |a| a.description()),
                        "numeric_schema": number_schema(input),
                        "step": input.default.map(|_| input.step),
                        "accepted_source_types": accepted_source_types,
                        "native_v1_operations": {
                            "connect": permitted,
                            "disconnect": permitted,
                            "set": permitted && input.default.is_some(),
                            "reset": permitted && input.default.is_some()
                        },
                        "native_max_connections": 1,
                        "experimental_max_connections": 1
                    })
                })
                .collect();
            let outputs: Vec<_> = multi_port::declared_outputs(kind)
                .iter()
                .enumerate()
                .map(|(index, output)| {
                    let primary = output.id == PRIMARY_PORT;
                    let dispatch = kind == NodeKind::SetDispatch && !primary;
                    let unit = match kind {
                        NodeKind::Point
                        | NodeKind::Circle
                        | NodeKind::Box
                        | NodeKind::Sphere
                        | NodeKind::Cylinder
                        | NodeKind::Cone => Some("mm"),
                        NodeKind::Degrees if primary => Some("deg"),
                        NodeKind::Radians if primary => Some("rad"),
                        _ => None,
                    };
                    json!({
                        "id": output.id,
                        "label": output.label,
                        "index": index,
                        "type": output.kind,
                        "type_label_ja": output.kind.label(),
                        "description": output_description(kind, output.id),
                        "unit": unit,
                        "unit_status": if unit.is_some() { "reviewed" } else { "not_declared" },
                        "role": if primary {
                            "legacy_primary"
                        } else if dispatch {
                            "dispatch_partition"
                        } else if kind == NodeKind::SurfaceDomain {
                            "parameter_domain"
                        } else {
                            "coordinate_projection"
                        },
                        "native_v1": permitted && primary,
                        "experimental_declared": true,
                        "experimental_requires_validation": true,
                        "experimental_delivery": if primary { "primary" } else { "on_demand" },
                        "experimental_requires_unbaked_source": dispatch
                    })
                })
                .collect();
            json!({
                "kind": kind,
                "label": spec.label,
                "category": spec.category,
                "description": spec.description,
                "keywords": spec.keywords,
                "input_declaration": if kind == NodeKind::Cluster {
                    "definition_dependent_slots"
                } else {
                    "fixed_by_node_kind"
                },
                "evaluation_guaranteed": false,
                "library_alias": kind.is_library_alias(),
                "untrusted_graph_allowed": permitted,
                "unavailable_reason": if permitted { None } else { Some("graph_api_policy") },
                "native_v1_addable": addable,
                "native_v1_add_unavailable_reason": if addable {
                    None
                } else if permitted {
                    Some("default_node_rejected")
                } else {
                    Some("graph_api_policy")
                },
                "native_v1_operations": {
                    "add": addable,
                    "move": permitted,
                    "remove": permitted,
                    "group": permitted,
                    "ungroup": permitted
                },
                "settings": settings(kind),
                "default_branch_matching": if crate::node_access::uses_ordinal_matching(kind) {
                    "ordinal"
                } else {
                    "legacy_paths_unless_explicit"
                },
                "inputs": inputs,
                "output_count": outputs.len(),
                "dynamic_outputs": false,
                "output_declaration": "fixed_by_node_kind",
                "grasshopper_outputs": grasshopper_outputs(kind, outputs.len()),
                "outputs": outputs,
                "item_matching_configurable": crate::node_access::supports_item_matching(kind),
                "tree_matching_configurable": crate::data_tree_nodes::supports_matching(kind),
                "tree_transform_configurable": crate::data_tree_nodes::supports_transform(kind)
            })
        })
        .collect();
    json!({
        "capability_version": VERSION,
        "legacy_graph_api_version": super::API_VERSION,
        "port_schema_version": multi_port::PORT_SCHEMA_VERSION,
        "nodes": nodes,
        "operation_eligibility": "requires_runtime_validation_and_host_authorization",
        "limits": {
            "request_bytes": super::MAX_REQUEST_BYTES,
            "graph_and_group_edits_combined": super::MAX_EDITS,
            "port_edits": super::MAX_EDITS,
            "nodes": MAX_NODES,
            "group_name_bytes": annotations::MAX_GROUP_NAME_BYTES
        },
        "graph_modes": {
            "native_v1": {"primary_port_id": PRIMARY_PORT, "ordered_fan_in": false},
            "experimental_port_project": {"explicit_port_ref": true, "ordered_fan_in": false},
            "native_multi_port": {"available": false, "dependency_issue": 1042}
        },
        "cad": {
            "direct_object_registry": {"available": false, "dependency_issue": 1063},
            "commands": CadCommand::ALL.map(cad_command_metadata)
        },
        "schemas": schemas()
    })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphRequest {
    pub capability_version: u32,
    pub graph: super::Request,
    pub groups: Vec<GroupEdit>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum GroupEdit {
    Add { name: String, nodes: Vec<String> },
    Ungroup { nodes: Vec<String> },
}

fn parse<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
    if bytes.len() > super::MAX_REQUEST_BYTES {
        return Err("capability request exceeds 1 MiB".into());
    }
    serde_json::from_slice(bytes).map_err(|error| error.to_string())
}

fn check_version(version: u32) -> Result<(), String> {
    if version != VERSION {
        return Err("unsupported capability version".into());
    }
    Ok(())
}

pub fn parse_graph_request(bytes: &[u8]) -> Result<GraphRequest, String> {
    let request: GraphRequest = parse(bytes)?;
    check_graph_request(&request)?;
    Ok(request)
}

fn check_graph_request(request: &GraphRequest) -> Result<(), String> {
    check_version(request.capability_version)?;
    if request.graph.api_version != super::API_VERSION
        || request
            .graph
            .edits
            .len()
            .saturating_add(request.groups.len())
            > super::MAX_EDITS
    {
        return Err("unsupported graph API version or too many edits".into());
    }
    Ok(())
}

fn members(aliases: &BTreeMap<String, NodeId>, nodes: &[String]) -> Result<Vec<NodeId>, String> {
    if nodes.is_empty() || nodes.len() > MAX_NODES {
        return Err("invalid group member count".into());
    }
    let mut unique = BTreeSet::new();
    for name in nodes {
        let id = *aliases.get(name).ok_or("unknown group member")?;
        if !unique.insert(id) {
            return Err("duplicate group member".into());
        }
    }
    Ok(unique.into_iter().collect())
}

/// Apply the existing atomic v1 edit batch, then annotation edits against its
/// surviving aliases. The caller's graph is untouched on any failure.
pub fn apply_graph(
    graph: &mut Graph,
    request: &GraphRequest,
) -> Result<BTreeMap<String, NodeId>, String> {
    check_graph_request(request)?;
    let mut candidate = graph.clone();
    let aliases = super::apply(&mut candidate, &request.graph)?;
    for edit in &request.groups {
        match edit {
            GroupEdit::Add { name, nodes } => {
                if name.is_empty()
                    || name.len() > annotations::MAX_GROUP_NAME_BYTES
                    || name.contains('\0')
                {
                    return Err("invalid group name".into());
                }
                annotations::add_group(&mut candidate, &members(&aliases, nodes)?, name)?;
            }
            GroupEdit::Ungroup { nodes } => {
                if annotations::ungroup(&mut candidate, &members(&aliases, nodes)?) == 0 {
                    return Err("no group contains the selected members".into());
                }
            }
        }
    }
    super::validate_safe(&candidate)?;
    *graph = candidate;
    Ok(aliases)
}

/// JSON uses canonical decimal strings for native u64 IDs (no JS rounding).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Endpoint {
    pub node: String,
    pub port: PortId,
}

fn node_id(text: &str) -> Result<NodeId, String> {
    let id = text.parse::<NodeId>().map_err(|_| "invalid node ID")?;
    if id.to_string() != text {
        return Err("node ID must be canonical decimal".into());
    }
    Ok(id)
}

impl Endpoint {
    fn resolve(&self) -> Result<PortRef, String> {
        Ok(PortRef {
            node: node_id(&self.node)?,
            port: self.port,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortEdit {
    pub to: String,
    pub input: String,
    /// Explicit null means that the input must be unconnected.
    #[serde(deserialize_with = "required_endpoint")]
    pub expected: Option<Endpoint>,
    /// Explicit null disconnects; never silently maps an output to primary.
    #[serde(deserialize_with = "required_endpoint")]
    pub next: Option<Endpoint>,
}

fn required_endpoint<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Endpoint>, D::Error> {
    Option::<Endpoint>::deserialize(deserializer)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortRequest {
    pub capability_version: u32,
    pub edits: Vec<PortEdit>,
}

pub fn parse_port_request(bytes: &[u8]) -> Result<PortRequest, String> {
    let request: PortRequest = parse(bytes)?;
    check_port_request(&request)?;
    Ok(request)
}

fn check_port_request(request: &PortRequest) -> Result<(), String> {
    check_version(request.capability_version)?;
    if request.edits.len() > super::MAX_EDITS {
        return Err("too many port edits".into());
    }
    Ok(())
}

/// The tagged experimental document only. Uses its actual PortRef and
/// compare-and-replace API, not a second graph representation.
pub fn apply_port_wires(project: &mut PortProject, request: &PortRequest) -> Result<(), String> {
    check_port_request(request)?;
    project.validate_safe(&[])?;
    let mut candidate = project.clone();
    let mut touched = BTreeSet::new();
    for edit in &request.edits {
        let to = node_id(&edit.to)?;
        let kind = candidate
            .project
            .graph
            .node(to)
            .ok_or("unknown target node")?
            .kind;
        let input = kind.canonical_input_key(&edit.input);
        if !touched.insert((to, input.to_owned())) {
            return Err("duplicate input wire edit".into());
        }
        let expected = edit.expected.as_ref().map(Endpoint::resolve).transpose()?;
        let next = edit.next.as_ref().map(Endpoint::resolve).transpose()?;
        candidate.replace_input_wire(expected, next, to, input)?;
    }
    candidate.validate_safe(&[])?;
    *project = candidate;
    Ok(())
}

/// Currently only the existing local export command is dispatchable. Paths
/// are explicit CLI arguments, never supplied by untrusted JSON.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CadCommand {
    ExportStl,
}

impl CadCommand {
    pub const ALL: [Self; 1] = [Self::ExportStl];
}

// Enumerating the same enum as the request schema prevents advertising a
// staged GUI action as a callable CAD command. Keep the match exhaustive.
fn cad_command_metadata(command: CadCommand) -> Json {
    match command {
        CadCommand::ExportStl => json!({
            "id": command,
            "label_ja": "STLを書き出す",
            "existing_command": "nodes-cli export-stl",
            "available": true,
            "execution_scope": "explicit_local_cli_paths",
            "selection": "enabled_explicit_output_nodes",
            "output_unit": "mm",
            "request_schema": "cad",
            "cli_arguments": [
                {"id": "project", "type": "path", "required": true, "default": null},
                {"id": "request", "type": "path", "required": true, "default": null},
                {"id": "destination", "type": "path", "required": true, "default": null},
                {"id": "timeout_ms", "flag": "--timeout-ms", "type": "unsigned_integer",
                 "unit": "ms", "required": false, "default": null}
            ],
            "output": {"type": "file", "format": "binary_stl", "unit": "mm"},
            "constraints": {
                "requires_successful_evaluation": true,
                "requires_explicit_output_node": true,
                "all_output_nodes_must_be_enabled": true,
                "all_output_values_must_be_nonempty_meshes": true,
                "destination_extension": "stl_or_extensionless",
                "destination_must_differ_from_project_and_request": true,
                "accepts_paths_in_json": false,
                "printability_verified": false
            }
        }),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CadRequest {
    pub capability_version: u32,
    pub command: CadCommand,
}

pub fn parse_cad_request(bytes: &[u8]) -> Result<CadRequest, String> {
    let request: CadRequest = parse(bytes)?;
    check_version(request.capability_version)?;
    Ok(request)
}

fn object(properties: Json, required: &[&str]) -> Json {
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false
    })
}

fn operation(op: &str, mut properties: Json, fields: &[&str]) -> Json {
    properties["op"] = json!({"const": op});
    let mut required = vec!["op"];
    required.extend_from_slice(fields);
    object(properties, &required)
}

fn document_schema(mut root: Json) -> Json {
    root["$schema"] = json!("https://json-schema.org/draft/2020-12/schema");
    root
}

/// Structural JSON Schema, generated against the live registry. Contextual
/// type compatibility, aliases, cycles, byte limits, bounds and safety still
/// require the same runtime validation used by the editor/evaluator.
pub fn schemas() -> Json {
    let kinds: Vec<_> = NodeKind::all()
        .iter()
        .copied()
        .filter(|kind| default_add_supported(*kind))
        .collect();
    let string = json!({"type": "string"});
    let position = json!({
        "type": "array", "minItems": 2, "maxItems": 2,
        "items": {"type": "number", "minimum": -1_000_000, "maximum": 1_000_000}
    });
    let edits = [
        operation(
            "add",
            json!({
                "alias": {"type": "string", "pattern": "^[A-Za-z0-9_-]{1,64}$", "not": {"pattern": "^[0-9]+$"}},
                "kind": {"enum": kinds}, "position": position
            }),
            &["alias", "kind", "position"],
        ),
        operation(
            "connect",
            json!({"from": string, "to": string, "input": string}),
            &["from", "to", "input"],
        ),
        operation(
            "set",
            json!({"node": string, "input": string, "value": {"type": "number"}}),
            &["node", "input", "value"],
        ),
        operation(
            "disconnect",
            json!({"to": string, "input": string}),
            &["to", "input"],
        ),
        operation(
            "reset",
            json!({"node": string, "input": string}),
            &["node", "input"],
        ),
        operation(
            "move",
            json!({"node": string, "position": position}),
            &["node", "position"],
        ),
        operation("remove", json!({"node": string}), &["node"]),
    ];
    let group_nodes = json!({
        "type": "array", "minItems": 1, "maxItems": MAX_NODES,
        "uniqueItems": true, "items": string
    });
    let groups = [
        operation(
            "add",
            json!({
                "name": {"type": "string", "minLength": 1, "maxLength": annotations::MAX_GROUP_NAME_BYTES},
                "nodes": group_nodes
            }),
            &["name", "nodes"],
        ),
        operation("ungroup", json!({"nodes": group_nodes}), &["nodes"]),
    ];
    let legacy = object(
        json!({
            "api_version": {"const": super::API_VERSION},
            "edits": {"type": "array", "maxItems": super::MAX_EDITS, "items": {"oneOf": edits}}
        }),
        &["api_version", "edits"],
    );
    let graph = document_schema(object(
        json!({
            "capability_version": {"const": VERSION},
            "graph": legacy,
            "groups": {"type": "array", "maxItems": super::MAX_EDITS, "items": {"oneOf": groups}}
        }),
        &["capability_version", "graph", "groups"],
    ));
    let node = json!({"type": "string", "pattern": "^(0|[1-9][0-9]{0,19})$"});
    let endpoint = object(
        json!({
            "node": node,
            "port": {"type": "integer", "minimum": 0, "maximum": PortId::MAX}
        }),
        &["node", "port"],
    );
    let wire = object(
        json!({
            "to": node, "input": string,
            "expected": {"oneOf": [endpoint, {"type": "null"}]},
            "next": {"oneOf": [endpoint, {"type": "null"}]}
        }),
        &["to", "input", "expected", "next"],
    );
    let ports = document_schema(object(
        json!({
            "capability_version": {"const": VERSION},
            "edits": {"type": "array", "maxItems": super::MAX_EDITS, "items": wire}
        }),
        &["capability_version", "edits"],
    ));
    let cad = document_schema(object(
        json!({
            "capability_version": {"const": VERSION},
            "command": {"enum": CadCommand::ALL}
        }),
        &["capability_version", "command"],
    ));
    json!({"graph": graph, "ports": ports, "cad": cad})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::Project;

    #[test]
    fn catalog_covers_registry_and_preserves_policy_and_port_ids() {
        let catalog = catalog();
        let nodes = catalog["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), NodeKind::all().len());
        let mut kinds = BTreeSet::new();
        for (node, kind) in nodes.iter().zip(NodeKind::all()) {
            assert!(kinds.insert(node["kind"].as_str().unwrap()));
            assert_eq!(node["kind"], json!(kind));
            assert_eq!(
                node["untrusted_graph_allowed"],
                json!(super::super::permitted(*kind))
            );
            assert_eq!(
                node["inputs"].as_array().unwrap().len(),
                kind.spec().inputs.len()
            );
            let declared = multi_port::declared_outputs(*kind);
            let outputs = node["outputs"].as_array().unwrap();
            assert_eq!(outputs.len(), declared.len());
            assert_eq!(node["output_count"], json!(declared.len()));
            assert_eq!(node["dynamic_outputs"], false);
            let mut ids = BTreeSet::new();
            for (index, (port, actual)) in outputs.iter().zip(&declared).enumerate() {
                assert!(ids.insert(actual.id));
                assert_eq!(port["id"], json!(actual.id));
                assert_eq!(port["label"], actual.label);
                assert_eq!(port["type"], json!(actual.kind));
                assert_eq!(port["index"], json!(index));
                assert!(!port["description"].as_str().unwrap().is_empty());
                assert_eq!(
                    port["native_v1"],
                    super::super::permitted(*kind) && actual.id == PRIMARY_PORT
                );
                assert_eq!(port["unit_status"] == "reviewed", !port["unit"].is_null());
            }
            assert_eq!(outputs[0]["id"], json!(PRIMARY_PORT));
            if kind.spec().output == crate::model::DataType::Point {
                assert_eq!(outputs.len(), 4);
                for (index, label) in ["X", "Y", "Z"].into_iter().enumerate() {
                    let port = &outputs[index + 1];
                    assert_eq!(port["label"], label);
                    assert_eq!(port["type"], "Number");
                    assert_eq!(port["role"], "coordinate_projection");
                }
            } else if *kind == NodeKind::SetDispatch {
                assert_eq!(outputs.len(), 3);
                assert_eq!(outputs[1]["label"], "A");
                assert_eq!(outputs[2]["label"], "B");
            } else if *kind == NodeKind::SurfaceDomain {
                // main's separate GH2 U/V domain ports (d45ac356) landed after #2153 branched.
                assert_eq!(outputs.len(), 2);
                assert_eq!(outputs[0]["label"], "U Domain");
                assert_eq!(outputs[1]["label"], "V Domain");
                assert_eq!(outputs[1]["id"], json!(multi_port::SURFACE_DOMAIN_V_PORT));
                assert!(
                    !outputs[1]["description"]
                        .as_str()
                        .unwrap()
                        .contains("X component")
                );
                assert_eq!(outputs[1]["role"], "parameter_domain");
            } else {
                assert_eq!(outputs.len(), 1);
            }
        }
        let point = nodes.iter().find(|node| node["kind"] == "point").unwrap();
        assert_eq!(point["outputs"][1]["id"], json!(multi_port::X_PORT));
        assert_eq!(point["outputs"][1]["native_v1"], false);
        let number = nodes.iter().find(|node| node["kind"] == "number").unwrap();
        assert_eq!(number["inputs"][0]["numeric_schema"]["minimum"], -1e6);
        assert_eq!(number["inputs"][0]["numeric_schema"]["maximum"], 1e6);
        let input = &number["inputs"][0];
        let source_types = input["accepted_source_types"].as_array().unwrap();
        assert!(source_types.contains(&json!(crate::model::DataType::Number)));
        assert!(!source_types.contains(&json!(crate::model::DataType::Point)));
        assert_eq!(input["native_v1_operations"]["set"], true);
        assert_eq!(number["native_v1_operations"]["add"], true);
    }

    #[test]
    fn graph_batch_groups_and_rejects_out_of_range_without_mutation() {
        let mut graph = Graph::default();
        let request = parse_graph_request(
            br#"{
            "capability_version":2, "graph":{"api_version":1,"edits":[
                {"op":"add","kind":"number","alias":"a","position":[0,0]},
                {"op":"set","node":"a","input":"value","value":10}
            ]},"groups":[{"op":"add","name":"part","nodes":["a"]}]
        }"#,
        )
        .unwrap();
        let aliases = apply_graph(&mut graph, &request).unwrap();
        assert_eq!(graph.groups[0].nodes, vec![aliases["a"]]);
        assert_eq!(graph.node(aliases["a"]).unwrap().params["value"], 10.);
        let before = graph.clone();
        let invalid = json!({"capability_version":2,"graph":{"api_version":1,"edits":[
            {"op":"set","node":aliases["a"].to_string(),"input":"value","value":1000001}
        ]},"groups":[]});
        assert!(
            apply_graph(
                &mut graph,
                &parse_graph_request(&serde_json::to_vec(&invalid).unwrap()).unwrap()
            )
            .is_err()
        );
        assert_eq!(graph, before);
        let invalid_group = br#"{"capability_version":2,"graph":{"api_version":1,"edits":[
            {"op":"add","kind":"number","alias":"b","position":[0,0]}
        ]},"groups":[{"op":"add","name":"part","nodes":["missing"]}]}"#;
        assert!(apply_graph(&mut graph, &parse_graph_request(invalid_group).unwrap()).is_err());
        assert_eq!(graph, before);
    }

    #[test]
    fn explicit_secondary_port_and_unknown_port_are_not_primary() {
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        let number = graph.add(NodeKind::Number, [10., 0.]).unwrap();
        let mut project = PortProject::from_legacy(Project::new("test", graph)).unwrap();
        let request = json!({"capability_version":2,"edits":[{
            "to": number.to_string(), "input":"value", "expected":null,
            "next":{"node":point.to_string(),"port":multi_port::X_PORT}
        }]});
        apply_port_wires(
            &mut project,
            &parse_port_request(&serde_json::to_vec(&request).unwrap()).unwrap(),
        )
        .unwrap();
        assert_eq!(
            project.wires[0].from,
            PortRef {
                node: point,
                port: multi_port::X_PORT
            }
        );
        let before = project.clone();
        let mut bad = request.clone();
        bad["edits"][0]["expected"] = request["edits"][0]["next"].clone();
        bad["edits"][0]["next"]["port"] = json!(99);
        assert!(
            apply_port_wires(
                &mut project,
                &parse_port_request(&serde_json::to_vec(&bad).unwrap()).unwrap()
            )
            .is_err()
        );
        assert_eq!(project, before);
        assert!(
            apply_port_wires(
                &mut project,
                &parse_port_request(&serde_json::to_vec(&request).unwrap()).unwrap()
            )
            .is_err()
        );
        assert_eq!(project, before);
    }

    #[test]
    fn reserved_settings_match_graph_api_and_reject_invalid_values() {
        let catalog = catalog();
        let add = catalog["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|node| node["kind"] == "add")
            .unwrap();
        let settings = add["settings"].as_array().unwrap();
        let keys = [MATCH_PARAM, "__tree_port:a", "__wire:a"];
        for key in keys {
            let setting = settings.iter().find(|s| s["id"] == key).unwrap();
            let mut graph = Graph::default();
            let id = graph.add(NodeKind::Add, [0., 0.]).unwrap();
            for value in 0..=6 {
                let request = super::super::Request {
                    api_version: super::super::API_VERSION,
                    edits: vec![super::super::Edit::Set {
                        node: id.to_string(),
                        input: key.to_owned(),
                        value: f64::from(value),
                    }],
                };
                let before = graph.clone();
                let accepted = setting["numeric_schema"]["enum"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(value));
                assert_eq!(super::super::apply(&mut graph, &request).is_ok(), accepted);
                if accepted {
                    assert_eq!(graph.node(id).unwrap().params[key], f64::from(value));
                } else {
                    assert_eq!(graph, before);
                }
            }
        }
        assert!(settings.iter().all(|s| s["id"] != "__tree_port:missing"));
    }

    #[test]
    fn schema_matches_supported_commands_and_rejects_unknown_fields() {
        let schema = schemas();
        let allowed = schema["graph"]["properties"]["graph"]["properties"]["edits"]["items"]["oneOf"][0]["properties"]["kind"]["enum"].as_array().unwrap();
        for kind in NodeKind::all() {
            let mut graph = Graph::default();
            let add = super::super::Request {
                api_version: super::super::API_VERSION,
                edits: vec![super::super::Edit::Add {
                    alias: "node".to_owned(),
                    kind: *kind,
                    position: [0., 0.],
                }],
            };
            let result = super::super::apply(&mut graph, &add);
            assert_eq!(allowed.contains(&json!(kind)), result.is_ok(), "{kind:?}");
        }
        assert_eq!(
            schema["cad"]["properties"]["command"]["enum"],
            json!(["export_stl"])
        );
        assert_eq!(
            parse_cad_request(br#"{"capability_version":2,"command":"export_stl"}"#)
                .unwrap()
                .command,
            CadCommand::ExportStl
        );
        assert!(
            parse_cad_request(
                br#"{"capability_version":2,"command":"export_stl","path":"anything"}"#
            )
            .is_err()
        );
        assert!(parse_cad_request(br#"{"capability_version":2,"command":"unknown"}"#).is_err());
        assert!(parse_graph_request(br#"{"capability_version":2,"graph":{"api_version":1,"edits":[{"op":"connect","from":"a","to":"b","input":"value","port":1}]},"groups":[]}"#).is_err());
        assert!(parse_port_request(br#"{"capability_version":3,"edits":[]}"#).is_err());
        assert!(
            parse_port_request(
                br#"{"capability_version":2,"edits":[{"to":"1","input":"a","expected":null}]}"#
            )
            .is_err()
        );
    }
}
