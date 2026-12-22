//! Native top-level .morph codec preserving tagged V2 and explicit V3 copies.
//!
//! Unlike the staged adapter reader, this validates the authored ordered
//! connections directly. No adapter nodes or second editable graph are stored.
use super::graph::{ExtraOutputs, MAX_EXTRA_OUTPUTS, PortGraph, PortGraphParts};
use super::{BoundedBytes, FORMAT, PORT_SCHEMA_VERSION, PortProject, Wire, list_item};
use crate::model::{Graph, NodeId};
use crate::persistence::{self, MAX_PROJECT_BYTES, Project, SCHEMA_VERSION};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub(crate) const NATIVE_SCHEMA_VERSION: u32 = 3;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListItemOffsets {
    node: NodeId,
    before: usize,
    after: usize,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NativeV3 {
    schema_version: u32,
    format: String,
    project: Project,
    wires: Vec<Wire>,
    list_item_offsets: Vec<ListItemOffsets>,
}

/// The native graph is the sole authority for node metadata and live wires.
/// A temporary legacy Project is used only for metadata validation/encoding.
#[derive(Clone, Debug, PartialEq)]
pub struct NativePortProject {
    pub name: String,
    pub graph: PortGraph,
    pub pan: [f32; 2],
    pub zoom: f32,
    pub controls: Vec<NodeId>,
    /// Independent document-local CAD objects, carried unchanged.
    pub cad_scene: crate::cad_scene::CadScene,
}

impl NativePortProject {
    /// Migrate a validated v1 project without changing any authored node IDs.
    pub fn from_legacy(mut project: Project) -> Result<Self, String> {
        project.validate()?;
        let graph = PortGraph::from_legacy(std::mem::take(&mut project.graph))
            .map_err(|e| e.to_string())?;
        Ok(Self::from_metadata(project, graph))
    }

    fn from_metadata(project: Project, graph: PortGraph) -> Self {
        Self {
            name: project.name,
            graph,
            pan: project.pan,
            zoom: project.zoom,
            controls: project.controls,
            cad_scene: project.cad_scene,
        }
    }

    fn project_with_graph(&self, graph: Graph) -> Result<Project, String> {
        let project = Project {
            schema_version: SCHEMA_VERSION,
            name: self.name.clone(),
            graph,
            pan: self.pan,
            zoom: self.zoom,
            controls: self.controls.clone(),
            cad_scene: self.cad_scene.clone(),
        };
        project.validate()?;
        Ok(project)
    }

    /// Read historical V1 and tagged V2/V3; never rewrite the source.
    /// Unknown structure/ports are rejected, not silently projected away.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_PROJECT_BYTES {
            return Err("port graph file exceeds the project byte limit".into());
        }
        persistence::unique_json::validate(bytes)?;
        #[derive(Deserialize)]
        struct Header {
            schema_version: u32,
            format: Option<String>,
        }
        let header: Header = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if header.schema_version == SCHEMA_VERSION && header.format.is_none() {
            return Self::from_legacy(persistence::decode_project(bytes)?);
        }
        if header.schema_version == NATIVE_SCHEMA_VERSION
            && header.format.as_deref() == Some(FORMAT)
        {
            let NativeV3 {
                mut project,
                wires,
                list_item_offsets,
                ..
            } = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
            project.validate()?;
            if list_item_offsets.is_empty() || list_item_offsets.len() > project.graph.nodes.len() {
                return Err("invalid List Item output declaration count".into());
            }
            let mut extra_outputs = ExtraOutputs::new();
            let mut output_count = 0usize;
            for entry in list_item_offsets {
                if entry.before > list_item::MAX_OFFSET || entry.after > list_item::MAX_OFFSET {
                    return Err("List Item の追加出力数が上限を超えました。".into());
                }
                let count = entry.before + entry.after;
                if count == 0 || extra_outputs.contains_key(&entry.node) {
                    return Err("empty or duplicate List Item output declaration".into());
                }
                output_count += count;
                if output_count > MAX_EXTRA_OUTPUTS {
                    return Err("extra output declarations exceed the graph limit".into());
                }
                extra_outputs.insert(
                    entry.node,
                    list_item::extra_layout(entry.before, entry.after)?,
                );
            }
            let graph = PortGraph::from_parts(PortGraphParts {
                metadata: std::mem::take(&mut project.graph),
                wires,
                extra_outputs,
            })
            .map_err(|e| e.to_string())?;
            for &node in graph.extra_outputs().keys() {
                list_item::layout(&graph, node)?;
            }
            return Ok(Self::from_metadata(project, graph));
        }
        if header.schema_version != PORT_SCHEMA_VERSION || header.format.as_deref() != Some(FORMAT)
        {
            return Err("unsupported port graph format or version".into());
        }
        // Deserialize exactly the existing disk envelope, not PortProject::decode:
        // the latter validates by lowering to a one-source-per-input graph.
        let PortProject {
            mut project, wires, ..
        } = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        project.validate()?;
        let graph = PortGraph::from_parts(PortGraphParts {
            metadata: std::mem::take(&mut project.graph),
            wires,
            extra_outputs: ExtraOutputs::new(),
        })
        .map_err(|e| e.to_string())?;
        Ok(Self::from_metadata(project, graph))
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        Self::decode(&persistence::read_project_bytes(path)?)
    }

    /// Keep the historical v2 bytes when no extra outputs are present.
    /// V3 stores the signed-offset counts; IDs, types and labels are derived.
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let project = self.project_with_graph(self.graph.metadata().clone())?;
        let wires = self.graph.wires().to_vec();
        let mut bytes = BoundedBytes(Vec::new());
        let mut list_item_offsets = Vec::new();
        for (&node, ports) in self.graph.extra_outputs() {
            if ports.is_empty() {
                continue;
            }
            list_item::layout(&self.graph, node)?;
            let (mut before, mut after) = (0, 0);
            for port in ports {
                let offset = list_item::offset_for(port.id).ok_or("invalid List Item output ID")?;
                if offset < 0 {
                    before = before.max(offset.unsigned_abs() as usize);
                } else {
                    after = after.max(offset as usize);
                }
            }
            list_item_offsets.push(ListItemOffsets {
                node,
                before,
                after,
            });
        }
        if list_item_offsets.is_empty() {
            let tagged = PortProject {
                schema_version: PORT_SCHEMA_VERSION,
                format: FORMAT.into(),
                project,
                wires,
            };
            serde_json::to_writer(&mut bytes, &tagged).map_err(|e| e.to_string())?;
        } else {
            let tagged = NativeV3 {
                schema_version: NATIVE_SCHEMA_VERSION,
                format: FORMAT.into(),
                project,
                wires,
                list_item_offsets,
            };
            serde_json::to_writer(&mut bytes, &tagged).map_err(|e| e.to_string())?;
        }
        Ok(bytes.0)
    }

    /// Explicit strict v1 conversion. Secondary outputs, ordered fan-in and
    /// extra declarations cannot be represented in v1, even if not previewed.
    pub fn to_legacy(&self) -> Result<Project, String> {
        let graph = self.graph.to_legacy().map_err(|e| e.to_string())?;
        self.project_with_graph(graph)
    }
}
