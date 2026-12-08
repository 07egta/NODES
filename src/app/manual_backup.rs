//! Explicit, independent snapshot of the currently edited ordinary project.
use super::{FilePicker, FileTask, NodesApp, safe_name};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

impl NodesApp {
    pub(super) fn open_manual_backup_dialog(&mut self) {
        if self.file_picker.is_some()
            || self.confirm_action.is_some()
            || self.after_save.is_some()
            || !self.recovery.is_empty()
        {
            return;
        }
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        // Bound UTF-8 length and keep the fixed prefix before device names.
        let name: String = safe_name(&self.project.name).chars().take(45).collect();
        self.file_picker = Some(FilePicker::new(
            FileTask::ManualBackup,
            self.start_directory(),
            format!("backup-{timestamp}-{name}.morph"),
        ));
    }

    /// Unlike Save/Save As, this never updates the active path, clears the
    /// dirty flag, advances the autosave clock or deletes a recovery slot.
    pub(super) fn manual_backup_to(&mut self, destination: &Path) -> bool {
        let protected = self
            .file_path
            .as_deref()
            .is_some_and(|source| same_destination(source, destination))
            || self.recovery_slot.as_ref().is_some_and(|slot| {
                same_destination(slot.path(), destination)
                    || same_destination(&slot.path().with_file_name("previous.morph"), destination)
            });
        if protected {
            self.notify("元の作品や復旧ファイルとは別の名前を指定してください。", true);
            return false;
        }
        if !destination
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("morph"))
        {
            self.notify("バックアップには .morph のファイル名を指定してください。", true);
            return false;
        }
        match crate::typed_port_editor::publish_manual_backup(&self.project, destination) {
            Ok(()) => {
                self.notify(
                    format!(
                        "バックアップを作成しました: {}（編集中の作品はそのままです）",
                        destination.display()
                    ),
                    false,
                );
                true
            }
            Err(error) => {
                self.notify(
                    format!("バックアップを作成できませんでした。元の作品は変更していません: {error}"),
                    true,
                );
                false
            }
        }
    }
}

fn canonical_parent(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new(".")),
    )
    .ok()
}

/// Existing aliases are also rejected by no-replace publication. Compare
/// canonical parents and names to avoid recreating a missing active file
/// through a relative path or an ordinary Windows case alias.
fn same_destination(source: &Path, destination: &Path) -> bool {
    if source == destination {
        return true;
    }
    let (Some(a), Some(b)) = (source.file_name(), destination.file_name()) else {
        return false;
    };
    let same_name = if cfg!(windows) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    };
    same_name
        && canonical_parent(source)
            .zip(canonical_parent(destination))
            .is_some_and(|(a, b)| a == b)
}
