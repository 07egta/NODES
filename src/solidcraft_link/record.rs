//! What the last send left in a design: names that belong to this project alone, and the shape
//! of the linked bodies, which decides whether SolidCraft can follow them safely.

use super::utf8;
use crate::kernel_bridge::BrepValue;
use serde::{Deserialize, Serialize};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Two corners of the bounding box and the edge of a cube of the same volume.
type Extent = [f64; 7];

/// `link.json` in the exchange folder.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub(super) struct Record {
    /// Project name at the first send and a random id. Renaming the project keeps the link.
    base: String,
    /// Set while SolidCraft is changing the design; still set means the outcome is unknown.
    pub(super) unfinished: bool,
    /// Bodies and features in the mesh component just after the last send.
    pub(super) mesh: Option<[u64; 2]>,
    solids: Option<Solids>,
}

/// SolidCraft up to 0.78 finds the bodies and faces of a linked STEP by their order, so a
/// fillet can move to another face or body without an error.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub(super) struct Solids {
    structure: String,
    extents: Vec<Extent>,
}

impl Record {
    pub(super) fn path(folder: &Path) -> PathBuf {
        folder.join("link.json")
    }

    pub(super) fn load(folder: &Path, name: &str) -> Result<Self, String> {
        match std::fs::read(Self::path(folder)) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| format!("連携の記録 link.json を読めません: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // Never overwrite files that this link did not write.
                if ["model.step", "mesh.3mf"]
                    .iter()
                    .any(|file| folder.join(file).exists())
                {
                    return Err(format!(
                        "{} に、連携の記録が無いファイルがあります。フォルダー名を変えてから送ってください。",
                        utf8(folder)?
                    ));
                }
                let mut random = [0_u8; 4];
                getrandom::getrandom(&mut random).map_err(|e| e.to_string())?;
                Ok(Self {
                    base: format!("{name} [{:08x}]", u32::from_le_bytes(random)),
                    ..Self::default()
                })
            }
            Err(e) => Err(format!("連携の記録 link.json を読めません: {e}")),
        }
    }

    pub(super) fn bytes(&self) -> Result<Vec<u8>, String> {
        serde_json::to_vec_pretty(self).map_err(|e| e.to_string())
    }

    pub(super) fn save(&self, folder: &Path) -> Result<(), String> {
        crate::persistence::save_bytes_atomic(&Self::path(folder), &self.bytes()?)
    }

    pub(super) fn solid_name(&self) -> String {
        format!("NODES {}", self.base)
    }

    pub(super) fn mesh_name(&self) -> String {
        format!("NODES mesh {}", self.base)
    }

    pub(super) fn curve_name(&self) -> String {
        format!("NODES curves {}", self.base)
    }

    pub(super) fn set_solids(&mut self, solids: Solids) {
        self.solids = Some(solids);
    }

    /// Why updating the linked solids could move later features to the wrong place.
    pub(super) fn doubt(&self, next: &Solids) -> Option<&'static str> {
        if self.unfinished {
            return Some("前回の送信が最後まで終わったか確認できていません");
        }
        let Some(last) = &self.solids else {
            return Some("前に送った立体の記録がありません");
        };
        if last.structure != next.structure {
            return Some("立体・面・稜線の数か並びが前回と違います");
        }
        if reordered(&last.extents, &next.extents) {
            return Some("立体の順番が前回と入れ替わった可能性があります");
        }
        None
    }
}

impl Solids {
    pub(super) fn new(step: &str, bodies: &[Arc<BrepValue>]) -> Self {
        let kinds = structure(step);
        let mut hash = DefaultHasher::new();
        kinds.hash(&mut hash);
        Self {
            structure: format!("{}:{:016x}", kinds.len(), hash.finish()),
            extents: bodies.iter().map(|body| extent(body)).collect(),
        }
    }
}

fn extent(body: &BrepValue) -> Extent {
    let mut result = [f64::MAX; 7];
    result[3..6].fill(f64::MIN);
    result[6] = body.volume().unwrap_or(0.).cbrt();
    for point in &body.preview().vertices {
        for axis in 0..3 {
            result[axis] = result[axis].min(point[axis]);
            result[axis + 3] = result[axis + 3].max(point[axis]);
        }
    }
    result
}

fn difference(a: &Extent, b: &Extent) -> f64 {
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum()
}

/// True when some body now resembles another body's old place more than its own.
fn reordered(last: &[Extent], next: &[Extent]) -> bool {
    next.iter().enumerate().any(|(index, new)| {
        let own = last.get(index).map_or(f64::MAX, |old| difference(old, new));
        // Identical bodies in one place cannot be told apart, and need not be.
        own > 1e-6
            && last
                .iter()
                .enumerate()
                .any(|(other, old)| other != index && difference(old, new) < own)
    })
}

/// The kinds of bodies, faces, edges and surfaces of a STEP file, in file order.
fn structure(step: &str) -> Vec<&str> {
    step.split(';')
        .filter_map(|entity| {
            let kind = entity.split_once('=')?.1.split('(').next()?.trim();
            let counted = kind.contains("BREP")
                || kind.contains("SHELL")
                || kind.contains("SURFACE")
                || matches!(kind, "PLANE" | "ADVANCED_FACE" | "EDGE_CURVE");
            counted.then_some(kind)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel_bridge as kb;

    fn solids(bodies: Vec<BrepValue>) -> Solids {
        let step = kb::step_export(&bodies.iter().collect::<Vec<_>>(), &|| false).unwrap();
        Solids::new(&step, &bodies.into_iter().map(Arc::new).collect::<Vec<_>>())
    }

    fn block(x: f64, height: f64) -> BrepValue {
        let body = kb::box_solid(10., 10., height, &|| false).unwrap();
        kb::translate(&body, [x, 0., 0.], &|| false).unwrap()
    }

    #[test]
    fn size_changes_are_safe_and_new_or_swapped_bodies_are_not() {
        let mut record = Record::default();
        assert!(record.doubt(&solids(vec![block(0., 10.)])).is_some());
        record.set_solids(solids(vec![block(0., 10.), block(40., 10.)]));
        let doubt = |bodies| record.doubt(&solids(bodies));
        assert_eq!(doubt(vec![block(0., 10.), block(40., 10.)]), None);
        assert_eq!(doubt(vec![block(0., 25.), block(40., 25.)]), None);
        assert_eq!(doubt(vec![block(0., 10.), block(45., 10.)]), None);
        assert!(doubt(vec![block(40., 10.), block(0., 10.)]).is_some());
        assert!(doubt(vec![block(0., 10.)]).is_some());
        let round = kb::cylinder([0.; 3], [0., 0., 1.], 5., 10., &|| false).unwrap();
        assert!(doubt(vec![round, block(40., 10.)]).is_some());
        let mut unfinished = record.clone();
        unfinished.unfinished = true;
        assert!(
            unfinished
                .doubt(&solids(vec![block(0., 10.), block(40., 10.)]))
                .is_some()
        );
    }

    #[test]
    fn names_belong_to_one_folder_and_survive_a_rename() {
        let scratch = super::super::session::Scratch::new().unwrap();
        let first = Record::load(scratch.path(), "箱").unwrap();
        assert_ne!(first, Record::load(scratch.path(), "箱").unwrap());
        first.save(scratch.path()).unwrap();
        assert_eq!(first, Record::load(scratch.path(), "別の名前").unwrap());

        let other = super::super::session::Scratch::new().unwrap();
        std::fs::write(other.path().join("model.step"), "mine").unwrap();
        assert!(Record::load(other.path(), "箱").is_err());
    }
}
