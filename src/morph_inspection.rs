//! Read-only inspection of rejected .morph documents.
//!
//! The existing strict PortProject decoder is the only authority for editable
//! data. JSON inspection after rejection supplies hints, never a fallback
//! graph, and never rewrites the original bytes (including unknown fields).
use crate::model::{NodeId, NodeKind};
use crate::multi_port::{PORT_SCHEMA_VERSION, PortId, PortProject, declared_outputs};
use crate::persistence::{MAX_PROJECT_BYTES, SCHEMA_VERSION, read_project_bytes};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Bound the diagnostic list independently of the file size.
pub const MAX_DIAGNOSTICS: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagnosticKind {
    UnsupportedFormat,
    UnknownNodeKind,
    DuplicateNodeId,
    UnknownSourceNode,
    UnknownTargetNode,
    UnknownOutputPort,
    UnknownInputPort,
    DuplicateWire,
    OrderedFanInUnsupported,
    IncompatibleTypes,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// JSON pointer-like location (indices, not display names).
    pub location: String,
    pub kind: DiagnosticKind,
    pub detail: String,
}

#[derive(Default, Debug)]
struct Hints {
    items: Vec<Diagnostic>,
    truncated: bool,
}

impl Hints {
    fn add(&mut self, kind: DiagnosticKind, location: String, detail: String) {
        if self.items.len() < MAX_DIAGNOSTICS {
            self.items.push(Diagnostic {
                location,
                kind,
                detail,
            });
        } else {
            self.truncated = true;
        }
    }
}

/// A bounded, read-only inspection. Even a rejected but syntactically valid
/// file can retain its original bytes for explicit recovery by a caller.
/// No method saves, executes, repairs or substitutes a node automatically.
#[derive(Debug)]
pub struct MorphInspection {
    original: Vec<u8>,
    document: Result<PortProject, String>,
    hints: Hints,
}

impl MorphInspection {
    pub fn open(path: &Path) -> Result<Self, String> {
        Self::inspect(read_project_bytes(path)?)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_PROJECT_BYTES {
            return Err("project file exceeds the project byte limit".into());
        }
        Self::inspect(bytes.to_vec())
    }

    fn inspect(original: Vec<u8>) -> Result<Self, String> {
        let document = PortProject::decode(&original);
        let mut hints = Hints::default();
        if document.is_err() {
            // Value can collapse duplicate object keys. It is only used for
            // advisory hints AFTER strict rejection; it never produces an
            // editable document or replaces the original byte sequence.
            // Syntactically corrupt JSON is refused even by this inspector.
            let value: Value = serde_json::from_slice(&original)
                .map_err(|e| format!("invalid project JSON: {e}"))?;
            inspect_rejected(&value, &mut hints);
        }
        Ok(Self {
            original,
            document,
            hints,
        })
    }

    pub fn source_bytes(&self) -> &[u8] {
        &self.original
    }

    /// The error is the canonical decoder's rejection, not an advisory hint.
    pub fn document(&self) -> Result<&PortProject, &str> {
        self.document.as_ref().map_err(String::as_str)
    }

    pub fn into_document(self) -> Result<PortProject, String> {
        self.document
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.hints.items
    }

    pub fn diagnostics_truncated(&self) -> bool {
        self.hints.truncated
    }
}

type NodeIndex = BTreeMap<NodeId, Option<NodeKind>>;

fn excerpt(value: &str) -> String {
    value.chars().take(96).collect()
}

fn inspect_rejected(root: &Value, hints: &mut Hints) {
    match (
        root.get("schema_version").and_then(Value::as_u64),
        root.get("format"),
    ) {
        (Some(version), None) if version == u64::from(SCHEMA_VERSION) => {
            inspect_graph(&root["graph"], "/graph", 0, true, hints);
        }
        (Some(version), Some(format))
            if version == u64::from(PORT_SCHEMA_VERSION)
                && format.as_str() == Some("nodes-port-graph") =>
        {
            let index = inspect_graph(&root["project"]["graph"], "/project/graph", 0, false, hints);
            if let Some(wires) = root.get("wires").and_then(Value::as_array) {
                inspect_wires(wires, &index, hints);
            }
        }
        _ => hints.add(
            DiagnosticKind::UnsupportedFormat,
            "/schema_version".into(),
            "Unsupported or unrecognized project envelope; retain the original file.".into(),
        ),
    }
}

