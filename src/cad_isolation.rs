//! Session-only visibility mask for independent CAD objects.
//!
//! The host owns one mask per document/normal-CAD workspace. It must clear
//! the mask on document replacement and must not apply it to node previews.

use crate::cad_scene::{CadScene, EffectiveCadPresentation, ObjectId};
use std::collections::BTreeSet;

/// A frozen set of admitted object IDs, not a saved layer or object setting.
#[derive(Debug, Default)]
pub struct CadIsolation {
    targets: BTreeSet<ObjectId>,
}

impl CadIsolation {
    pub fn is_active(&self) -> bool {
        !self.targets.is_empty()
    }

    /// Replace the mask with the currently selected, live, selectable IDs.
    /// Empty/invalid requests leave the previous mask untouched.
    /// The caller supplies the normal-CAD selection, not node IDs.
    pub fn begin(&mut self, scene: &CadScene, selected: &BTreeSet<ObjectId>) -> bool {
        let targets: BTreeSet<_> = scene
            .objects()
            .iter()
            .map(|object| object.id())
            .filter(|id| {
                selected.contains(id)
                    && scene
                        .cad_effective_presentation(*id)
                        .is_some_and(EffectiveCadPresentation::selectable)
            })
            .collect();
        if targets.is_empty() {
            return false;
        }
        self.targets = targets;
        true
    }

    /// End isolation without writing anything to the document.
    /// Also call on document replacement (IDs are document-local).
    pub fn clear(&mut self) {
        self.targets.clear();
    }

    /// Read live effective presentation and narrow only its visibility.
    /// Use this same result for drawing and selection eligibility.
    /// An isolated object that is subsequently hidden stays hidden.
    /// Deletion of the final isolated object does not expose other objects;
    /// the mask remains active until explicitly cleared or replaced.
    pub fn presentation(
        &self,
        scene: &CadScene,
        id: ObjectId,
    ) -> Option<EffectiveCadPresentation> {
        let mut style = scene.cad_effective_presentation(id)?;
        if self.is_active() {
            style.visible &= self.targets.contains(&id);
        }
        Some(style)
    }
}
