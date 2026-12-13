//! Recent project menu backed by the existing transactional user settings.
//! Project files and their contents are never changed by this module.
use crate::ui_polish::{self, SettingsSnapshot};
use eframe::egui::{self, RichText};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use unicode_segmentation::UnicodeSegmentation;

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

// Duplicate basenames need the first folder that actually distinguishes
// each file, even if both immediate parents have the same name.
fn folder_hint(path: &Path, paths: &[PathBuf]) -> Option<PathBuf> {
    let parent = path.parent()?;
    let shared = paths
        .iter()
        .filter(|other| other.as_path() != path && other.file_name() == path.file_name())
        .filter_map(|other| other.parent())
        .map(|other| {
            parent
                .components()
                .rev()
                .zip(other.components().rev())
                .take_while(|(a, b)| a == b)
                .count()
        })
        .max()?;
    let skip = parent.components().count().saturating_sub(shared + 1);
    Some(parent.components().skip(skip).collect())
}

// Keep filenames on one line and make direction controls visible. Quote a
// literal token opener too, so a name containing "[U+200E]" remains distinct
// from a name containing the actual mark. Never use these labels for actions.
fn path_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for (i, c) in raw.char_indices() {
        if c.is_control()
            || matches!(c, '\u{061C}' | '\u{200B}' | '\u{200E}' | '\u{200F}'
                | '\u{2028}'..='\u{202E}' | '\u{2060}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
            || (c == '[' && raw[i..].starts_with("[U+"))
        {
            out.push_str(&format!("[U+{:04X}]", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

// An end ellipsis can hide the only difference between two long folder
// names. Shorten the shared prefix instead; leave the full tooltip intact.
fn row_text(ui: &egui::Ui, width: f32, prefix: &str, label: &str, others: &[String]) -> String {
    let full = format!("{prefix}{}", path_text(label));
    let branches: Vec<_> = others
        .iter()
        .filter(|other| other.as_str() != label)
        .map(|other| {
            label
                .graphemes(true)
                .zip(other.graphemes(true))
                .take_while(|(a, b)| a == b)
                .count()
        })
        .collect();
    let shared = branches.iter().copied().max().unwrap_or_default();
    if shared < 8 {
        return full;
    }
    let galley = egui::WidgetText::from(full.as_str()).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        (width - 2. * ui.spacing().button_padding.x).max(1.),
        egui::TextStyle::Button,
    );
    if !galley.elided {
        return full;
    }
    // Preserve earlier branch points too: A/B groups may both have the
    // same pair of suffixes. Keep combining marks and joiner sequences with their base.
    let skip = shared.min(label.graphemes(true).count().saturating_sub(4));
    let mut short = String::new();
    let mut gap = false;
    for (i, cluster) in label.graphemes(true).enumerate() {
        if i < 4 || i >= skip || branches.iter().any(|&at| i == at || i == at + 1) {
            if gap {
                short.push('…');
                gap = false;
            }
            short.push_str(cluster);
        } else {
            gap = true;
        }
    }
    format!("{prefix}{}", path_text(&short))
}

fn path_help(response: egui::Response, message: &str, keyboard_tip: bool) -> egui::Response {
    // A keyboard-focused button needs the same information as a hovered one,
    // without making the full path part of the menu's minimum width.
    if keyboard_tip && response.has_focus() {
        egui::Tooltip::for_widget(&response).show(|ui| path_label(ui, message));
        response
    } else if keyboard_tip {
        response
    } else {
        response.on_hover_ui(|ui| path_label(ui, message))
    }
}

fn path_label(ui: &mut egui::Ui, message: &str) {
    // Wrap inside the viewport, using the extra width only for deep paths.
    let bounds = ui.ctx().content_rect().size() - egui::vec2(20., 20.);
    let mut width = ui.spacing().tooltip_width.min(bounds.x).max(1.);
    let layout = |width| {
        egui::WidgetText::from(message).into_galley(
            ui,
            Some(egui::TextWrapMode::Wrap),
            width,
            egui::TextStyle::Body,
        )
    };
    if width < bounds.x && layout(width).size().y > bounds.y {
        width = bounds.x;
    }
    // If even the full width is insufficient, preserve the action warning
    // and filename instead of silently chopping off the end of the path.
    let short;
    let label = if layout(width).size().y > bounds.y {
        // Keep a gap, even for unusually wide grapheme clusters.
        let count = message.graphemes(true).count();
        let keep = (count / 3).min(180);
        let first: String = message.graphemes(true).take(keep).collect();
        let last: String = message.graphemes(true).skip(count - keep).collect();
        short = format!("{first}…（中略）…{last}");
        short.as_str()
    } else {
        message
    };
    ui.set_max_width(width);
    ui.add(egui::Label::new(label).wrap());
}

// egui treats Enter/Space on a focused button as a click even when the
// app shortcut dispatcher is blocked by an IME session. Keep preedit state
// only while this particular submenu is being drawn on successive frames.
fn menu_ime_blocked(ui: &egui::Ui) -> bool {
    let id = ui.make_persistent_id("recent_ime");
    let frame = ui.ctx().cumulative_frame_nr();
    let mut composing = ui.data(|d| {
        d.get_temp::<u64>(id)
            .is_some_and(|seen| frame.saturating_sub(seen) <= 1)
    });
    let blocked = ui.input(|i| {
        if !i.focused {
            composing = false;
            return true;
        }
        let mut changed = false;
        for e in &i.events {
            if let egui::Event::Ime(ime) = e {
                changed = true;
                match ime {
                    egui::ImeEvent::Preedit(text) => composing = !text.is_empty(),
                    egui::ImeEvent::Commit(_) | egui::ImeEvent::Disabled => composing = false,
                    egui::ImeEvent::Enabled => {}
                }
            }
        }
        changed || composing
    });
    ui.data_mut(|d| {
        if composing {
            d.insert_temp(id, frame);
        } else {
            d.remove::<u64>(id);
        }
    });
    blocked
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

    pub fn menu(&self, ui: &mut egui::Ui, app_ime_blocked: bool) -> Option<Action> {
        if self.paths.is_empty() {
            ui.label("最近開いた作品はありません");
            return None;
        }
        // Preedit may have begun in a text field before the submenu existed.
        let ime_blocked = menu_ime_blocked(ui);
        let block_activation = ime_blocked || app_ime_blocked;
        let activated = |r: egui::Response| {
            let visible = r.interact_rect.contains_rect(r.rect);
            // Focus can advance to a clipped control before the scroll offset
            // catches up, or the wheel can move a focused action out of view.
            if !visible && r.has_focus() && (r.gained_focus() || r.clicked()) {
                r.scroll_to_me_animation(None, egui::style::ScrollAnimation::none());
            }
            visible
                && r.clicked()
                && (!block_activation || r.clicked_by(egui::PointerButton::Primary))
        };
        // The main canvas uses an unfocused Tab to add a node. Give a
        // pointer-opened submenu a neutral starting point, never an action.
        if egui::containers::menu::is_in_menu(ui) {
            let hint = ui.add(
                egui::Label::new(RichText::new("Tab で保存場所を確認").small())
                    .sense(egui::Sense::focusable_noninteractive()),
            );
            if !ime_blocked
                && ui.is_enabled()
                && ui.memory(|mem| mem.allows_interaction(ui.layer_id()))
                && !ui.ctx().wants_keyboard_input()
                && !ui.will_parent_close()
                && ui.input(|i| !i.pointer.any_pressed() && !i.key_pressed(egui::Key::Escape))
            {
                hint.request_focus();
            }
        }
        // Bound the menu at larger UI scales. Avoid a focusable drag surface
        // before the first entry: Tab still goes straight to the first file.
        let spacing = ui.spacing();
        let row = spacing.interact_size.y + spacing.item_spacing.y;
        let room = (ui.ctx().content_rect().height()
            - ui.min_rect().height()
            - spacing.menu_margin.sum().y
            - 2. * spacing.item_spacing.y)
            .max(row);
        if row * (self.paths.len() + 1) as f32 + spacing.item_spacing.y * 2. > room {
            use egui::scroll_area::ScrollSource;
            return egui::ScrollArea::vertical()
                .scroll_source(ScrollSource::SCROLL_BAR | ScrollSource::MOUSE_WHEEL)
                .max_height(room)
                .show(ui, |ui| self.rows(ui, activated))
                .inner;
        }
        self.rows(ui, activated)
    }

    fn rows(
        &self,
        ui: &mut egui::Ui,
        activated: impl Fn(egui::Response) -> bool,
    ) -> Option<Action> {
        // A small popup can open under a stationary pointer. Show one
        // keyboard target until pointer input explicitly takes over.
        let id = ui.make_persistent_id("recent_keyboard_tip");
        let mode = ui.input(|i| {
            if i.key_pressed(egui::Key::Tab) {
                Some(true)
            } else if i.pointer.delta() != egui::Vec2::ZERO
                || i.pointer.any_pressed()
                || i.raw_scroll_delta != egui::Vec2::ZERO
            {
                Some(false)
            } else {
                None
            }
        });
        let keyboard_tip = ui.data_mut(|d| {
            if let Some(active) = mode {
                d.insert_temp(id, active);
            }
            d.get_temp::<bool>(id).unwrap_or_default()
        });
        // A hover tooltip may fully cover another row that still owns
        // keyboard focus. Inspect the previous frame, not this keypress.
        let activation = ui.input(|i| {
            i.events.iter().find_map(|event| match event {
                egui::Event::Key {
                    key: egui::Key::Enter | egui::Key::Space,
                    pressed: true,
                    repeat,
                    ..
                } => Some(*repeat),
                _ => None,
            })
        });
        let mut other_tip = false;
        let mut keyboard_action = false;
        let mut activated = |r: egui::Response| {
            if activation.is_some() && !keyboard_tip && !r.has_focus() {
                other_tip |= r.is_tooltip_open();
            }
            keyboard_action |= r.clicked() && !r.clicked_by(egui::PointerButton::Primary);
            activated(r)
        };
        let labels: Vec<_> = self
            .paths
            .iter()
            .map(|path| {
                let name = path
                    .file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy();
                match folder_hint(path, &self.paths) {
                    Some(folder) => format!("{} › {name}", folder.display()),
                    None => name.into_owned(),
                }
            })
            .collect();
        let mut action = None;
        for (index, path) in self.paths.iter().enumerate() {
            let exists = path.is_file();
            let full_path = path_text(&path.to_string_lossy());
            ui.horizontal(|ui| {
                // Bound the name button and reserve room for history removal.
                // The tooltip can use the full viewport width for long paths.
                let remove_width = 56.;
                let height = ui.spacing().interact_size.y;
                let available = ui.available_width().min(360.);
                let spacing = ui.spacing().item_spacing.x;
                let width = (available - remove_width - spacing).max(1.);
                let prefix = if exists {
                    format!("{}. ", index + 1)
                } else {
                    format!("欠落：{}. ", index + 1)
                };
                let label = RichText::new(row_text(ui, width, &prefix, &labels[index], &labels));
                let label = if exists { label } else { label.weak() };
                let open = ui
                    .add_enabled_ui(exists, |ui| {
                        ui.add_sized([width, height], egui::Button::new(label).truncate())
                    })
                    .inner;
                let unavailable = format!("作品ファイルが見つかりません。\n{full_path}");
                let open = if keyboard_tip {
                    open
                } else {
                    open.on_disabled_hover_ui(|ui| path_label(ui, &unavailable))
                };
                if activated(path_help(open, &full_path, keyboard_tip)) {
                    action = Some(Action::Open(path.clone()));
                }
                let remove = ui.add_sized([remove_width, height], egui::Button::new("除去"));
                let message =
                    format!("履歴一覧からのみ除去します。作品ファイルは削除しません\n{full_path}");
                if activated(path_help(remove, &message, keyboard_tip)) {
                    action = Some(Action::Remove(path.clone()));
                }
            });
        }
        ui.separator();
        if activated(path_help(
            ui.button("履歴をすべて消去"),
            "履歴のみ消去します。作品ファイルは削除しません",
            keyboard_tip,
        )) {
            action = Some(Action::Clear);
        }
        if let Some(held) = activation
            && (held || other_tip)
            && keyboard_action
        {
            // Re-expose the focused target; require a deliberate new press.
            ui.data_mut(|d| d.insert_temp(id, true));
            ui.ctx().request_repaint();
            return None;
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
                        action = history.menu(ui, false);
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

    #[test]
    fn recent_menu_disambiguates_long_japanese_basenames_before_enter() {
        use egui::{Event, Key, Modifiers, Pos2, Rect, Shape, ViewportId};
        let scratch = Scratch::new();
        let name = format!("{}作品.morph", "曲面の接続・確認用の試作".repeat(4));
        let mut history = RecentProjects::from_setting(None, false);
        for i in 0..LIMIT - 2 {
            history
                .record(&scratch.0.join(format!("旧版{i}")).join(&name))
                .unwrap();
        }
        for folder in ["学校用", "自宅用"] {
            let folder = format!("造形表現・共同制作プロジェクトの提出作品・{folder}");
            std::fs::create_dir_all(scratch.0.join(&folder).join("提出先")).unwrap();
            let p = scratch.file(&format!("{folder}/提出先/{name}"));
            history.record(&p).unwrap();
        }

        fn pos(o: &egui::FullOutput, text: &str) -> Pos2 {
            o.shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == text => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing {text}"))
        }
        let pointer = |pos, pressed| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        let press = |key| {
            [true, false]
                .map(|pressed| Event::Key {
                    key,
                    pressed,
                    physical_key: None,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
                .to_vec()
        };
        let original = history.paths.clone();
        // First and second entries are available, the remaining ten are missing.
        // Missing entries must contribute only their Remove button to Tab order.
        for (dpi, tabs, row) in [
            (1.5, 3, 1),
            (2., 3, 1),
            (1.5, 5, 2),
            (2., 14, 11),
            (2., 1, 0),
            (1.5, 1, 0),
            (2., 15, 11),
        ] {
            let ctx = egui::Context::default();
            let compact = tabs == 15;
            let zoom = if compact { 1.35 } else { 1. };
            let mode = if compact {
                crate::theme::Mode::HighContrast
            } else {
                crate::theme::Mode::Melt
            };
            crate::theme::configure(&ctx, mode);
            ctx.set_zoom_factor(zoom);
            let mut t = 0.;
            let inherited_preedit = std::cell::Cell::new(false);
            let mut frame = |events| {
                t += 0.08;
                let mut input = egui::RawInput {
                    focused: true,
                    time: Some(t),
                    screen_rect: Some(Rect::from_min_size(
                        Pos2::ZERO,
                        egui::vec2(800., 540.) / zoom,
                    )),
                    events,
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(dpi);
                let mut action = None;
                let o = ctx.run(input, |ctx| {
                    egui::TopBottomPanel::top("topbar")
                        .exact_height(44.)
                        .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 6)))
                        .show(ctx, |ui| {
                            ui.horizontal(|ui| {
                                ui.add_space(100.);
                                ui.menu_button("ファイル", |ui| {
                                    let _ = ui.button("新規作品");
                                    let _ = ui.button("開く");
                                    ui.menu_button("最近開いた作品", |ui| {
                                        action = history.menu(ui, inherited_preedit.get());
                                        if action.is_some() {
                                            ui.close();
                                        }
                                    });
                                    let _ = ui.button("複数出力のコピーを作成…（試験）");
                                });
                            });
                        });
                });
                (o, action)
            };
            frame(vec![]);
            let file = pos(&frame(vec![]).0, "ファイル");
            frame(pointer(file, true));
            frame(pointer(file, false));
            frame(vec![]);
            let recent = pos(&frame(vec![]).0, "最近開いた作品");
            frame(vec![Event::PointerMoved(recent)]);
            frame(vec![]);
            let initial = frame(vec![]).0;
            if compact {
                // Two open/remove pairs + ten missing rows + clear, in order.
                let clear_visible = |o: &egui::FullOutput| {
                    o.shapes.iter().any(|s| {
                        let Shape::Text(t) = &s.shape else {
                            return false;
                        };
                        t.galley.text() == "履歴をすべて消去"
                            && s.clip_rect
                                .contains_rect(Rect::from_min_size(t.pos, t.galley.size()))
                    })
                };
                assert!(!clear_visible(&initial));
                // Focus file 2, then let file 1's tooltip cover it. A fresh
                // Enter must reveal file 2, not open a now-hidden selection.
                for _ in 0..3 {
                    assert!(frame(press(Key::Tab)).1.is_none());
                }
                let first = initial
                    .shapes
                    .iter()
                    .find_map(|s| {
                        let Shape::Text(t) = &s.shape else {
                            return None;
                        };
                        t.galley
                            .text()
                            .starts_with("1. ")
                            .then(|| t.pos + t.galley.size() * 0.5)
                    })
                    .unwrap();
                let displays = |frame: &egui::FullOutput, path: &Path| {
                    frame.shapes.iter().any(|s| match &s.shape {
                        Shape::Text(t) => t.galley.text() == path.to_str().unwrap(),
                        _ => false,
                    })
                };
                frame(vec![Event::PointerMoved(first)]);
                for _ in 0..12 {
                    frame(vec![]);
                }
                assert!(displays(&frame(vec![]).0, &original[0]));
                let enter = press(Key::Enter);
                assert!(frame(vec![enter[0].clone()]).1.is_none());
                let mut held = enter[0].clone();
                if let Event::Key { repeat, .. } = &mut held {
                    *repeat = true;
                }
                assert!(frame(vec![held]).1.is_none());
                assert!(frame(vec![enter[1].clone()]).1.is_none());
                assert!(displays(&frame(vec![]).0, &original[1]));
                for _ in 3..tabs {
                    assert!(frame(press(Key::Tab)).1.is_none());
                }
                frame(vec![]);
                let visible = frame(vec![]).0;
                assert!(clear_visible(&visible));
                let point = pos(&visible, "履歴をすべて消去");
                frame(vec![
                    Event::PointerMoved(point),
                    Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0., 800.),
                        modifiers: Modifiers::NONE,
                    },
                ]);
                for _ in 0..4 {
                    frame(vec![]);
                }
                assert!(!clear_visible(&frame(vec![]).0));
                // A first Enter must only reveal the hidden focused control.
                assert!(frame(press(Key::Enter)).1.is_none());
                frame(vec![]);
                assert!(clear_visible(&frame(vec![]).0));
                assert!(matches!(frame(press(Key::Enter)).1, Some(Action::Clear)));
                assert_eq!(history.paths, original);
                continue;
            }
            // Check actually laid out glyphs, not the untruncated source text.
            for label in ["学校用", "自宅用", "履歴をすべて消去"] {
                assert!(
                    initial.shapes.iter().any(|s| {
                        let Shape::Text(t) = &s.shape else {
                            return false;
                        };
                        let shown: String = t
                            .galley
                            .rows
                            .iter()
                            .flat_map(|r| r.glyphs.iter().map(|g| g.chr))
                            .collect();
                        shown.contains(label)
                            && s.clip_rect
                                .contains_rect(Rect::from_min_size(t.pos, t.galley.size()))
                    }),
                    "missing visible {label} at {dpi}x"
                );
            }
            assert!(
                ctx.wants_keyboard_input(),
                "unfocused Tab would open the node palette"
            );
            assert!(
                frame(press(Key::Enter)).1.is_none(),
                "neutral header must not open a file"
            );
            for _ in 0..tabs {
                assert!(ctx.wants_keyboard_input());
                assert!(frame(press(Key::Tab)).1.is_none());
            }
            let target = &original[row];
            let path = target.display().to_string();
            frame(vec![]);
            let focused = frame(vec![]).0;
            assert!(
                focused.shapes.iter().any(|s| {
                    let Shape::Text(t) = &s.shape else {
                        return false;
                    };
                    t.galley.text().ends_with(&path)
                        && !t.galley.elided
                        && s.clip_rect
                            .contains_rect(Rect::from_min_size(t.pos, t.galley.size()))
                }),
                "no full path at {dpi}x, Tab {tabs}"
            );

            if tabs == 1 && dpi == 1.5 {
                // Return from keyboard to pointer: the previous path tooltip
                // must not hide or capture the adjacent file.
                let second = initial
                    .shapes
                    .iter()
                    .find_map(|s| {
                        let Shape::Text(t) = &s.shape else {
                            return None;
                        };
                        t.galley
                            .text()
                            .starts_with("2. ")
                            .then(|| t.pos + t.galley.size() * 0.5)
                    })
                    .unwrap();
                frame(vec![Event::PointerMoved(second)]);
                for _ in 0..12 {
                    frame(vec![]);
                }
                let hovered = frame(vec![]).0;
                let has_path = |p: &Path| {
                    hovered.shapes.iter().any(|s|
                    matches!(&s.shape, Shape::Text(t) if t.galley.text()==p.to_str().unwrap()))
                };
                assert!(has_path(&original[1]) && !has_path(target));
                frame(pointer(second, true));
                assert!(
                    matches!(frame(pointer(second,false)).1, Some(Action::Open(p)) if p == original[1])
                );
                continue;
            }
            inherited_preedit.set(true);
            assert!(frame(press(Key::Enter)).1.is_none());
            assert!(egui::Popup::is_any_open(&ctx));
            inherited_preedit.set(false);
            // Input methods can finish a conversion in the same event batch
            // as Enter or Space. Neither the file nor the history may change.
            for (ime, key) in [
                (Some(egui::ImeEvent::Preedit("試".into())), Key::Enter),
                (None, Key::Space),
                (Some(egui::ImeEvent::Commit("試".into())), Key::Enter),
            ] {
                let mut events: Vec<_> = ime.into_iter().map(Event::Ime).collect();
                events.extend(press(key));
                assert!(frame(events).1.is_none(), "IME activated recent row {row}");
                assert!(egui::Popup::is_any_open(&ctx));
            }
            if tabs == 1 {
                assert!(frame(press(Key::Escape)).1.is_none());
                assert!(!egui::Popup::is_any_open(&ctx));
            } else {
                let action = frame(press(Key::Enter)).1;
                if tabs == 3 {
                    assert!(matches!(action, Some(Action::Open(p)) if &p == target));
                } else {
                    // Disabled items must never open a missing project.
                    assert!(matches!(action, Some(Action::Remove(p)) if &p == target));
                }
            }
            assert_eq!(history.paths, original);
        }
    }

    #[test]
    fn recent_path_text_identifies_line_and_direction_marks_without_token_collisions() {
        assert_eq!(path_text("日本語 01.morph"), "日本語 01.morph");
        assert_eq!(path_text("設計案\n青.morph"), "設計案[U+000A]青.morph");
        assert_eq!(path_text("造形\u{200f}図.morph"), "造形[U+200F]図.morph");
        assert_ne!(
            path_text("造形\u{200f}図.morph"),
            path_text("造形[U+200F]図.morph")
        );
        for marker in [
            '\t', '\r', '\u{061c}', '\u{200e}', '\u{2028}', '\u{202e}', '\u{2066}', '\u{2069}',
        ] {
            assert_eq!(
                path_text(&marker.to_string()),
                format!("[U+{:04X}]", marker as u32)
            );
        }
    }

    #[test]
    fn compact_recent_names_preserve_each_distinguishing_folder_branch() {
        let labels:Vec<_>=["A班","B班"].into_iter().flat_map(|team|["東京","佐賀"].map(|city| format!("造形表現・{team}・共同制作プロジェクトの提出作品・{city}工房/提出用 › 春の展示作品.morph"))).collect();
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Melt);
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let unique: HashSet<_> = labels
                    .iter()
                    .map(|label| row_text(ui, 240., "", label, &labels))
                    .collect();
                assert_eq!(unique.len(), labels.len());
                assert_eq!(row_text(ui, 1000., "", &labels[0], &labels), labels[0]);
                for glyph in ["は\u{3099}", "か\u{309A}", "👩\u{200D}💻"] {
                    let rows = ["東京", "佐賀"].map(|city| {
                        format!("作品の{glyph}構造のデザイン表現・造形研究会の課題・{city}.morph")
                    });
                    let shown = row_text(ui, 240., "", &rows[0], &rows);
                    assert!(shown.starts_with(&format!("作品の{glyph}…")), "{shown:?}");
                }
            });
        });
    }
}
