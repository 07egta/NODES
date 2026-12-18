//! Properties of the active native project; no new persistent metadata.
use super::NodesApp;
use eframe::egui;

// Match Project::validate_with_cancel's existing UTF-8 byte and NUL rules.
// Validate only the editable field, not the entire (possibly large) graph.
fn name_valid(name: &str) -> bool {
    name.len() <= 1024 && !name.contains('\0')
}

impl NodesApp {
    pub(super) fn project_properties_dialog(&mut self, ctx: &egui::Context) {
        // Existing file/recovery/close dialogs take precedence.
        if self.confirm_action.is_some()
            || !self.recovery.is_empty()
            || self.external_open_failure.is_some()
            || self.file_picker.is_some()
            || ctx.input(|i| i.viewport().close_requested())
        {
            return;
        }
        let Some(mut name) = self.project_properties_name.take() else {
            return;
        };
        let ime_blocked = self.keyboard_bindings.ime_blocked;
        let modal = egui::Modal::new(egui::Id::new("project_properties")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 48.).clamp(160., 380.));
            ui.heading("作品プロパティ");
            ui.label("作品名（編集可能）");
            let id = ui.make_persistent_id("project_properties_name");
            let (_, committed) = super::ime_input::singleline(ui, id, &name, |ui, text, id| {
                ui.add(
                    egui::TextEdit::singleline(text)
                        .id(id)
                        .desired_width(f32::INFINITY),
                )
            });
            if let Some(committed) = committed {
                name = committed;
            }
            let valid = name_valid(&name);
            if !valid {
                ui.label("作品名は UTF-8 で 1024 バイト以下、NUL 文字なしにしてください。");
            }
            ui.separator();
            ui.label("作品情報（読み取り専用）");
            if let Some(path) = &self.file_path {
                ui.label(format!(
                    "ファイル名: {}",
                    path.file_name()
                        .unwrap_or(path.as_os_str())
                        .to_string_lossy()
                ))
                .on_hover_text(path.display().to_string());
            } else {
                ui.label("ファイル名: 未保存");
            }
            ui.label(format!("作品形式: v{}", self.project.schema_version));
            ui.label(format!("ノード数: {}", self.project.graph.nodes.len()));
            ui.label("説明: 未記録");
            ui.label("作品単位: 未記録");
            ui.label("作者: 未記録");
            ui.label("作成日時: 未記録");
            ui.label("現在の作品形式はこれらの属性を保存しません。出力時の単位設定とは別です。");
            ui.separator();
            ui.label("適用すると作品名が変わります。ファイルへの保存は別途行ってください。");
            ui.horizontal(|ui| {
                let apply = ui
                    .add_enabled(valid && !ime_blocked, egui::Button::new("適用"))
                    .clicked();
                let cancel = ui.button("キャンセル").clicked();
                (apply, cancel)
            })
            .inner
        });
        let (apply, cancel) = modal.inner;
        let escape = modal.is_top_modal
            && !modal.any_popup_open
            && !ime_blocked
            && ctx.input(|input| {
                input.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::Key {
                            key: egui::Key::Escape,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                            ..
                        }
                    )
                })
            })
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if cancel || escape {
            return;
        }
        if apply && name_valid(&name) {
            if name != self.project.name {
                self.project.name = name;
                // File drops and close requests later in the frame must see
                // this edit before the normal EditTracker checkpoint.
                self.dirty = true;
            }
            return;
        }
        self.project_properties_name = Some(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::PendingAction;
    use nodes::{model::Graph, persistence};
    use std::path::PathBuf;

    #[test]
    fn project_properties_name_validation_matches_native_schema() {
        for (name, expected) in [
            (String::new(), true),
            ("日本語 / CAD".into(), true),
            ("あ".repeat(341), true),
            ("あ".repeat(342), false),
            ("a".repeat(1024), true),
            ("a".repeat(1025), false),
            ("a\0b".into(), false),
        ] {
            assert_eq!(name_valid(&name), expected);
            let project = persistence::Project::new(name, Graph::default());
            assert_eq!(project.validate().is_ok(), expected);
        }
    }

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    struct Harness {
        ctx: egui::Context,
        app: NodesApp,
        frame: eframe::Frame,
        _scratch: Scratch,
        path: PathBuf,
    }

    impl Harness {
        fn new() -> Self {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let scratch = Scratch(std::env::temp_dir().join(format!(
                "nodes-project-properties-{}-{stamp}",
                std::process::id()
            )));
            std::fs::create_dir(&scratch.0).unwrap();
            let path = scratch.0.join("properties.morph");
            let project = persistence::Project::new("変更前", Graph::default());
            persistence::save(&path, &project).unwrap();
            let ctx = egui::Context::default();
            let cc = eframe::CreationContext::_new_kittest(ctx.clone());
            let app = NodesApp::new(&cc, Some(path.clone()), Some(scratch.0.join("unused.png")));
            Self {
                ctx,
                app,
                frame: eframe::Frame::_new_kittest(),
                _scratch: scratch,
                path,
            }
        }

        fn run(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            let app = &mut self.app;
            let frame = &mut self.frame;
            self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280., 850.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(app, ctx, frame),
            )
        }

        fn position(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
            fn find(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
                match shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, label)),
                    _ => None,
                }
            }
            // The foreground modal may display the same name as the toolbar.
            output
                .shapes
                .iter()
                .rev()
                .find_map(|s| find(&s.shape, label))
        }

        fn click(&mut self, label: &str) {
            let output = self.run(vec![]);
            let position =
                Self::position(&output, label).unwrap_or_else(|| panic!("missing label: {label}"));
            self.run(vec![egui::Event::PointerMoved(position)]);
            for pressed in [true, false] {
                self.run(vec![egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                    pressed,
                }]);
            }
        }

        fn open(&mut self) {
            self.click("ファイル");
            self.click("作品プロパティ…");
            assert!(self.app.project_properties_name.is_some());
        }
    }

    #[test]
    fn project_properties_menu_screen_apply_undo_redo_and_save() {
        let mut h = Harness::new();
        let before = h.app.project.clone();
        h.open();
        let output = h.run(vec![]);
        for label in [
            "作品プロパティ",
            "作品名（編集可能）",
            "作品情報（読み取り専用）",
            "ファイル名: properties.morph",
            "作品形式: v1",
            "ノード数: 0",
            "説明: 未記録",
            "作品単位: 未記録",
            "作者: 未記録",
            "作成日時: 未記録",
        ] {
            assert!(Harness::position(&output, label).is_some(), "{label}");
        }
        h.click("説明: 未記録");
        h.run(vec![egui::Event::Text("編集不可".into())]);
        assert_eq!(h.app.project_properties_name.as_deref(), Some("変更前"));
        h.click("変更前");
        assert!(h.ctx.wants_keyboard_input());
        h.run(vec![
            egui::Event::Key {
                key: egui::Key::A,
                physical_key: Some(egui::Key::A),
                modifiers: egui::Modifiers::COMMAND,
                pressed: true,
                repeat: false,
            },
            egui::Event::Text("変更後".into()),
        ]);
        assert_eq!(h.app.project_properties_name.as_deref(), Some("変更後"));
        assert_eq!(h.app.project.name, before.name);
        h.click("適用");
        assert!(h.app.project_properties_name.is_none());
        let mut expected = before.clone();
        expected.name = "変更後".into();
        // Canvas fitting is view state, not a property edit.
        expected.pan = h.app.project.pan;
        expected.zoom = h.app.project.zoom;
        assert_eq!(h.app.project, expected);
        assert!(h.app.dirty && h.app.history.can_undo());
        assert_eq!(persistence::load(&h.path).unwrap().name, before.name);
        h.app.undo(&h.ctx);
        assert_eq!(h.app.project.name, before.name);
        h.app.redo(&h.ctx);
        assert_eq!(h.app.project.name, "変更後");
        assert!(h.app.save(false));
        assert_eq!(persistence::load(&h.path).unwrap(), h.app.project);
        assert!(!h.app.dirty);
    }

    #[test]
    fn project_properties_ime_escape_keeps_draft_until_fresh_cancel() {
        fn key(key: egui::Key, pressed: bool) -> egui::Event {
            egui::Event::Key {
                key,
                physical_key: Some(key),
                modifiers: egui::Modifiers::NONE,
                pressed,
                repeat: false,
            }
        }
        for batch_terminal in [false, true] {
            let mut h = Harness::new();
            h.open();
            h.app.project_properties_name = Some("通常の編集中の名前".into());
            h.click("通常の編集中の名前");
            assert!(h.ctx.wants_keyboard_input());
            h.run(vec![
                egui::Event::Ime(egui::ImeEvent::Enabled),
                egui::Event::Ime(egui::ImeEvent::Preedit("未確定".into())),
            ]);
            assert_eq!(
                h.app.project_properties_name.as_deref(),
                Some("通常の編集中の名前"),
                "native preedit must stay out of the property draft"
            );
            let mut events = vec![key(egui::Key::Escape, true)];
            if batch_terminal {
                events.push(egui::Event::Ime(egui::ImeEvent::Commit(String::new())));
            }
            h.run(events);
            assert_eq!(
                h.app.project_properties_name.as_deref(),
                Some("通常の編集中の名前")
            );
            assert_eq!(h.app.project.name, "変更前");
            assert!(!h.app.dirty && !h.app.history.can_undo());

            if !batch_terminal {
                h.run(vec![egui::Event::Ime(
                    egui::ImeEvent::Commit(String::new()),
                )]);
            }
            h.run(vec![key(egui::Key::Escape, true)]);
            assert!(
                h.app.project_properties_name.is_some(),
                "held Escape is not a second cancel"
            );
            h.run(vec![key(egui::Key::Escape, false)]);
            h.run(vec![key(egui::Key::Escape, true)]);
            assert!(
                h.app.project_properties_name.is_none(),
                "fresh ordinary Escape closes"
            );
            assert_eq!(persistence::load(&h.path).unwrap().name, "変更前");
        }
    }

    #[test]
    fn project_properties_ime_enter_updates_draft_without_applying_it() {
        let mut h = Harness::new();
        h.open();
        h.click("変更前");
        assert!(h.ctx.wants_keyboard_input());
        let enter = |pressed| egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            modifiers: egui::Modifiers::NONE,
            pressed,
            repeat: false,
        };
        h.run(vec![
            egui::Event::Ime(egui::ImeEvent::Enabled),
            egui::Event::Ime(egui::ImeEvent::Preedit("仮".into())),
        ]);
        h.run(vec![enter(true)]);
        assert_eq!(h.app.project_properties_name.as_deref(), Some("変更前"));
        h.run(vec![enter(false)]);
        h.run(vec![
            egui::Event::Ime(egui::ImeEvent::Commit("確定".into())),
            enter(true),
        ]);
        let draft = h.app.project_properties_name.as_ref().unwrap().clone();
        assert!(draft.contains("確定") && !draft.contains("仮"));
        h.run(vec![enter(false)]);
        h.run(vec![enter(true)]);
        assert_eq!(
            h.app.project_properties_name.as_deref(),
            Some(draft.as_str())
        );
        assert_eq!(h.app.project.name, "変更前");
        assert!(!h.app.dirty && !h.app.history.can_undo());
    }

    #[test]
    fn project_properties_invalid_cancel_and_replacement_do_not_edit_project() {
        let mut h = Harness::new();
        h.open();
        h.app.project_properties_name = Some("あ".repeat(342));
        h.click("適用");
        assert!(h.app.project_properties_name.is_some());
        assert_eq!(h.app.project.name, "変更前");
        assert!(!h.app.dirty && !h.app.history.can_undo());
        h.click("キャンセル");
        assert!(h.app.project_properties_name.is_none());
        h.open();
        h.app.find_open = true;
        h.app.project_properties_name = Some("適用前".into());
        h.run(vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: Some(egui::Key::Escape),
            modifiers: egui::Modifiers::NONE,
            pressed: true,
            repeat: false,
        }]);
        assert!(h.app.project_properties_name.is_none());
        assert!(
            h.app.find_open,
            "Escape must not close the underlying search"
        );
        assert_eq!(h.app.project.name, "変更前");
        assert!(!h.app.dirty);
        h.app.find_open = false;
        h.open();
        h.app.project_properties_name = Some("旧作品の入力".into());
        h.app.perform(PendingAction::New, &h.ctx);
        assert!(h.app.project_properties_name.is_none());
        assert_eq!(h.app.project.name, "新しい作品");
        assert!(!h.app.dirty);
        assert_eq!(persistence::load(&h.path).unwrap().name, "変更前");
    }
}
