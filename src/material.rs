//! Renderer-independent appearance data and shared material assignments.
//!
//! RGB factors are encoded sRGB, matching visual_color. Scalar factors and
//! normal maps are linear data. Opacity (coverage) is independent of optical
//! transmission. No renderer, file loader or graph persistence is invoked.
use crate::model::{Graph, MAX_NODES, NodeId};
use crate::visual_color::srgb_to_linear;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

pub const MAX_MATERIALS: usize = 4096;
pub const MAX_MATERIAL_NAME_BYTES: usize = 256;
pub const MAX_TEXTURE_REFERENCE_BYTES: usize = 1024;
pub const MAX_UV_SET: u8 = 7;
pub const MAX_EMISSION_STRENGTH: f64 = 1.0e6;
pub const MAX_NORMAL_SCALE: f64 = 8.0;
pub const MAX_IOR: f64 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MaterialId(u64);

impl MaterialId {
    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MaterialError {
    InvalidName,
    InvalidParameter(&'static str),
    InvalidTextureReference(TextureSlot),
    InvalidTextureChannel(TextureSlot),
    InvalidUvSet(TextureSlot),
    UnknownMaterial(MaterialId),
    MaterialInUse(MaterialId),
    UnknownNode(NodeId),
    MaterialLimit,
    BindingLimit,
    IdExhausted,
}

impl fmt::Display for MaterialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName => write!(f, "Invalid material name"),
            Self::InvalidParameter(field) => write!(f, "Invalid material parameter: {field}"),
            Self::InvalidTextureReference(slot) => write!(f, "Invalid texture reference: {slot:?}"),
            Self::InvalidTextureChannel(slot) => write!(f, "Invalid texture channel: {slot:?}"),
            Self::InvalidUvSet(slot) => write!(f, "Invalid texture UV set: {slot:?}"),
            Self::UnknownMaterial(id) => write!(f, "Unknown material: {}", id.get()),
            Self::MaterialInUse(id) => write!(f, "Material is still assigned: {}", id.get()),
            Self::UnknownNode(id) => write!(f, "Unknown graph node: {id}"),
            Self::MaterialLimit => write!(f, "Material count limit exceeded"),
            Self::BindingLimit => write!(f, "Material binding count limit exceeded"),
            Self::IdExhausted => write!(f, "Material IDs exhausted"),
        }
    }
}

