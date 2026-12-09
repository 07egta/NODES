//! Session-local clipboard for independent CAD objects.
//!
//! This clipboard uses the existing CAD scene representation, not a new
//! interchange format or the node/Panel text clipboard. A snapshot is taken
//! at Copy time so later source edits cannot change the eventual paste.
//! Frontends may keep it in memory and set their CAD selection to the IDs
//! returned after a successful paste.
use crate::cad_scene::{CadMetadata, ObjectId, Transform};
use crate::model::Value;
use crate::persistence::Project;
use std::collections::BTreeSet;

/// A typed snapshot of a CAD selection. Geometry stays exact in the existing
/// Value representation; insertion goes through the ordinary CAD codec.
#[derive(Clone, Debug, Default)]
pub struct CadClipboard {
    entries: Vec<CadClipboardEntry>,
}

#[derive(Clone, Debug)]
struct CadClipboardEntry {
    geometry: Value,
    metadata: CadMetadata,
    transform: Transform,
}

impl CadClipboard {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Capture only existing, distinct IDs. A rejected selection must not
    /// overwrite the previous clipboard contents held by a frontend.
    pub fn capture(
        project: &Project,
        selection: &[ObjectId],
        cancel: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        let mut seen = BTreeSet::new();
        let mut entries = Vec::with_capacity(selection.len());
        for &id in selection {
            if cancel() {
                return Err("CAD コピーを中止しました。".into());
            }
            if !seen.insert(id) {
                return Err("CAD コピー対象が重複しています。".into());
            }
            let object = project
                .cad_scene
                .get(id)
                .ok_or("CAD オブジェクトが見つかりません。")?;
            entries.push(CadClipboardEntry {
                geometry: object.local_value(cancel)?,
                metadata: object.metadata().clone(),
                transform: object.transform(),
            });
        }
        if cancel() {
            return Err("CAD コピーを中止しました。".into());
        }
        Ok(Self { entries })
    }

    /// Paste the whole snapshot as one document transaction. On failure the
    /// document remains untouched, allowing the caller to retain its original
    /// selection; on success it should select precisely the returned IDs.
    /// This is intentionally in-app only, not a system clipboard format.
    pub fn paste(
        &self,
        project: &mut Project,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<ObjectId>, String> {
        if cancel() {
            return Err("CAD 貼り付けを中止しました。".into());
        }
        if self.entries.is_empty() {
            return Ok(Vec::new());
        }
        let mut candidate = project.clone();
        let mut pasted = Vec::with_capacity(self.entries.len());
        for entry in &self.entries {
            if cancel() {
                return Err("CAD 貼り付けを中止しました。".into());
            }
            let id = candidate.cad_insert(&entry.geometry, entry.metadata.clone(), cancel)?;
            candidate.cad_set_transform(id, entry.transform, cancel)?;
            pasted.push(id);
        }
        if cancel() {
            return Err("CAD 貼り付けを中止しました。".into());
        }
        *project = candidate;
        Ok(pasted)
    }
}

/// Frontend-level operation contract: a successful nonempty Paste selects
/// only its newly created CAD IDs. An empty clipboard is a strict no-op.
/// A failed Paste preserves both project and selection.
pub fn paste_and_select(
    clipboard: &CadClipboard,
    project: &mut Project,
    selected: &mut BTreeSet<ObjectId>,
    cancel: &dyn Fn() -> bool,
) -> Result<bool, String> {
    if clipboard.is_empty() {
        return Ok(false);
    }
    let new_ids = clipboard.paste(project, cancel)?;
    *selected = new_ids.into_iter().collect();
    Ok(true)
}
