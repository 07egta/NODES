//! Persistent presentation settings for independent CAD objects.
//! Node preview layers and temporary section planes are deliberately separate.
use super::{CadMetadata, CadScene, ObjectId, commit};
use crate::persistence::Project;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const MAX_LAYER_STYLES: usize = 1024;
const MAX_LAYER_DEPTH: usize = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CadLineType {
    #[default]
    Solid,
    Dashed,
    Dotted,
    DashDot,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CadLayerStyle {
    pub visible: bool,
    pub locked: bool,
    pub color: Option<[u8; 4]>,
    pub line_type: Option<CadLineType>,
}

impl Default for CadLayerStyle {
    fn default() -> Self {
        Self {
            visible: true,
            locked: false,
            color: None,
            line_type: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CadObjectPresentation {
    pub visible: bool,
    pub locked: bool,
    pub use_layer_color: bool,
    pub line_type: Option<CadLineType>,
}

impl Default for CadObjectPresentation {
    fn default() -> Self {
        Self {
            visible: true,
            locked: false,
            use_layer_color: false,
            line_type: None,
        }
    }
}

impl CadObjectPresentation {
    pub(super) fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectiveCadPresentation {
    pub visible: bool,
    pub locked: bool,
    pub color: [u8; 4],
    pub line_type: CadLineType,
}

impl EffectiveCadPresentation {
    pub fn selectable(self) -> bool {
        self.visible && !self.locked
    }
}

/// New definitions use canonical slash-separated paths. Pre-existing arbitrary
/// object layer strings remain valid and are not silently rewritten.
fn valid_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 512
        && !path.chars().any(char::is_control)
        && path.split('/').count() <= MAX_LAYER_DEPTH
        && path
            .split('/')
            .all(|part| !part.is_empty() && part.trim() == part && part != "." && part != "..")
}

fn ancestors(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/')
        .map(move |(index, _)| &path[..index])
        .chain(std::iter::once(path))
}

fn subtree_suffix<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    path.strip_prefix(root)
        .filter(|suffix| suffix.is_empty() || suffix.starts_with('/'))
}

fn moved_path(path: &str, from: &str, to: &str) -> Result<Option<String>, String> {
    let Some(suffix) = subtree_suffix(path, from) else {
        return Ok(None);
    };
    let target = format!("{to}{suffix}");
    if !valid_path(&target) {
        return Err("移動後の CAD レイヤー名が上限または規則に違反します。".into());
    }
    Ok(Some(target))
}

impl CadScene {
    pub(super) fn validate_layer_styles(&self) -> Result<(), String> {
        if self.layer_styles.len() > MAX_LAYER_STYLES
            || self.layer_styles.keys().any(|path| !valid_path(path))
        {
            return Err("CAD レイヤーの個数または名前が無効です。".into());
        }
        Ok(())
    }

    /// Explicit definitions, implicit ancestors and assigned object layers.
    /// Malformed legacy paths are preserved in metadata but not interpreted
    /// as hierarchical paths.
    pub fn cad_layer_paths(&self) -> BTreeSet<String> {
        self.layer_styles
            .keys()
            .map(String::as_str)
            .chain(self.objects().iter().map(|o| o.metadata().layer.as_str()))
            .filter(|path| valid_path(path))
            .flat_map(ancestors)
            .map(str::to_owned)
            .collect()
    }

    pub fn cad_layer_style(&self, path: &str) -> Option<&CadLayerStyle> {
        self.layer_styles.get(path)
    }

    pub fn cad_effective_layer_style(&self, path: &str) -> CadLayerStyle {
        let mut effective = CadLayerStyle::default();
        if valid_path(path) {
            for name in ancestors(path) {
                if let Some(style) = self.layer_styles.get(name) {
                    effective.visible &= style.visible;
                    effective.locked |= style.locked;
                    if style.color.is_some() {
                        effective.color = style.color;
                    }
                    if style.line_type.is_some() {
                        effective.line_type = style.line_type;
                    }
                }
            }
        }
        effective
    }

    pub fn cad_effective_presentation(&self, id: ObjectId) -> Option<EffectiveCadPresentation> {
        let object = self.get(id)?;
        let layer = self.cad_effective_layer_style(&object.metadata().layer);
        let local = object.presentation();
        Some(EffectiveCadPresentation {
            visible: layer.visible && local.visible,
            locked: layer.locked || local.locked,
            color: if local.use_layer_color {
                layer.color.unwrap_or(object.metadata().color)
            } else {
                object.metadata().color
            },
            line_type: local.line_type.or(layer.line_type).unwrap_or_default(),
        })
    }

    pub(super) fn require_unlocked(&self, id: ObjectId) -> Result<(), String> {
        let style = self
            .cad_effective_presentation(id)
            .ok_or("CAD オブジェクトが見つかりません。")?;
        if style.locked {
            return Err("CAD オブジェクトまたは親レイヤーがロックされています。".into());
        }
        Ok(())
    }
}

impl Project {
    /// Explicitly create/update a definition, including an empty layer.
    /// Use the scene owner's atomic validation and normal save size limit.
    pub fn cad_set_layer_style(&mut self, path: &str, style: CadLayerStyle) -> Result<(), String> {
        if !valid_path(path) {
            return Err("CAD レイヤー名が無効です。".into());
        }
        let mut candidate = self.clone();
        candidate.cad_scene.layer_styles.insert(path.into(), style);
        commit(self, candidate, &|| false)
    }

    /// Clear local overrides only. Never removes members or child definitions.
    pub fn cad_clear_layer_style(&mut self, path: &str) -> Result<(), String> {
        let mut candidate = self.clone();
        if candidate.cad_scene.layer_styles.remove(path).is_none() {
            return Err("明示的な CAD レイヤー設定がありません。".into());
        }
        commit(self, candidate, &|| false)
    }

    /// Rename or reparent an entire layer subtree without touching geometry,
    /// object IDs, sibling paths, or the source graph. Collisions are rejected
    /// even if the destination is only an implicit parent of existing objects.
    pub fn cad_move_layer(&mut self, from: &str, to: &str) -> Result<(), String> {
        if !valid_path(from) || !valid_path(to) {
            return Err("CAD レイヤー名が無効です。".into());
        }
        let paths = self.cad_scene.cad_layer_paths();
        if !paths.contains(from) {
            return Err("移動元の CAD レイヤーがありません。".into());
        }
        if from == to {
            return Ok(());
        }
        if paths.contains(to) || subtree_suffix(to, from).is_some() {
            return Err("移動先の CAD レイヤーが重複または循環します。".into());
        }
        let mut candidate = self.clone();
        for (path, style) in &self.cad_scene.layer_styles {
            if let Some(target) = moved_path(path, from, to)? {
                candidate.cad_scene.layer_styles.remove(path);
                candidate
                    .cad_scene
                    .layer_styles
                    .insert(target, style.clone());
            }
        }
        for object in &mut candidate.cad_scene.objects {
            if valid_path(&object.metadata.layer)
                && let Some(target) = moved_path(&object.metadata.layer, from, to)?
            {
                object.metadata.layer = target;
            }
        }
        commit(self, candidate, &|| false)
    }

    /// Management metadata and presentation are edited in one transaction.
    /// Even a locked object can be unlocked or reassigned deliberately here.
    /// Geometry revision and reference snapshots remain unchanged.
    pub fn cad_set_object_properties(
        &mut self,
        id: ObjectId,
        metadata: CadMetadata,
        presentation: CadObjectPresentation,
    ) -> Result<(), String> {
        metadata.validate()?;
        let mut candidate = self.clone();
        let object = candidate.cad_scene.get_mut(id)?;
        if object.metadata.layer != metadata.layer && !valid_path(&metadata.layer) {
            return Err("新しい CAD レイヤー名が無効です。".into());
        }
        object.metadata = metadata;
        object.presentation = presentation;
        commit(self, candidate, &|| false)
    }
}
