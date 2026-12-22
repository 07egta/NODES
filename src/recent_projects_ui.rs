//! Recent project menu backed by the existing transactional user settings.
//! Project files and their contents are never changed by this module.
use crate::ui_polish::{self, SettingsSnapshot};
use eframe::egui::{self, RichText};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const KEY: &str = "recent_projects_v1";
const LIMIT: usize = 12;
const MALFORMED_HISTORY: &str = "履歴を読み込めません。元の設定は変更していません。";

pub struct RecentProjects {
    paths: Vec<PathBuf>,
    persist: bool,
    malformed_on_load: bool,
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

fn parse(raw: &str) -> Result<Vec<PathBuf>, serde_json::Error> {
    serde_json::from_str::<Vec<String>>(raw)
        .map(|paths| paths.into_iter().map(PathBuf::from).collect())
}

impl RecentProjects {
    pub fn load(settings: &SettingsSnapshot, persist: bool) -> Self {
        Self::from_setting(settings.get(KEY).as_deref(), persist)
    }

    fn from_setting(raw: Option<&str>, persist: bool) -> Self {
        let parsed = raw.map(parse).transpose();
        let malformed_on_load = parsed.is_err();
        Self {
            paths: unique(parsed.ok().flatten().unwrap_or_default()),
            persist,
            malformed_on_load,
        }
    }

    pub fn record(&mut self, path: &Path) -> Result<(), String> {
        let path = absolute_path(path)?;
        self.mutate(|current| unique(std::iter::once(path).chain(current.iter().cloned())))
    }

    pub fn remove(&mut self, path: &Path) -> Result<(), String> {
        // Remove exactly the displayed row, not the current filesystem target
        // (which could have changed since this entry was recorded).
        self.mutate(|current| {
            current
                .iter()
                .filter(|candidate| candidate.as_path() != path)
                .cloned()
                .collect()
        })
    }

    pub fn clear(&mut self) -> Result<(), String> {
        self.mutate(|_| Vec::new())
    }

    fn mutate(&mut self, change: impl FnOnce(&[PathBuf]) -> Vec<PathBuf>) -> Result<(), String> {
        if self.persist {
            // Another window may have updated or removed rows since startup.
            // Apply this operation to its latest saved list, not our cache.
            let next = ui_polish::update_setting_value(KEY, |raw| {
                // A stale window must not rewrite a key it cannot interpret.
                // The menu can display an empty history on startup, but writing
                // requires a valid stored array (or an absent key).
                let paths = raw.map(parse).transpose().map_err(
                    |_| "最近開いた作品の履歴を読み込めないため、元の設定は変更していません。",
                )?;
                let current = unique(paths.unwrap_or_default());
                let next = change(&current);
                let value = (next != current).then(|| Self::encode(&next)).transpose()?;
                Ok((value, next))
            })?;
            self.paths = next;
        } else {
            // Screenshot and headless UI fixtures must not write the
            // user's actual recent-project history.
            let next = change(&self.paths);
            self.replace_with(next, |_| Ok(()))?;
        }
        self.malformed_on_load = false;
        Ok(())
    }

    fn encode(paths: &[PathBuf]) -> Result<String, String> {
        let values = paths
            .iter()
            .map(|path| path.to_str().ok_or("作品パスを保存できません。"))
            .collect::<Result<Vec<_>, _>>()?;
        serde_json::to_string(&values).map_err(|e| e.to_string())
    }

    fn replace_with(
        &mut self,
        next: Vec<PathBuf>,
        write: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.paths == next {
            return Ok(());
        }
        let value = Self::encode(&next)?;
        write(&format!("{KEY}={value}"))?;
        // A failed settings write leaves the previous menu intact.
        self.paths = next;
        Ok(())
    }