fn inspect_graph(
    graph: &Value,
    path: &str,
    depth: usize,
    legacy: bool,
    hints: &mut Hints,
) -> NodeIndex {
    let mut index = NodeIndex::new();
    if depth > crate::cluster::MAX_CLUSTER_DEPTH {
        return index;
    }
    if let Some(nodes) = graph.get("nodes").and_then(Value::as_array) {
        for (i, node) in nodes.iter().enumerate() {
            let Some(id) = node.get("id").and_then(Value::as_u64) else {
                continue;
            };
            let kind = node.get("kind").and_then(Value::as_str).and_then(|name| {
                let decoded = serde_json::from_value::<NodeKind>(Value::String(name.into()));
                if decoded.is_err() {
                    hints.add(
                        DiagnosticKind::UnknownNodeKind,
                        format!("{path}/nodes/{i}/kind"),
                        format!("node {id}: unknown kind {:?}", excerpt(name)),
                    );
                }
                decoded.ok()
            });
            if index.insert(id, kind).is_some() {
                hints.add(
                    DiagnosticKind::DuplicateNodeId,
                    format!("{path}/nodes/{i}/id"),
                    format!("duplicate node ID {id}"),
                );
            }
        }
        if legacy {
            for (i, node) in nodes.iter().enumerate() {
                let Some(id) = node.get("id").and_then(Value::as_u64) else {
                    continue;
                };
                let Some(inputs) = node.get("inputs").and_then(Value::as_object) else {
                    continue;
                };
                for (key, value) in inputs {
                    let location = format!("{path}/nodes/{i}/inputs");
                    if let Some(source) = value.as_u64()
                        && !index.contains_key(&source)
                    {
                        hints.add(
                            DiagnosticKind::UnknownSourceNode,
                            location.clone(),
                            format!(
                                "node {id}: input {:?} refers to missing node {source}",
                                excerpt(key)
                            ),
                        );
                    }
                    if let Some(kind) = index.get(&id).copied().flatten()
                        && !kind
                            .spec()
                            .inputs
                            .iter()
                            .any(|port| port.key == kind.canonical_input_key(key))
                    {
                        hints.add(
                            DiagnosticKind::UnknownInputPort,
                            location,
                            format!("node {id}: unknown input {:?}", excerpt(key)),
                        );
                    }
                }
            }
        }
    }
    if let Some(clusters) = graph.get("clusters").and_then(Value::as_array) {
        for (i, definition) in clusters.iter().enumerate() {
            inspect_graph(
                &definition["graph"],
                &format!("{path}/clusters/{i}/graph"),
                depth + 1,
                true,
                hints,
            );
        }
    }
    index
}

fn inspect_wires(wires: &[Value], index: &NodeIndex, hints: &mut Hints) {
    let mut inputs = BTreeSet::new();
    let mut routes = BTreeSet::new();
    for (i, wire) in wires.iter().enumerate() {
        let location = format!("/wires/{i}");
        let (Some(source), Some(port), Some(target), Some(key)) = (
            wire["from"]["node"].as_u64(),
            wire["from"]["port"]
                .as_u64()
                .and_then(|p| PortId::try_from(p).ok()),
            wire["to"].as_u64(),
            wire["input"].as_str(),
        ) else {
            continue;
        };
        let output_type = match index.get(&source) {
            None => {
                hints.add(
                    DiagnosticKind::UnknownSourceNode,
                    format!("{location}/from/node"),
                    format!("missing source node {source}"),
                );
                None
            }
            Some(None) => None,
            Some(Some(kind)) => {
                let output = declared_outputs(*kind).into_iter().find(|p| p.id == port);
                if output.is_none() {
                    hints.add(
                        DiagnosticKind::UnknownOutputPort,
                        format!("{location}/from/port"),
                        format!("node {source}: unknown output ID {port}"),
                    );
                }
                output.map(|p| p.kind)
            }
        };
        let input_type = match index.get(&target) {
            None => {
                hints.add(
                    DiagnosticKind::UnknownTargetNode,
                    format!("{location}/to"),
                    format!("missing target node {target}"),
                );
                None
            }
            Some(None) => None,
            Some(Some(kind)) => {
                let input = kind.spec().inputs.iter().find(|p| p.key == key);
                if input.is_none() {
                    hints.add(
                        DiagnosticKind::UnknownInputPort,
                        format!("{location}/input"),
                        format!("node {target}: unknown input {:?}", excerpt(key)),
                    );
                }
                input.map(|p| p.kind)
            }
        };
        if let (Some(input), Some(output)) = (input_type, output_type)
            && !input.accepts(output)
        {
            hints.add(
                DiagnosticKind::IncompatibleTypes,
                location.clone(),
                format!("incompatible output {output:?} and input {input:?}"),
            );
        }
        let new_input = inputs.insert((target, key));
        if !routes.insert((target, key, source, port)) {
            hints.add(
                DiagnosticKind::DuplicateWire,
                location,
                "identical endpoint route appears more than once".into(),
            );
        } else if !new_input {
            hints.add(
                DiagnosticKind::OrderedFanInUnsupported,
                location,
                "multiple ordered sources require the native port graph; do not flatten".into(),
            );
        }
    }
}
