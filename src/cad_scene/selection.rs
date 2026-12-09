//! Session-only selection filtering for independent CAD objects.
//!
//! This is an eligibility gate for future native viewport hit candidates, not
//! a replacement for the preview's node-ID picker. Call after the existing
//! hit test, and recheck when a selection is consumed.
//! No geometry decoding, tessellation or spatial-index work occurs here.
use super::{CadObject, CadScene, ObjectId};
use std::collections::BTreeSet;

/// The six existing independent-object Bake value discriminants. SubD is the
/// existing Cage representation; it must not be silently classified as mesh.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CadSelectionKind {
    Point,
    Curve,
    Surface,
    Mesh,
    Solid,
    SubD,
}

impl CadSelectionKind {
    pub const ALL: [Self; 6] = [
        Self::Point,
        Self::Curve,
        Self::Surface,
        Self::Mesh,
        Self::Solid,
        Self::SubD,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Point => "点",
            Self::Curve => "曲線",
            Self::Surface => "曲面",
            Self::Mesh => "メッシュ",
            Self::Solid => "ソリッド (B-rep)",
            Self::SubD => "SubD",
        }
    }
}

/// An unrecognised/invalid snapshot is never eligible. This is deliberately
/// read-only, using the existing stored Bake type tag rather than decoding a
/// potentially costly exact B-rep or introducing a second geometry type.
impl CadObject {
    pub fn selection_kind(&self) -> Option<CadSelectionKind> {
        let branches = self.geometry.get("branches")?.as_array()?;
        if branches.len() != 1 {
            return None;
        }
        let branch = branches.first()?;
        let path = branch.get("path")?.as_array()?;
        if path.len() != 1 || path[0].as_u64()? != 0 {
            return None;
        }
        let items = branch.get("items")?.as_array()?;
        if items.len() != 1 {
            return None;
        }
        match items[0].get("type")?.as_str()? {
            "point" => Some(CadSelectionKind::Point),
            "curve" => Some(CadSelectionKind::Curve),
            "surface" => Some(CadSelectionKind::Surface),
            "mesh" => Some(CadSelectionKind::Mesh),
            "brep" => Some(CadSelectionKind::Solid),
            "cage" => Some(CadSelectionKind::SubD),
            _ => None,
        }
    }
}

/// All types are allowed by default, preserving existing selection behavior.
/// The active filter is temporary UI state and never serialized into Project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CadSelectionFilter {
    allowed: BTreeSet<CadSelectionKind>,
}

impl Default for CadSelectionFilter {
    fn default() -> Self {
        Self {
            allowed: CadSelectionKind::ALL.into_iter().collect(),
        }
    }
}

impl CadSelectionFilter {
    pub fn allows(&self, kind: CadSelectionKind) -> bool {
        self.allowed.contains(&kind)
    }

    pub fn set_allowed(&mut self, kind: CadSelectionKind, enabled: bool) {
        if enabled {
            self.allowed.insert(kind);
        } else {
            self.allowed.remove(&kind);
        }
    }

    pub fn allow_all(&mut self) {
        self.allowed = CadSelectionKind::ALL.into_iter().collect();
    }

    pub fn deny_all(&mut self) {
        self.allowed.clear();
    }

    /// Apply to an actual CAD ObjectId, never to node preview IDs. Effective
    /// presentation includes object and inherited parent-layer flags.
    /// Missing, hidden, locked, invalid and wrong-kind candidates fail closed.
    pub fn accepts(&self, scene: &CadScene, id: ObjectId) -> bool {
        let Some(presentation) = scene.cad_effective_presentation(id) else {
            return false;
        };
        if !presentation.selectable() {
            return false;
        }
        scene
            .get(id)
            .and_then(CadObject::selection_kind)
            .is_some_and(|kind| self.allows(kind))
    }

    /// Post-filter the current viewport candidates. Preserve the incoming hit
    /// order (front-to-back or overlap cycle), never reorder by object type.
    pub fn eligible_hits(
        &self,
        scene: &CadScene,
        hits: impl IntoIterator<Item = ObjectId>,
    ) -> Vec<ObjectId> {
        hits.into_iter()
            .filter(|&id| self.accepts(scene, id))
            .collect()
    }

    /// Revalidate a captured selection after layer/style edits, deletes and
    /// type-changing document replacements. Does not change document content.
    pub fn retain_eligible(&self, scene: &CadScene, selected: &mut BTreeSet<ObjectId>) {
        selected.retain(|id| self.accepts(scene, *id));
    }
}

/// A completed independent-object selection action, not a raw pointer/key event.
///
/// `None` is a confirmed empty click; callers must not convert a canceled,
/// stale or unavailable pick into an empty click. The host owns focus,
/// gesture validation, keyboard dispatch and document-replacement resets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CadSelectionOperation {
    /// Plain click replaces selection; a confirmed empty click clears it.
    Click(Option<ObjectId>),
    /// Shift-click per the existing shortcut help (add or remove).
    Toggle(Option<ObjectId>),
    /// Explicit additive action without toggling an already selected object.
    Add(Option<ObjectId>),
    /// Explicit removal; never selects a new object.
    Remove(Option<ObjectId>),
    Clear,
    SelectAll,
}

impl CadSelectionFilter {
    /// Reduce a validated action onto the host's transient ObjectId set.
    /// Never edits geometry, the document, history or a node selection.
    /// Returns whether the resulting set changed, including revalidation.
    pub fn apply_operation(
        &self,
        scene: &CadScene,
        selected: &mut BTreeSet<ObjectId>,
        operation: CadSelectionOperation,
    ) -> bool {
        let before = selected.clone();
        self.retain_eligible(scene, selected);
        match operation {
            CadSelectionOperation::Click(None) | CadSelectionOperation::Clear => {
                selected.clear();
            }
            CadSelectionOperation::Click(Some(id)) if self.accepts(scene, id) => {
                selected.clear();
                selected.insert(id);
            }
            CadSelectionOperation::Toggle(Some(id)) if self.accepts(scene, id) => {
                if !selected.remove(&id) {
                    selected.insert(id);
                }
            }
            CadSelectionOperation::Add(Some(id)) if self.accepts(scene, id) => {
                selected.insert(id);
            }
            CadSelectionOperation::Remove(Some(id)) => {
                selected.remove(&id);
            }
            CadSelectionOperation::SelectAll => {
                *selected = scene
                    .objects()
                    .iter()
                    .map(CadObject::id)
                    .filter(|&id| self.accepts(scene, id))
                    .collect();
            }
            // An ineligible hit is not proof of empty viewport space.
            _ => {}
        }
        *selected != before
    }
}