    pub fn menu(&self, ui: &mut egui::Ui) -> Option<Action> {
        if self.paths.is_empty() {
            if self.malformed_on_load {
                ui.label(MALFORMED_HISTORY);
            } else {
                ui.label("最近開いた作品はありません");
            }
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
                    RichText::new(format!("欠落：{}. {}", index + 1, name)).weak()
                };
                // Bound the name button and reserve room for history removal.
                // The full name and path remain available even when truncated.
                let remove_width = 56.;
                let height = ui.spacing().interact_size.y;
                let available = ui.available_width().min(360.);
                let spacing = ui.spacing().item_spacing.x;
                let width = (available - remove_width - spacing).max(1.);
                let open = ui
                    .add_enabled_ui(exists, |ui| {
                        ui.add_sized([width, height], egui::Button::new(label).truncate())
                    })
                    .inner;
                let unavailable = format!("作品ファイルが見つかりません。\n{full_path}");
                if open
                    .on_hover_text(&full_path)
                    .on_disabled_hover_text(unavailable)
                    .clicked()
                {
                    action = Some(Action::Open(path.clone()));
                }
                if ui
                    .add_sized([remove_width, height], egui::Button::new("除去"))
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
            // The clock alone is too coarse on Windows: parallel tests can read the same tick.
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let stamp = format!(
                "{stamp}-{}",
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            );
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
    fn recent_projects_moved_file_keeps_old_row_until_explicit_removal() {
        let scratch = Scratch::new();
        let original = scratch.file("移動前.morph");
        let destination = absolute_path(&scratch.0.join("移動後.morph")).unwrap();
        let mut history = RecentProjects::from_setting(None, false);
        history.record(&original).unwrap();

        std::fs::rename(&original, &destination).unwrap();
        assert!(!original.is_file());
        assert!(destination.is_file());
        assert_eq!(history.paths, vec![original.clone()]);

        // A successful open at the new location creates its own history row.
        history.record(&destination).unwrap();
        history.record(&destination).unwrap();
        assert_eq!(history.paths, vec![destination.clone(), original.clone()]);
        history.remove(&original).unwrap();
        assert_eq!(history.paths, vec![destination.clone()]);
        history.clear().unwrap();
        assert!(history.paths.is_empty());
        assert!(!original.exists());
        assert_eq!(std::fs::read(&destination).unwrap(), b"fixture project");
    }

    #[test]
    fn recent_projects_long_names_keep_full_distinct_paths() {
        let scratch = Scratch::new();
        let name = format!("{}作品.morph", "long_name_".repeat(8));
        let first = scratch.file(&name);
        let other_dir = scratch.0.join("other");
        std::fs::create_dir(&other_dir).unwrap();
        let second = absolute_path(&other_dir.join(&name)).unwrap();
        std::fs::write(&second, b"another fixture").unwrap();

        let mut history = RecentProjects::from_setting(None, false);
        let mut line = String::new();
        history
            .replace_with(vec![first.clone(), second.clone()], |value| {
                line = value.to_owned();
                Ok(())
            })
            .unwrap();
        let value = line.strip_prefix("recent_projects_v1=").unwrap();
        let mut loaded = RecentProjects::from_setting(Some(value), false);
        assert_eq!(loaded.paths, vec![first.clone(), second.clone()]);
        assert_eq!(loaded.paths[0].file_name(), loaded.paths[1].file_name());
        loaded.remove(&first).unwrap();
        assert_eq!(loaded.paths, vec![second.clone()]);
        assert_eq!(std::fs::read(&first).unwrap(), b"fixture project");
        assert_eq!(std::fs::read(&second).unwrap(), b"another fixture");
    }

    #[test]
    fn recent_projects_long_missing_row_keeps_remove_clickable() {
        let scratch = Scratch::new();
        let name = format!("{}作品.morph", "long_name_".repeat(8));
        let missing = absolute_path(&scratch.0.join(name)).unwrap();
        let mut history = RecentProjects::from_setting(None, false);
        history.record(&missing).unwrap();
        let ctx = egui::Context::default();

        let frame = |events: Vec<egui::Event>| {
            let mut action = None;
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(340., 240.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        action = history.menu(ui);
                    });
                },
            );
            (output, action)
        };

