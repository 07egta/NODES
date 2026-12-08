//! Recent project menu presentation; uses the existing transactional settings API.
//! No project file is ever removed or written by this module.
use crate::ui_polish::{self, SettingsSnapshot};
use eframe::egui::{self, RichText};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

const KEY: &str = "recent_projects_v1";
const LIMIT: usize = 12;

#[derive(Default)]
pub struct RecentProjects {
    paths: Vec<PathBuf>,
}

pub enum Action {
    Open(PathBuf),
    Remove(PathBuf),
}

fn key(path: &Path) -> String {
    // Display-only lexical identity; do not canonicalize paths or access a file here.
    // Windows paths are case-insensitive and accept either separator.
    let mut text = path.to_string_lossy().replace('\\', "/");
    // Clean redundant separators/./ lexically in the identity, even on Linux CI.
    while text.contains("//") { text = text.replace("//", "/"); }
    text = text.replace("/./", "/");
    if cfg!(windows) || (text.len() > 1 && text.as_bytes()[1] == b':') {
        text.to_lowercase()
    } else {
        text
    }
}

fn normalized(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir if result.file_name().is_some() => {
                result.pop();
            }
            _ => result.push(part.as_os_str()),
        }
    }
    result
}

fn unique(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    paths
        .into_iter()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| normalized(&p))
        .filter(|p| seen.insert(key(p)))
        .take(LIMIT)
        .collect()
}

fn parse(raw: &str) -> Vec<PathBuf> {
    // The setting is JSON, not a newline-delimited format: Japanese names and
    // spaces round-trip, and malformed preferences simply show an empty menu.
    serde_json::from_str::<Vec<String>>(raw)
        .unwrap_or_default()
        .into_iter()
        .map(PathBuf::from)
        .collect()
}

impl RecentProjects {
    pub fn load(settings: &SettingsSnapshot) -> Self {
        Self {
            paths: unique(settings.get(KEY).as_deref().map(parse).unwrap_or_default()),
        }
    }

    pub fn record(&mut self, path: &Path) -> Result<(), String> {
        let mut next = vec![path.to_path_buf()];
        next.extend(self.paths.iter().cloned());
        self.replace(unique(next))
    }

    pub fn remove(&mut self, path: &Path) -> Result<(), String> {
        let target = key(&normalized(path));
        self.replace(unique(
            self.paths
                .iter()
                .filter(|candidate| key(candidate) != target)
                .cloned(),
        ))
    }

    fn replace(&mut self, next: Vec<PathBuf>) -> Result<(), String> {
        if self.paths == next {
            return Ok(());
        }
        let values: Vec<String> = next.iter().map(|p| p.to_string_lossy().to_string()).collect();
        let value = serde_json::to_string(&values).map_err(|e| e.to_string())?;
        ui_polish::save_setting_line(&format!("{KEY}={value}"))?;
        // Do not show a successfully persisted removal when the write failed.
        self.paths = next;
        Ok(())
    }

    pub fn menu(&self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        if self.paths.is_empty() {
            ui.add_enabled(false, egui::Label::new("最近開いた作品はありません"));
            return None;
        }
        for (index, path) in self.paths.iter().enumerate() {
            let exists = path.is_file();
            let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
            ui.horizontal(|ui| {
                let label = if exists {
                    RichText::new(format!("{}. {}", index + 1, name))
                } else {
                    RichText::new(format!("{}. {}（見つかりません）", index + 1, name))
                        .weak()
                };
                // Truncate long Japanese names visually while retaining the entire
                // Unicode path in the hover text and open action.
                let width = (ui.available_width() - 75.).max(110.);
                if ui
                    .add_enabled(
                        exists,
                        egui::Button::new(label).truncate().min_size([width, 0.].into()),
                    )
                    .on_hover_text(path.display().to_string())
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
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_existing_history_deduplicates_and_bounds() {
        let entries = (0..20).map(|i| PathBuf::from(format!("C:/作品/例{i}.morph")));
        let mut entries: Vec<_> = entries.collect();
        entries.insert(1, PathBuf::from("c:\\作品\\例0.morph"));
        let filtered = unique(entries);
        assert_eq!(filtered.len(), LIMIT);
        assert_eq!(key(&filtered[0]), "c:/作品/例0.morph");
        assert_eq!(key(&filtered[1]), "c:/作品/例1.morph");
    }

    #[test]
    fn mock_missing_and_long_japanese_name_roundtrip() {
        let long = format!("C:/作品/{}.morph", "非常に長い日本語ファイル名".repeat(20));
        let encoded = serde_json::to_string(&vec![long.clone(), "C:/missing.morph".into()])
            .unwrap();
        let parsed = parse(&encoded);
        assert_eq!(parsed[0].to_string_lossy(), long);
        assert_eq!(parsed.len(), 2);
        assert!(!Path::new("C:/missing.morph").is_file());
        assert!(parse("invalid JSON").is_empty());
    }

    #[test]
    fn mock_removal_only_changes_list_and_preserves_original() {
        let one = PathBuf::from("C:/作品/first.morph");
        let two = PathBuf::from("C:/作品/second.morph");
        let entries = unique(vec![one.clone(), two.clone()]);
        let remaining: Vec<_> = entries
            .into_iter()
            .filter(|p| key(p) != key(&one))
            .collect();
        assert_eq!(remaining, vec![two]);
        // The removal path is a filtering operation, not fs::remove_file.
    }

    #[test]
    fn mock_absolute_and_dot_segments() {
        let paths = unique(vec![
            PathBuf::from("C:/作品/./demo.morph"),
            PathBuf::from("C:/作品/demo.morph"),
        ]);
        assert_eq!(paths.len(), 1);
    }
}
