use super::{BrepValue, Export3dmSummary, Mesh, NO_GEOMETRY, Tree, Value, write_scene};
use std::path::Path;
use std::sync::Arc;

/// Geometry selected for a 3DM export, including counts for object types this
/// writer cannot store. Scalar values and machine instructions are not objects.
#[derive(Debug, Default)]
pub struct SceneSelection {
    meshes: Vec<Mesh>,
    breps: Vec<Arc<BrepValue>>,
    unsupported_geometry: usize,
}

impl SceneSelection {
    pub fn from_trees(trees: &[Tree]) -> Result<Self, String> {
        let mut scene = Self::default();
        for item in trees
            .iter()
            .flat_map(|tree| tree.branches.values())
            .flatten()
        {
            match item {
                Value::Mesh(mesh) => scene.meshes.push(mesh.as_ref().clone()),
                Value::Brep(brep) => scene.breps.push(Arc::clone(brep)),
                Value::Point(_)
                | Value::Curve(_)
                | Value::Surface(_)
                | Value::Solid(_)
                | Value::Cage(_) => scene.unsupported_geometry += 1,
                Value::Number(_)
                | Value::Text(_)
                | Value::Gcode(_)
                | Value::Plane(_)
                | Value::Path(_)
                | Value::Null => {}
            }
        }
        if scene.meshes.is_empty() && scene.breps.is_empty() {
            return Err(scene.annotate_error(NO_GEOMETRY.to_string()));
        }
        Ok(scene)
    }

    fn annotate_error(&self, error: String) -> String {
        let count = self.unsupported_geometry;
        if count == 0 {
            return error;
        }
        format!("{error} 3DM 書き出しに未対応の形状が {count} 件あります。")
    }

    fn attach_notes<T>(
        &self,
        result: Result<(T, Export3dmSummary), String>,
    ) -> Result<(T, Export3dmSummary), String> {
        if self.unsupported_geometry == 0 {
            return result;
        }

        let count = self.unsupported_geometry;
        match result {
            Ok((result, mut summary)) => {
                summary.warnings.push(format!(
                    "3DM: 書き出しに未対応の形状 {count} 件（点・曲線など）を省略しました。"
                ));
                Ok((result, summary))
            }
            Err(error) => Err(self.annotate_error(error)),
        }
    }

    /// Encode before opening the destination, including when no selected item
    /// can be written; rejected objects cannot truncate a previous export.
    pub fn write(&self, path: &Path) -> Result<(u64, Export3dmSummary), String> {
        self.attach_notes(write_scene(path, &self.meshes, &self.breps))
    }

    /// Publish encoded replacement data only after the supplied metadata check.
    /// This is not a filesystem-wide atomic compare-and-swap.
    pub fn write_checked(
        &self,
        path: &Path,
        verify: impl FnOnce() -> Result<(), String>,
    ) -> Result<(u64, Export3dmSummary), String> {
        use std::io::Write;
        self.attach_notes((|| {
            let (bytes, summary) = super::encode_scene(&self.meshes, &self.breps)?;
            let size = u64::try_from(bytes.len())
                .map_err(|_| "3DM: ファイルの大きさを表せませんでした。".to_string())?;
            crate::persistence::atomic_write_after_staging(
                path,
                |file| file.write_all(&bytes),
                verify,
            )?;
            Ok((size, summary))
        })())
    }

    /// Write only to a fresh destination. If it appears while encoding or
    /// staging, keep the existing file instead of replacing it.
    pub fn write_new(&self, path: &Path) -> Result<(u64, Export3dmSummary), String> {
        self.attach_notes((|| {
            let (bytes, summary) = super::encode_scene(&self.meshes, &self.breps)?;
            let size = u64::try_from(bytes.len())
                .map_err(|_| "3DM: ファイルの大きさを表せませんでした。".to_string())?;
            crate::persistence::publish_new_bytes(path, &bytes)?;
            Ok((size, summary))
        })())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export_3dm::encode_scene;

    #[test]
    fn selection_reports_unsupported_points_without_changing_archive_geometry() {
        let mesh = Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            triangles: vec![[0, 1, 2]],
        };
        let solid = solidcraft_kernel::box_solid(
            solidcraft_geom::Vec3::ZERO,
            solidcraft_geom::Vec3::new(10., 20., 30.),
        )
        .unwrap();
        let body = Arc::new(BrepValue::new(solid, &|| false).unwrap());
        let tree = Tree {
            branches: [
                (vec![1, 2], vec![]),
                (
                    vec![3],
                    vec![
                        Value::Mesh(Arc::new(mesh.clone())),
                        Value::Point([0., 0., 1.]),
                        Value::Number(7.),
                    ],
                ),
                (
                    vec![3, 5],
                    vec![Value::Brep(Arc::clone(&body)), Value::Point([0., 0., 2.])],
                ),
            ]
            .into(),
        };
        let selection = SceneSelection::from_trees(&[tree]).unwrap();
        let (actual, summary) = selection
            .attach_notes(encode_scene(&selection.meshes, &selection.breps))
            .unwrap();
        let (expected, unqualified) = encode_scene(&[mesh], &[body]).unwrap();
        assert_eq!(actual, expected);
        assert_eq!(summary.total_written(), unqualified.total_written());
        assert_eq!(summary.meshes_skipped, 0);
        assert_eq!(summary.breps_skipped, 0);
        assert_eq!(summary.warnings.len(), 1);
        assert!(summary.warnings[0].contains("未対応の形状 2 件"));
    }

    #[test]
    fn selection_with_no_supported_shape_reports_the_omission() {
        let error = SceneSelection::from_trees(&[
            Tree::single(Value::Number(9.)),
            Tree::single(Value::Point([1., 2., 3.])),
        ])
        .expect_err("unsupported-only selection is rejected before scheduling a write");
        assert!(error.contains("未対応の形状が 1 件"));
    }
}