        fn remove_center(shape: &egui::Shape) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == "除去" => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(remove_center),
                _ => None,
            }
        }

        let (output, action) = frame(vec![]);
        assert!(action.is_none());
        let pos = output
            .shapes
            .iter()
            .find_map(|shape| {
                remove_center(&shape.shape).filter(|pos| shape.clip_rect.contains(*pos))
            })
            .expect("long missing row must expose a visible remove button");
        assert!((0.0..340.0).contains(&pos.x));
        let _ = frame(vec![egui::Event::PointerMoved(pos)]);
        let press = |pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = frame(vec![press(true)]);
        let (_, action) = frame(vec![press(false)]);
        assert!(matches!(action, Some(Action::Remove(path)) if path == missing));
        assert_eq!(history.paths, vec![missing]);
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

    #[test]
    fn recent_projects_real_settings_roundtrip() {
        // Exercise the production settings API in a separate process, with
        // both platform-specific profile locations isolated from real data.
        const PROFILE: &str = "NODES_RECENT_PROJECTS_TEST_PROFILE";
        if let Some(profile) = std::env::var_os(PROFILE) {
            let root = PathBuf::from(profile);
            assert!(root.join("recent-fixture-marker").is_file());
            let expected = if cfg!(windows) {
                root.join("NODES/settings.txt")
            } else {
                root.join("morphlet/settings.txt")
            };
            assert_eq!(
                ui_polish::settings_path().as_deref(),
                Some(expected.as_path())
            );
            assert!(!expected.exists());
            let first = root.join("作品.morph");
            let second = root.join("移動済み.morph");
            std::fs::write(&first, b"original").unwrap();
            ui_polish::save_setting_line("fixture_unrelated=keep").unwrap();
            let mut history = RecentProjects::load(&SettingsSnapshot::load(), true);
            history.record(&first).unwrap();
            history.record(&second).unwrap();
            let mut reopened = RecentProjects::load(&SettingsSnapshot::load(), true);
            assert_eq!(reopened.paths, vec![second.clone(), first.clone()]);
            reopened.remove(&second).unwrap();
            assert_eq!(
                RecentProjects::load(&SettingsSnapshot::load(), false).paths,
                vec![first.clone()]
            );
            reopened.clear().unwrap();
            let saved = SettingsSnapshot::load();
            assert!(RecentProjects::load(&saved, false).paths.is_empty());
            assert_eq!(saved.get("fixture_unrelated").as_deref(), Some("keep"));
            assert_eq!(std::fs::read(first).unwrap(), b"original");
            return;
        }
        let scratch = Scratch::new();
        std::fs::write(scratch.0.join("recent-fixture-marker"), b"isolated").unwrap();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "recent_projects_ui::tests::recent_projects_real_settings_roundtrip",
                "--nocapture",
            ])
            .env(PROFILE, &scratch.0)
            .env("LOCALAPPDATA", &scratch.0)
            .env("XDG_DATA_HOME", &scratch.0)
            .output()
            .unwrap();
        assert!(
            child.status.success(),
            "child test failed: {}\n{}",
            String::from_utf8_lossy(&child.stdout),
            String::from_utf8_lossy(&child.stderr)
        );
        let expected = if cfg!(windows) {
            scratch.0.join("NODES/settings.txt")
        } else {
            scratch.0.join("morphlet/settings.txt")
        };
        // A zero-test child invocation must not count as success.
        let saved = std::fs::read_to_string(expected).unwrap();
        assert!(saved.lines().any(|line| line == "recent_projects_v1=[]"));
        assert!(saved.lines().any(|line| line == "fixture_unrelated=keep"));
    }

    #[test]
    fn recent_project_operations_rebase_on_latest_other_window_settings() {
        const PROFILE: &str = "NODES_RECENT_REBASE_TEST_PROFILE";
        if let Some(profile) = std::env::var_os(PROFILE) {
            let root = PathBuf::from(profile);
            assert_eq!(
                std::fs::read(root.join("recent-rebase-marker")).unwrap(),
                b"isolated"
            );
            let expected = if cfg!(windows) {
                root.join("NODES/settings.txt")
            } else {
                root.join("morphlet/settings.txt")
            };
            assert_eq!(
                ui_polish::settings_path().as_deref(),
                Some(expected.as_path())
            );
            assert!(!expected.exists());

            let [seed, a, b, c] = ["最初.morph", "作品 A.morph", "作品 B.morph", "作品 C.morph"]
                .map(|name| {
                    let path = root.join(name);
                    let document =
                        nodes::persistence::Project::new(name, nodes::model::Graph::default());
                    nodes::persistence::save(&path, &document).unwrap();
                    path
                });
            let original = [&seed, &a, &b, &c].map(|path| std::fs::read(path).unwrap());
            let load = || RecentProjects::load(&SettingsSnapshot::load(), true);
            ui_polish::save_setting_line("fixture_unrelated=keep").unwrap();
            load().record(&seed).unwrap();
            let mut first = load();
            let mut second = load();

            first.record(&a).unwrap();
            second.record(&b).unwrap();
            assert_eq!(load().paths, [b.clone(), a.clone(), seed.clone()]);
            first.remove(&a).unwrap();
            assert_eq!(load().paths, [b.clone(), seed.clone()]);
            second.record(&c).unwrap();
            assert_eq!(load().paths, [c.clone(), b.clone(), seed.clone()]);
            first.clear().unwrap();
            assert!(load().paths.is_empty());
            second.record(&a).unwrap();
            assert_eq!(load().paths.as_slice(), std::slice::from_ref(&a));
            assert_eq!(
                [&seed, &a, &b, &c].map(|path| std::fs::read(path).unwrap()),
                original
            );
            assert_eq!(
                SettingsSnapshot::load().get("fixture_unrelated").as_deref(),
                Some("keep")
            );
            return;
        }

        let scratch = Scratch::new();
        std::fs::write(scratch.0.join("recent-rebase-marker"), b"isolated").unwrap();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "recent_projects_ui::tests::recent_project_operations_rebase_on_latest_other_window_settings",
                "--nocapture",
            ])
            .env(PROFILE, &scratch.0)
            .env("LOCALAPPDATA", &scratch.0)
            .env("XDG_DATA_HOME", &scratch.0)
            .output()
            .unwrap();
        assert!(
            child.status.success(),
            "child test failed: {}\n{}",
            String::from_utf8_lossy(&child.stdout),
            String::from_utf8_lossy(&child.stderr),
        );
        let expected = if cfg!(windows) {
            scratch.0.join("NODES/settings.txt")
        } else {
            scratch.0.join("morphlet/settings.txt")
        };
        // A zero-test subprocess cannot claim success.
        let saved = std::fs::read_to_string(expected).unwrap();
        assert!(
            saved.lines().any(
                |line| line.starts_with("recent_projects_v1=") && line.contains("作品 A.morph")
            )
        );
        assert!(saved.lines().any(|line| line == "fixture_unrelated=keep"));
    }

    #[test]
    fn recent_menu_distinguishes_corrupt_history_from_empty_history() {
        fn painted_label(shape: &egui::Shape, label: &str) -> bool {
            match shape {
                egui::Shape::Text(text) => text.galley.text() == label,
                egui::Shape::Vec(children) => {
                    children.iter().any(|child| painted_label(child, label))
                }
                _ => false,
            }
        }
        let empty_label = "最近開いた作品はありません";
        for (raw, label, absent) in [
            (None, empty_label, MALFORMED_HISTORY),
            (Some("[]"), empty_label, MALFORMED_HISTORY),
            (Some("[42]"), MALFORMED_HISTORY, empty_label),
        ] {
            let history = RecentProjects::from_setting(raw, false);
            let ctx = egui::Context::default();
            let out = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    assert!(history.menu(ui).is_none());
                });
            });
            assert!(
                out.shapes.iter().any(|s| painted_label(&s.shape, label)),
                "{label}"
            );
            assert!(
                !out.shapes.iter().any(|s| painted_label(&s.shape, absent)),
                "{absent}"
            );
            assert!(
                !out.shapes
                    .iter()
                    .any(|s| painted_label(&s.shape, "履歴をすべて消去"))
            );
        }
    }

    #[test]
    fn recent_malformed_json_preserves_raw_history_and_stale_menus() {
        const PROFILE: &str = "NODES_RECENT_JSON_AUDIT_PROFILE";
        if let Some(profile) = std::env::var_os(PROFILE) {
            let root = PathBuf::from(profile);
            assert_eq!(
                std::fs::read(root.join("json-audit-marker")).unwrap(),
                b"isolated"
            );
            let path = ui_polish::settings_path().unwrap();
            assert!(path.starts_with(&root));
            let first = root.join("旧作品.morph");
            let second = root.join("新作品.morph");
            std::fs::write(&first, b"project A").unwrap();
            std::fs::write(&second, b"project B").unwrap();
            ui_polish::save_setting_line("unrelated=keep").unwrap();
            let load = || RecentProjects::load(&SettingsSnapshot::load(), true);
            let encoded = serde_json::to_string(&first).unwrap();
            for (kind, malformed) in [
                ("syntax", format!("[{encoded},")),
                ("shape", format!("[{encoded},42]")),
            ] {
                load().clear().unwrap();
                load().record(&first).unwrap();
                let mut stale_remove = load();
                let mut stale_clear = load();
                let mut stale_record = load();
                let broken = format!("unrelated=keep\r\n{KEY}={malformed}\r\n");
                std::fs::write(&path, &broken).unwrap();
                let (snapshot, warning) = SettingsSnapshot::load_with_warning();
                assert!(warning.is_none());
                let cold = load();
                assert!(cold.malformed_on_load && cold.paths.is_empty());
                assert_eq!(snapshot.get(KEY).as_deref(), Some(malformed.as_str()));

                for error in [
                    stale_remove.remove(&first).unwrap_err(),
                    stale_clear.clear().unwrap_err(),
                    stale_record.record(&second).unwrap_err(),
                ] {
                    assert!(error.contains("元の設定は変更していません"), "{error}");
                }
                for stale in [&stale_remove, &stale_clear, &stale_record] {
                    assert_eq!(stale.paths.as_slice(), std::slice::from_ref(&first));
                }
                assert_eq!(std::fs::read(&path).unwrap(), broken.as_bytes(), "{kind}");
                ui_polish::save_setting_line(&format!("{KEY}=[{encoded}]")).unwrap();
                stale_record.record(&second).unwrap();
                assert_eq!(stale_record.paths, [second.clone(), first.clone()]);
                assert!(!stale_record.malformed_on_load);
                assert_eq!(
                    SettingsSnapshot::load().get("unrelated").as_deref(),
                    Some("keep")
                );
            }
            assert_eq!(std::fs::read(&first).unwrap(), b"project A");
            assert_eq!(std::fs::read(&second).unwrap(), b"project B");
            std::fs::write(root.join("json-audit-passed"), b"yes").unwrap();
            return;
        }
        let scratch = Scratch::new();
        std::fs::write(scratch.0.join("json-audit-marker"), b"isolated").unwrap();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "recent_projects_ui::tests::recent_malformed_json_preserves_raw_history_and_stale_menus",
                "--nocapture",
            ])
            .env(PROFILE, &scratch.0)
            .env("LOCALAPPDATA", &scratch.0)
            .env("XDG_DATA_HOME", &scratch.0)
            .output()
            .unwrap();
        assert!(
            child.status.success(),
            "{}",
            String::from_utf8_lossy(&child.stderr)
        );
        print!("{}", String::from_utf8_lossy(&child.stdout));
        assert_eq!(
            std::fs::read(scratch.0.join("json-audit-passed")).unwrap(),
            b"yes"
        );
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
