//! Recent project menu backed by the existing transactional user settings.
//! Project files and their contents are never changed by this module.
use crate::ui_polish::{self, SettingsSnapshot};
use eframe::egui::{self, RichText};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const KEY: &str = "recent_projects_v1";
const LIMIT: usize = 12;

pub struct RecentProjects {
    paths: Vec<PathBuf>,
    persist: bool,
}

pub enum Action {
    Open(PathBuf),
    Remove(PathBuf),
    Clear,
}

fn absolute_path(path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() {
        return Err("空の作品パスです。".into());
    }
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    if path.to_str().is_none() {
        return Err("作品パスを設定に保存できる文字列に変換できません。".into());
    }
    Ok(path)
}

fn identity(path: &Path) -> PathBuf {
    // Resolve aliases only for comparison. Never open a rewritten target:
    // lexical ".." removal can change the meaning of a symlink on Unix.
    // Existing Windows files use their filesystem-normalized identity.
    // Missing/inaccessible entries keep their absolute path.
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn unique(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    paths
        .into_iter()
        .filter_map(|path| absolute_path(&path).ok())
        .filter(|path| seen.insert(identity(path)))
        .take(LIMIT)
        .collect()
}

fn parse(raw: &str) -> Vec<PathBuf> {
    serde_json::from_str::<Vec<String>>(raw)
        .unwrap_or_default()
        .into_iter()
        .map(PathBuf::from)
        .collect()
}

impl RecentProjects {
    pub fn load(settings: &SettingsSnapshot, persist: bool) -> Self {
        Self::from_setting(settings.get(KEY).as_deref(), persist)
    }

    fn from_setting(raw: Option<&str>, persist: bool) -> Self {
        Self {
            paths: unique(raw.map(parse).unwrap_or_default()),
            persist,
        }
    }

    pub fn record(&mut self, path: &Path) -> Result<(), String> {
        let path = absolute_path(path)?;
        let next = unique(std::iter::once(path).chain(self.paths.iter().cloned()));
        self.replace(next)
    }

    pub fn remove(&mut self, path: &Path) -> Result<(), String> {
        // Remove exactly the displayed row, not the current filesystem target
        // (which could have changed since this entry was recorded).
        let next = self
            .paths
            .iter()
            .filter(|candidate| candidate.as_path() != path)
            .cloned()
            .collect();
        self.replace(next)
    }

    pub fn clear(&mut self) -> Result<(), String> {
        self.replace(Vec::new())
    }

    fn replace(&mut self, next: Vec<PathBuf>) -> Result<(), String> {
        let persist = self.persist;
        self.replace_with(next, |line| {
            if persist {
                ui_polish::save_setting_line(line)
            } else {
                // Screenshot and headless UI fixtures must not write the
                // user's actual recent-project history.
                Ok(())
            }
        })
    }

    fn replace_with(
        &mut self,
        next: Vec<PathBuf>,
        write: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.paths == next {
            return Ok(());
        }
        let values = next
            .iter()
            .map(|path| path.to_str().ok_or("作品パスを保存できません。"))
            .collect::<Result<Vec<_>, _>>()?;
        let value = serde_json::to_string(&values).map_err(|e| e.to_string())?;
        write(&format!("{KEY}={value}"))?;
        // A failed settings write leaves the previous menu intact.
        self.paths = next;
        Ok(())
    }

    pub fn menu(&self, ui: &mut egui::Ui) -> Option<Action> {
        if self.paths.is_empty() {
            ui.label("最近開いた作品はありません");
            return None;
        }
        let mut action = None;
        for (index, path) in self.paths.iter().enumerate() {
            let exists = path.is_file();
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy();
            let full_path = path.display().to_string();
            ui.horizontal(|ui| {
                let label = if exists {
                    RichText::new(format!("{}. {}", index + 1, name))
                } else {
                    RichText::new(format!("{}. {}（見つかりません）", index + 1, name)).weak()
                };
                let width = (ui.available_width() - 75.).max(110.);
                if ui
                    .add_enabled(
                        exists,
                        egui::Button::new(label).truncate().min_size([width, 0.].into()),
                    )
                    .on_hover_text(&full_path)
                    .on_disabled_hover_text(&full_path)
                    .clicked()
                {
                    action = Some(Action::Open(path.clone()));
                }
                if ui
                    .button("除去")
                    .on_hover_text("履歴一覧からのみ除去します。作品ファイルは削除しません")
                    .clicked()
                {
                    action = Some(Action::Remove(path.clone()));
                }
            });
        }
        ui.separator();
        if ui
            .button("履歴をすべて消去")
            .on_hover_text("履歴のみ消去します。作品ファイルは削除しません")
            .clicked()
        {
            action = Some(Action::Clear);
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "nodes-recent-projects-{}-{stamp}",
                std::process::id()
            ));
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, b"fixture project").unwrap();
            absolute_path(&path).unwrap()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn recent_projects_reorders_deduplicates_and_bounds() {
        let scratch = Scratch::new();
        let mut history = RecentProjects::from_setting(None, false);
        let files: Vec<_> = (0..20)
            .map(|i| scratch.file(&format!("作品{i}.morph")))
            .collect();
        for path in &files {
            history.record(path).unwrap();
        }
        assert_eq!(history.paths.len(), LIMIT);
        assert_eq!(history.paths[0], files[19]);
        let alias = scratch.0.join(".").join("作品18.morph");
        history.record(&alias).unwrap();
        assert_eq!(history.paths[0], files[18]);
        assert_eq!(history.paths[1], files[19]);
        assert_eq!(history.paths.len(), LIMIT);
    }

    #[test]
    fn recent_projects_japanese_missing_and_settings_roundtrip() {
        let scratch = Scratch::new();
        let file = scratch.file("作品 日本語 = 例.morph");
        let missing = scratch.0.join("存在しない作品.morph");
        let mut history = RecentProjects::from_setting(None, false);
        let mut line = String::new();
        history
            .replace_with(vec![file.clone(), missing.clone()], |value| {
                line = value.to_owned();
                Ok(())
            })
            .unwrap();
        let value = line.strip_prefix("recent_projects_v1=").unwrap();
        let loaded = RecentProjects::from_setting(Some(value), false);
        assert_eq!(loaded.paths, vec![file.clone(), missing.clone()]);
        assert!(file.is_file());
        assert!(!missing.is_file());
        assert!(
            RecentProjects::from_setting(Some("invalid JSON"), false)
                .paths
                .is_empty()
        );
        let duplicate = serde_json::to_string(&vec![file.clone(), file.clone()]).unwrap();
        let loaded = RecentProjects::from_setting(Some(&duplicate), false);
        assert_eq!(loaded.paths, vec![file]);
    }

    #[test]
    fn recent_projects_remove_and_clear_preserve_actual_files() {
        let scratch = Scratch::new();
        let first = scratch.file("最初.morph");
        let second = scratch.file("次.morph");
        let missing = scratch.0.join("欠落.morph");
        let mut history = RecentProjects::from_setting(None, false);
        for path in [&first, &second, &missing] {
            history.record(path).unwrap();
        }
        history.remove(&missing).unwrap();
        history.remove(&first).unwrap();
        assert_eq!(history.paths, vec![second.clone()]);
        assert_eq!(std::fs::read(&first).unwrap(), b"fixture project");
        history.clear().unwrap();
        assert!(history.paths.is_empty());
        assert_eq!(std::fs::read(&second).unwrap(), b"fixture project");
        assert_eq!(std::fs::read(&first).unwrap(), b"fixture project");
    }

    #[test]
    fn recent_projects_failed_setting_write_preserves_history() {
        let scratch = Scratch::new();
        let file = scratch.file("作品.morph");
        let mut history = RecentProjects::from_setting(None, false);
        history.record(&file).unwrap();
        let result = history.replace_with(Vec::new(), |_| Err("write failed".into()));
        assert_eq!(result, Err("write failed".into()));
        assert_eq!(history.paths, vec![file]);
        history
            .replace_with(history.paths.clone(), |_| panic!("no-op must not write"))
            .unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn recent_projects_windows_existing_path_case_alias() {
        let scratch = Scratch::new();
        let file = scratch.file("Demo.morph");
        let alias = scratch.0.join("demo.morph");
        // NTFS also supports case-sensitive directories. Only assert an alias
        // when the filesystem actually reports the same existing file.
        if !alias.is_file() {
            return;
        }
        let mut history = RecentProjects::from_setting(None, false);
        history.record(&file).unwrap();
        history.record(&alias).unwrap();
        assert_eq!(history.paths.len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn recent_projects_unix_does_not_rewrite_symlink_parent() {
        let scratch = Scratch::new();
        let nested = scratch.0.join("nested");
        std::fs::create_dir_all(nested.join("child")).unwrap();
        let actual = nested.join("作品.morph");
        std::fs::write(&actual, b"actual").unwrap();
        std::os::unix::fs::symlink(nested.join("child"), scratch.0.join("link")).unwrap();
        let alias = scratch.0.join("link/../作品.morph");
        let mut history = RecentProjects::from_setting(None, false);
        history.record(&actual).unwrap();
        history.record(&alias).unwrap();
        assert_eq!(history.paths.len(), 1);
        assert_eq!(std::fs::read(&history.paths[0]).unwrap(), b"actual");
    }
}