impl std::error::Error for MaterialError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextureSlot {
    BaseColor,
    Roughness,
    Metallic,
    Opacity,
    Transmission,
    Normal,
    Emission,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureColorSpace {
    Srgb,
    LinearData,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextureChannel {
    R,
    G,
    B,
    A,
    Rgb,
}

impl TextureSlot {
    pub const fn color_space(self) -> TextureColorSpace {
        match self {
            Self::BaseColor | Self::Emission => TextureColorSpace::Srgb,
            Self::Roughness
            | Self::Metallic
            | Self::Opacity
            | Self::Transmission
            | Self::Normal => TextureColorSpace::LinearData,
        }
    }

    pub const fn accepts_channel(self, channel: TextureChannel) -> bool {
        match self {
            Self::BaseColor | Self::Emission | Self::Normal => {
                matches!(channel, TextureChannel::Rgb)
            }
            Self::Roughness | Self::Metallic | Self::Opacity | Self::Transmission => {
                !matches!(channel, TextureChannel::Rgb)
            }
        }
    }
}

/// A logical, project-relative asset reference. Forward-slash separated, not
/// resolved or opened here. No absolute paths, URL schemes or parent traversal.
/// A future loader must still enforce sandboxing (including symlinks), existence,
/// image dimensions, decoding limits and actual UV availability.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextureReference {
    pub asset: String,
    pub uv_set: u8,
    pub channel: TextureChannel,
}

impl TextureReference {
    pub fn validate(&self, slot: TextureSlot) -> Result<(), MaterialError> {
        if self.asset.is_empty()
            || self.asset.len() > MAX_TEXTURE_REFERENCE_BYTES
            || self.asset.chars().any(|c| {
                c.is_control() || matches!(c, '\\' | ':' | '?' | '#' | '<' | '>' | '|' | '*' | '"')
            })
            || self.asset.split('/').any(|part| {
                part.is_empty()
                    || part == "."
                    || part == ".."
                    || part.trim() != part
                    || part.ends_with('.')
            })
        {
            return Err(MaterialError::InvalidTextureReference(slot));
        }
        if self.uv_set > MAX_UV_SET {
            return Err(MaterialError::InvalidUvSet(slot));
        }
        if !slot.accepts_channel(self.channel) {
            return Err(MaterialError::InvalidTextureChannel(slot));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NormalMapY {
    Positive,
    Negative,
}

/// Editable DTO. Validate before inserting or replacing a library entry.
/// Roughness, metallic, opacity and transmission are in [0, 1]. The IOR
/// interval [1, 4] is a deliberate data-model limit, not a universal optics law.
/// Emission strength is a relative linear multiplier, not a photometric unit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialParameters {
    pub base_color: [f64; 3],
    pub roughness: f64,
    pub metallic: f64,
    pub opacity: f64,
    pub transmission: f64,
    pub ior: f64,
    pub normal_scale: f64,
    pub normal_map_y: NormalMapY,
    pub emission_color: [f64; 3],
    pub emission_strength: f64,
}

impl Default for MaterialParameters {
    fn default() -> Self {
        Self {
            base_color: [0.8; 3],
            roughness: 0.5,
            metallic: 0.0,
            opacity: 1.0,
            transmission: 0.0,
            ior: 1.5,
            normal_scale: 1.0,
            normal_map_y: NormalMapY::Positive,
            emission_color: [0.0; 3],
            emission_strength: 0.0,
        }
    }
}

fn check_range(field: &'static str, value: f64, min: f64, max: f64) -> Result<(), MaterialError> {
    if value.is_finite() && (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(MaterialError::InvalidParameter(field))
    }
}

impl MaterialParameters {
    pub fn validate(&self) -> Result<(), MaterialError> {
        for value in self.base_color {
            check_range("base_color", value, 0.0, 1.0)?;
        }
        for (field, value) in [
            ("roughness", self.roughness),
            ("metallic", self.metallic),
            ("opacity", self.opacity),
            ("transmission", self.transmission),
        ] {
            check_range(field, value, 0.0, 1.0)?;
        }
        check_range("ior", self.ior, 1.0, MAX_IOR)?;
        check_range("normal_scale", self.normal_scale, 0.0, MAX_NORMAL_SCALE)?;
        for value in self.emission_color {
            check_range("emission_color", value, 0.0, 1.0)?;
        }
        check_range(
            "emission_strength",
            self.emission_strength,
            0.0,
            MAX_EMISSION_STRENGTH,
        )
    }

    /// Reject invalid input rather than relying on the color utility's clamping.
    pub fn linear_base_color(&self) -> Result<[f64; 3], MaterialError> {
        self.validate()?;
        Ok(self.base_color.map(srgb_to_linear))
    }

    /// Linear RGB emission factor, excluding any texture sample.
    pub fn linear_emission(&self) -> Result<[f64; 3], MaterialError> {
        self.validate()?;
        Ok(self
            .emission_color
            .map(|c| srgb_to_linear(c) * self.emission_strength))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialDefinition {
    pub name: String,
    pub parameters: MaterialParameters,
    pub textures: BTreeMap<TextureSlot, TextureReference>,
}

impl MaterialDefinition {
    /// Construct an editable descriptor. Names are labels, not unique IDs.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            parameters: MaterialParameters::default(),
            textures: BTreeMap::new(),
        }
    }

    pub fn validate(&self) -> Result<(), MaterialError> {
        if self.name.is_empty()
            || self.name.len() > MAX_MATERIAL_NAME_BYTES
            || self.name.trim() != self.name
            || self.name.chars().any(char::is_control)
        {
            return Err(MaterialError::InvalidName);
        }
        self.parameters.validate()?;
        for (&slot, reference) in &self.textures {
            reference.validate(slot)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialPreset {
    MattePlastic,
    GlossyPlastic,
    BrushedAluminium,
    PolishedSteel,
    Glass,
    Ceramic,
    Emissive,
}

impl MaterialPreset {
    pub const ALL: [Self; 7] = [
        Self::MattePlastic,
        Self::GlossyPlastic,
        Self::BrushedAluminium,
        Self::PolishedSteel,
        Self::Glass,
        Self::Ceramic,
        Self::Emissive,
    ];

    /// Illustrative starting values, not measured material constants.
    /// Brushed aluminium is an isotropic approximation (no anisotropy).
    pub fn definition(self) -> MaterialDefinition {
        let (name, base_color, roughness, metallic, transmission, ior) = match self {
            Self::MattePlastic => ("つや消し樹脂", [0.7, 0.25, 0.15], 0.8, 0.0, 0.0, 1.46),
            Self::GlossyPlastic => ("光沢樹脂", [0.12, 0.25, 0.8], 0.18, 0.0, 0.0, 1.46),
            Self::BrushedAluminium => ("アルミニウム", [0.91, 0.92, 0.93], 0.42, 1.0, 0.0, 1.5),
            Self::PolishedSteel => ("研磨鋼", [0.78, 0.79, 0.81], 0.12, 1.0, 0.0, 1.5),
            Self::Glass => ("ガラス", [1.0; 3], 0.05, 0.0, 1.0, 1.52),
            Self::Ceramic => ("陶磁器", [0.94, 0.92, 0.87], 0.28, 0.0, 0.0, 1.5),
            Self::Emissive => ("発光", [0.1; 3], 0.5, 0.0, 0.0, 1.5),
        };
        let mut definition = MaterialDefinition::new(name);
        definition.parameters = MaterialParameters {
            base_color,
            roughness,
            metallic,
            transmission,
            ior,
            ..MaterialParameters::default()
        };
        if self == Self::Emissive {
            definition.parameters.emission_color = [1.0, 0.65, 0.2];
            definition.parameters.emission_strength = 4.0;
        }
        definition
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialFeature {
    BaseColor,
    Roughness,
    Metallic,
    Opacity,
    Transmission,
    Ior,
    NormalMap,
    Emission,
    TextureSampling,
}

impl MaterialFeature {
    pub const ALL: [Self; 9] = [
        Self::BaseColor,
        Self::Roughness,
        Self::Metallic,
        Self::Opacity,
        Self::Transmission,
        Self::Ior,
        Self::NormalMap,
        Self::Emission,
        Self::TextureSampling,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewportSupport {
    /// The data can be edited and retained in the library; no render binding.
    DataOnly,
    /// Reserved for an implemented and independently verified render binding.
    Rendered,
}

/// Existing viewport PreviewItem has no material input. Fixed theme colors,
/// lighting and alpha overlays are not evidence of material-driven rendering.
pub const fn current_viewport_support(feature: MaterialFeature) -> ViewportSupport {
    match feature {
        MaterialFeature::BaseColor
        | MaterialFeature::Roughness
        | MaterialFeature::Metallic
        | MaterialFeature::Opacity
        | MaterialFeature::Transmission
        | MaterialFeature::Ior
        | MaterialFeature::NormalMap
        | MaterialFeature::Emission
        | MaterialFeature::TextureSampling => ViewportSupport::DataOnly,
    }
}

/// One in-memory library per graph/document. Assignments share definitions by
/// ID; editing a definition changes all its users without copying per-node data.
/// This is an explicit node-level association, not a per-face/object mapping.
/// Callers must discard the library on document replacement and call
/// prune_missing_nodes after deleting nodes. No automatic graph hooks or
/// persistence are implied.
#[derive(Debug, Default)]
pub struct MaterialLibrary {
    last_id: u64,
    definitions: BTreeMap<MaterialId, MaterialDefinition>,
    bindings: BTreeMap<NodeId, MaterialId>,
}

impl MaterialLibrary {
    pub fn insert(&mut self, definition: MaterialDefinition) -> Result<MaterialId, MaterialError> {
        definition.validate()?;
        if self.definitions.len() >= MAX_MATERIALS {
            return Err(MaterialError::MaterialLimit);
        }
        let next = self
            .last_id
            .checked_add(1)
            .ok_or(MaterialError::IdExhausted)?;
        let id = MaterialId(next);
        self.definitions.insert(id, definition);
        self.last_id = next;
        Ok(id)
    }

    pub fn insert_preset(&mut self, preset: MaterialPreset) -> Result<MaterialId, MaterialError> {
        self.insert(preset.definition())
    }

    pub fn get(&self, id: MaterialId) -> Option<&MaterialDefinition> {
        self.definitions.get(&id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (MaterialId, &MaterialDefinition)> {
        self.definitions
            .iter()
            .map(|(&id, definition)| (id, definition))
    }

    /// Validate the replacement before changing any shared user's appearance.
    pub fn replace(
        &mut self,
        id: MaterialId,
        definition: MaterialDefinition,
    ) -> Result<(), MaterialError> {
        definition.validate()?;
        let current = self
            .definitions
            .get_mut(&id)
            .ok_or(MaterialError::UnknownMaterial(id))?;
        *current = definition;
        Ok(())
    }

    /// Make an independent editable copy, without copying its assignments.
    pub fn duplicate(
        &mut self,
        source: MaterialId,
        name: impl Into<String>,
    ) -> Result<MaterialId, MaterialError> {
        let mut copy = self
            .get(source)
            .ok_or(MaterialError::UnknownMaterial(source))?
            .clone();
        copy.name = name.into();
        self.insert(copy)
    }

    pub fn usage_count(&self, id: MaterialId) -> usize {
        self.bindings.values().filter(|&&bound| bound == id).count()
    }

    /// Refuse removal while any node still refers to the material.
    pub fn remove(&mut self, id: MaterialId) -> Result<MaterialDefinition, MaterialError> {
        if self.usage_count(id) != 0 {
            return Err(MaterialError::MaterialInUse(id));
        }
        self.definitions
            .remove(&id)
            .ok_or(MaterialError::UnknownMaterial(id))
    }

    /// All-or-nothing bulk assignment. Existing nodes (including ID zero) are
    /// accepted; duplicate targets are harmless. No geometry is modified.
    pub fn assign_nodes(
        &mut self,
        graph: &Graph,
        nodes: &[NodeId],
        material: MaterialId,
    ) -> Result<(), MaterialError> {
        if !self.definitions.contains_key(&material) {
            return Err(MaterialError::UnknownMaterial(material));
        }
        if nodes.len() > MAX_NODES || graph.nodes.len() > MAX_NODES {
            return Err(MaterialError::BindingLimit);
        }
        let live: BTreeSet<_> = graph.nodes.iter().map(|node| node.id).collect();
        let requested: BTreeSet<_> = nodes.iter().copied().collect();
        for &node in &requested {
            if !live.contains(&node) {
                return Err(MaterialError::UnknownNode(node));
            }
        }
        let added = requested
            .iter()
            .filter(|node| !self.bindings.contains_key(*node))
            .count();
        if self.bindings.len().saturating_add(added) > MAX_NODES {
            return Err(MaterialError::BindingLimit);
        }
        for node in requested {
            self.bindings.insert(node, material);
        }
        Ok(())
    }

    pub fn assignment(&self, node: NodeId) -> Option<MaterialId> {
        self.bindings.get(&node).copied()
    }

    pub fn material_for_node(&self, node: NodeId) -> Option<&MaterialDefinition> {
        self.assignment(node).and_then(|id| self.get(id))
    }

    pub fn unassign_node(&mut self, node: NodeId) -> Option<MaterialId> {
        self.bindings.remove(&node)
    }

    /// Explicit lifecycle hook. Return the number of stale bindings removed.
    pub fn prune_missing_nodes(&mut self, graph: &Graph) -> usize {
        let live: BTreeSet<_> = graph.nodes.iter().map(|node| node.id).collect();
        let before = self.bindings.len();
        self.bindings.retain(|node, _| live.contains(node));
        before - self.bindings.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::NodeKind;

    fn reference(asset: &str, channel: TextureChannel) -> TextureReference {
        TextureReference {
            asset: asset.into(),
            uv_set: 0,
            channel,
        }
    }

    fn graph_with_two_nodes() -> (Graph, NodeId, NodeId) {
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Add, [0.0, 0.0]).unwrap();
        let b = graph.add(NodeKind::Add, [100.0, 0.0]).unwrap();
        (graph, a, b)
    }

    #[test]
    fn all_presets_are_valid_and_glass_does_not_fake_transmission_with_alpha() {
        for preset in MaterialPreset::ALL {
            preset.definition().validate().unwrap();
        }
        let glass = MaterialPreset::Glass.definition().parameters;
        assert_eq!(glass.opacity, 1.0);
        assert_eq!(glass.transmission, 1.0);
        assert!(glass.ior > 1.0);
    }

    #[test]
    fn invalid_parameters_are_rejected_without_clamping() {
        let mut p = MaterialParameters {
            roughness: f64::NAN,
            ..MaterialParameters::default()
        };
        assert_eq!(
            p.validate(),
            Err(MaterialError::InvalidParameter("roughness"))
        );
        p.roughness = 0.5;
        p.metallic = 1.001;
        assert!(p.validate().is_err());
        p.metallic = 1.0;
        p.opacity = -0.01;
        assert!(p.validate().is_err());
        p.opacity = 0.0;
        p.transmission = f64::INFINITY;
        assert!(p.validate().is_err());
        p.transmission = 1.0;
        p.ior = 0.99;
        assert!(p.validate().is_err());
        p.ior = MAX_IOR;
        p.normal_scale = MAX_NORMAL_SCALE + 1.0;
        assert!(p.validate().is_err());
        p.normal_scale = 0.0;
        p.emission_strength = -1.0;
        assert!(p.validate().is_err());
        p.emission_strength = MAX_EMISSION_STRENGTH;
        p.emission_color = [0.0, 1.0, f64::NAN];
        assert!(p.validate().is_err());
        p.emission_color = [0.0, 1.0, 0.5];
        p.base_color = [1.0, 0.0, -0.1];
        assert!(p.linear_base_color().is_err());
        p.base_color = [1.0, 0.0, 0.5];
        p.validate().unwrap();
    }

    #[test]
    fn color_conversion_and_emission_use_linear_light() {
        let p = MaterialParameters {
            base_color: [0.0, 0.5, 1.0],
            emission_color: [0.5, 1.0, 0.0],
            emission_strength: 4.0,
            ..MaterialParameters::default()
        };
        let rgb = p.linear_base_color().unwrap();
        assert_eq!(rgb[0], 0.0);
        assert!((rgb[1] - 0.21404114048223255).abs() < 1e-12);
        assert_eq!(rgb[2], 1.0);
        let emission = p.linear_emission().unwrap();
        assert!((emission[0] - 4.0 * rgb[1]).abs() < 1e-12);
        assert_eq!(emission[1], 4.0);
        assert_eq!(emission[2], 0.0);
    }

    #[test]
    fn texture_slots_distinguish_color_from_packed_scalar_and_normal_maps() {
        let rgb = reference("textures/色.png", TextureChannel::Rgb);
        rgb.validate(TextureSlot::BaseColor).unwrap();
        rgb.validate(TextureSlot::Normal).unwrap();
        assert_eq!(
            TextureSlot::BaseColor.color_space(),
            TextureColorSpace::Srgb
        );
        assert_eq!(
            TextureSlot::Normal.color_space(),
            TextureColorSpace::LinearData
        );
        assert_eq!(
            rgb.validate(TextureSlot::Roughness),
            Err(MaterialError::InvalidTextureChannel(TextureSlot::Roughness))
        );
        let packed = reference("textures/orm.png", TextureChannel::G);
        packed.validate(TextureSlot::Roughness).unwrap();
        assert!(packed.validate(TextureSlot::Normal).is_err());
        let alpha = reference("textures/rgba.png", TextureChannel::A);
        alpha.validate(TextureSlot::Opacity).unwrap();
    }

    #[test]
    fn invalid_asset_references_and_uv_sets_are_rejected() {
        for path in [
            "",
            "/absolute.png",
            "../escape.png",
            "a/../b.png",
            "a/./b.png",
            "C:/drive.png",
            r"\\server\file.png",
            "https://example.com/a.png",
            "a//b.png",
            "a/\n.png",
            "a/b.png ",
            "a./b.png",
        ] {
            assert_eq!(
                reference(path, TextureChannel::Rgb).validate(TextureSlot::BaseColor),
                Err(MaterialError::InvalidTextureReference(
                    TextureSlot::BaseColor
                )),
                "{path:?}"
            );
        }
        let long = "a".repeat(MAX_TEXTURE_REFERENCE_BYTES + 1);
        assert!(
            reference(&long, TextureChannel::Rgb)
                .validate(TextureSlot::BaseColor)
                .is_err()
        );
        let mut texture = reference("maps/normal.png", TextureChannel::Rgb);
        texture.uv_set = MAX_UV_SET + 1;
        assert_eq!(
            texture.validate(TextureSlot::Normal),
            Err(MaterialError::InvalidUvSet(TextureSlot::Normal))
        );
    }

    #[test]
    fn standalone_descriptor_roundtrip_keeps_texture_metadata() {
        let mut original = MaterialPreset::Glass.definition();
        original.parameters.normal_map_y = NormalMapY::Negative;
        original.textures.insert(
            TextureSlot::Normal,
            TextureReference {
                asset: "maps/normal.png".into(),
                uv_set: 2,
                channel: TextureChannel::Rgb,
            },
        );
        let encoded = serde_json::to_string(&original).unwrap();
        let decoded: MaterialDefinition = serde_json::from_str(&encoded).unwrap();
        decoded.validate().unwrap();
        assert_eq!(decoded, original);
    }

    #[test]
    fn shared_edits_and_independent_duplicates() {
        let (graph, a, b) = graph_with_two_nodes();
        let mut library = MaterialLibrary::default();
        let id = library.insert_preset(MaterialPreset::Ceramic).unwrap();
        library.assign_nodes(&graph, &[a, a, b], id).unwrap();
        assert_eq!(library.usage_count(id), 2);
        let copy = library.duplicate(id, "別の陶磁器").unwrap();
        assert_ne!(copy, id);
        let mut edited = library.get(id).unwrap().clone();
        edited.parameters.roughness = 0.1;
        library.replace(id, edited).unwrap();
        for node in [a, b] {
            assert_eq!(
                library
                    .material_for_node(node)
                    .unwrap()
                    .parameters
                    .roughness,
                0.1
            );
        }
        assert_eq!(library.get(copy).unwrap().parameters.roughness, 0.28);
        assert_eq!(library.usage_count(copy), 0);
        library.assign_nodes(&graph, &[b], copy).unwrap();
        assert_eq!(library.usage_count(id), 1);
        assert_eq!(library.usage_count(copy), 1);
    }

    #[test]
    fn invalid_replacement_and_bulk_assignment_are_atomic() {
        let (graph, a, b) = graph_with_two_nodes();
        let mut library = MaterialLibrary::default();
        let first = library.insert_preset(MaterialPreset::MattePlastic).unwrap();
        let second = library.insert_preset(MaterialPreset::Glass).unwrap();
        library.assign_nodes(&graph, &[a], first).unwrap();
        let before = library.get(first).unwrap().clone();
        let mut invalid = before.clone();
        invalid.parameters.ior = f64::INFINITY;
        assert!(library.replace(first, invalid).is_err());
        assert_eq!(library.get(first), Some(&before));
        assert_eq!(
            library.assign_nodes(&graph, &[a, b, u64::MAX], second),
            Err(MaterialError::UnknownNode(u64::MAX))
        );
        assert_eq!(library.assignment(a), Some(first));
        assert_eq!(library.assignment(b), None);
    }

    #[test]
    fn removal_never_leaves_dangling_material_ids_and_ids_are_not_reused() {
        let (mut graph, a, b) = graph_with_two_nodes();
        let mut library = MaterialLibrary::default();
        let id = library.insert_preset(MaterialPreset::Glass).unwrap();
        library.assign_nodes(&graph, &[a, b], id).unwrap();
        assert_eq!(library.remove(id), Err(MaterialError::MaterialInUse(id)));
        assert_eq!(library.unassign_node(a), Some(id));
        graph.nodes.retain(|node| node.id != b);
        assert_eq!(library.prune_missing_nodes(&graph), 1);
        library.remove(id).unwrap();
        let next = library.insert_preset(MaterialPreset::Glass).unwrap();
        assert!(next.get() > id.get());
        assert_eq!(
            library.assign_nodes(&graph, &[a], id),
            Err(MaterialError::UnknownMaterial(id))
        );
    }

    #[test]
    fn bounded_names_definitions_bindings_and_id_exhaustion() {
        let mut library = MaterialLibrary::default();
        for name in ["", "  ", "名前\n", " name"] {
            assert_eq!(
                library.insert(MaterialDefinition::new(name)),
                Err(MaterialError::InvalidName)
            );
        }
        assert_eq!(
            library.insert(MaterialDefinition::new(
                "a".repeat(MAX_MATERIAL_NAME_BYTES + 1)
            )),
            Err(MaterialError::InvalidName)
        );
        for _ in 0..MAX_MATERIALS {
            library.insert(MaterialDefinition::new("同じ名前")).unwrap();
        }
        assert_eq!(library.iter().count(), MAX_MATERIALS);
        assert_eq!(
            library.insert_preset(MaterialPreset::Glass),
            Err(MaterialError::MaterialLimit)
        );
        let (graph, a, _) = graph_with_two_nodes();
        let id = library.iter().next().unwrap().0;
        let too_many = vec![a; MAX_NODES + 1];
        assert_eq!(
            library.assign_nodes(&graph, &too_many, id),
            Err(MaterialError::BindingLimit)
        );
        assert_eq!(library.assignment(a), None);
        let mut exhausted = MaterialLibrary {
            last_id: u64::MAX,
            ..MaterialLibrary::default()
        };
        assert_eq!(
            exhausted.insert_preset(MaterialPreset::Glass),
            Err(MaterialError::IdExhausted)
        );
    }

    #[test]
    fn viewport_capability_does_not_promise_unimplemented_rendering() {
        for feature in MaterialFeature::ALL {
            assert_eq!(current_viewport_support(feature), ViewportSupport::DataOnly);
        }
    }
}
