//! Native top-level .morph codec using the existing tagged v2 envelope.
//!
//! Unlike the staged adapter reader, this validates the authored ordered
//! connections directly. No adapter nodes or second editable graph are stored.
use super::graph::{ExtraOutputs, PortGraph, PortGraphParts};
use super::{BoundedBytes, FORMAT, PORT_SCHEMA_VERSION, PortProject};
use crate::model::{Graph, NodeId};
use crate::persistence::{self, MAX_PROJECT_BYTES, Project, SCHEMA_VERSION};
use serde::Deserialize;
use std::path::Path;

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

    /// Read v1 or the existing tagged v2 format; never rewrite the source.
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

    /// Serialize the existing v2 envelope with exact authored wire order.
    /// V2 has no declaration table for extra outputs. Reject even unwired
    /// extra declarations rather than silently discarding their IDs/types.
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        if self.graph.extra_outputs().values().any(|p| !p.is_empty()) {
            return Err("extra output declarations cannot be represented in tagged v2".into());
        }
        let tagged = PortProject {
            schema_version: PORT_SCHEMA_VERSION,
            format: FORMAT.into(),
            project: self.project_with_graph(self.graph.metadata().clone())?,
            wires: self.graph.wires().to_vec(),
        };
        let mut bytes = BoundedBytes(Vec::new());
        serde_json::to_writer(&mut bytes, &tagged).map_err(|e| e.to_string())?;
        Ok(bytes.0)
    }

    /// Explicit strict v1 conversion. Secondary outputs, ordered fan-in and
    /// extra declarations cannot be represented in v1, even if not previewed.
    pub fn to_legacy(&self) -> Result<Project, String> {
        let graph = self.graph.to_legacy().map_err(|e| e.to_string())?;
        self.project_with_graph(graph)
    }
}
