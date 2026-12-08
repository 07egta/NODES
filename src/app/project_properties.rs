//! Document properties for the existing v1 project, not a new metadata schema.

use eframe::egui;
use nodes::persistence::Project;
use std::path::Path;

pub(super) enum Decision {
    Apply(String),
    Cancel,
}

pub(super) struct ProjectProperties {
    name: String,
    ime: bool,
}

// Keep this inexpensive draft check aligned with Project::validate_with_cancel.
// The persistence validation is still authoritative when saving.
fn valid_name(name: &str) -> bool {
    name.len() <= 1024 && !name.contains('\0')
}

impl ProjectProperties {
    pub(super) fn new(project: &Project) -> Self {
        Self {
            name: project.name.clone(),
            ime: false,
        }
    }

    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        project: &Project,
        path: Option<&Path>,
        dirty: bool,
    ) -> Option<Decision> {
        let mut ime_event = false;
        ctx.input(|input| {
            for event in &input.events {
                if let egui::Event::Ime(event) = event {
                    ime_event = true;
                    match event {
                        egui::ImeEvent::Preedit(text) => self.ime = !text.is_empty(),
                        egui::ImeEvent::Commit(_) | egui::ImeEvent::Disabled => {
                            self.ime = false;
                        }
                        egui::ImeEvent::Enabled => {}
                    }
                }
            }
        });
        let modal = egui::Modal::new(egui::Id::new("project_properties")).show(ctx, |ui| {
            ui.set_width(390.);
            ui.heading("作品プロパティ");
            ui.label("編集できる項目：作品名");
            ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .id(egui::Id::new("project_properties_name"))
                    .desired_width(f32::INFINITY),
            );
            ui.label(format!("{} / 1024 バイト", self.name.len()));
            let valid = valid_name(&self.name);
            if !valid {
                ui.colored_label(
                    crate::theme::error(),
                    "作品名が長すぎるか、使えない文字が含まれています。",
                );
            }
            ui.separator();
            ui.strong("作品情報（閲覧専用）");
            ui.label(format!("保存形式：v{}", project.schema_version));
            ui.label("長さの単位：mm（固定）");
            ui.label(format!("ノード数：{}", project.graph.nodes.len()));
            ui.label(format!("操作盤の登録数：{}", project.controls.len()));
            ui.label("説明：作品内に記録なし");
            ui.label("作者：作品内に記録なし");
            ui.label("作成日時：作品内に記録なし");
            ui.label(if dirty { "変更：未保存" } else { "変更：なし" });
            ui.label("保存先：");
            ui.label(path.map_or_else(
                || "未設定（名前を付けて保存）".to_owned(),
                |path| path.display().to_string(),
            ));
            ui.separator();
            ui.label("適用してもファイルは保存されません。");
            ui.horizontal(|ui| {
                if ui.add_enabled(valid, egui::Button::new("適用")).clicked() {
                    Some(Decision::Apply(self.name.clone()))
                } else if ui.button("キャンセル").clicked() {
                    Some(Decision::Cancel)
                } else {
                    None
                }
            })
            .inner
        });
        let escape = !ime_event
            && !self.ime
            && modal.is_top_modal
            && !modal.any_popup_open
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if escape {
            Some(Decision::Cancel)
        } else {
            modal.inner
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::{
        model::{Graph, NodeKind},
        persistence::{self, History},
    };

    fn frame(
        ctx: &egui::Context,
        properties: &mut ProjectProperties,
        project: &Project,
        path: Option<&Path>,
        events: Vec<egui::Event>,
    ) -> (egui::FullOutput, Option<Decision>) {
        let mut decision = None;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900., 720.),
                )),
                events,
                ..Default::default()
            },
            |ctx| decision = properties.show(ctx, project, path, false),
        );
        (output, decision)
    }

    fn text_position(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
        fn find(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, label)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|shape| find(&shape.shape, label))
            .unwrap_or_else(|| panic!("missing rendered label: {label}"))
    }

    fn click(
        ctx: &egui::Context,
        properties: &mut ProjectProperties,
        project: &Project,
        position: egui::Pos2,
    ) -> Option<Decision> {
        frame(
            ctx,
            properties,
            project,
            None,
            vec![egui::Event::PointerMoved(position)],
        );
        let mut result = None;
        for pressed in [true, false] {
            result = frame(
                ctx,
                properties,
                project,
                None,
                vec![egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            )
            .1;
        }
        result
    }

    #[test]
    fn renders_real_v1_fields_without_invented_metadata() {
        let ctx = egui::Context::default();
        let mut graph = Graph::default();
        graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let project = Project::new("作品Ａ", graph);
        let mut properties = ProjectProperties::new(&project);
        let path = Path::new("日本語/作品Ａ.morph");
        let (output, decision) = frame(&ctx, &mut properties, &project, Some(path), vec![]);
        assert!(decision.is_none());
        for label in [
            "作品プロパティ",
            "作品Ａ",
            "保存形式：v1",
            "長さの単位：mm（固定）",
            "ノード数：1",
            "操作盤の登録数：0",
            "説明：作品内に記録なし",
            "作者：作品内に記録なし",
            "作成日時：作品内に記録なし",
            "変更：なし",
            "日本語/作品Ａ.morph",
        ] {
            text_position(&output, label);
        }
        assert_eq!(project.name, "作品Ａ");
    }

    #[test]
    fn actual_apply_and_cancel_buttons_keep_changes_transactional() {
        let ctx = egui::Context::default();
        let project = Project::new("元の作品", Graph::default());
        let mut properties = ProjectProperties::new(&project);
        // Start from the existing title, then type a Japanese rename through egui.
        let (output, _) = frame(&ctx, &mut properties, &project, None, vec![]);
        let name_pos = text_position(&output, "元の作品");
        assert!(click(&ctx, &mut properties, &project, name_pos).is_none());
        let (output, decision) = frame(
            &ctx,
            &mut properties,
            &project,
            None,
            vec![
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: Some(egui::Key::A),
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                },
                egui::Event::Text("変更後".into()),
            ],
        );
        assert!(decision.is_none());
        assert_eq!(properties.name, "変更後");
        assert_eq!(project.name, "元の作品");
        let apply = text_position(&output, "適用");
        let Some(Decision::Apply(name)) = click(&ctx, &mut properties, &project, apply) else {
            panic!("Apply did not commit the draft");
        };
        assert_eq!(name, "変更後");

        // A fresh dialog has the current project title, not an abandoned draft.
        let ctx = egui::Context::default();
        let mut properties = ProjectProperties::new(&project);
        properties.name = "破棄する名前".into();
        let (output, _) = frame(&ctx, &mut properties, &project, None, vec![]);
        let cancel = text_position(&output, "キャンセル");
        assert!(matches!(
            click(&ctx, &mut properties, &project, cancel),
            Some(Decision::Cancel)
        ));
        assert_eq!(project.name, "元の作品");
        assert_eq!(ProjectProperties::new(&project).name, "元の作品");
    }

    #[test]
    fn invalid_drafts_cannot_apply_and_match_existing_name_validation() {
        for name in [
            String::new(),
            "あ".repeat(341),
            "a".repeat(1024),
            "あ".repeat(342),
            "a".repeat(1025),
            "bad\0name".into(),
        ] {
            let project = Project::new(name.clone(), Graph::default());
            assert_eq!(valid_name(&name), project.validate().is_ok());
        }
        let ctx = egui::Context::default();
        let project = Project::new("元の作品", Graph::default());
        let mut properties = ProjectProperties::new(&project);
        properties.name = "a".repeat(1025);
        let (output, _) = frame(&ctx, &mut properties, &project, None, vec![]);
        text_position(&output, "作品名が長すぎるか、使えない文字が含まれています。");
        let apply = text_position(&output, "適用");
        assert!(click(&ctx, &mut properties, &project, apply).is_none());
        assert_eq!(project.name, "元の作品");
    }

    #[test]
    fn rename_uses_existing_history_and_v1_serialization() {
        let mut graph = Graph::default();
        graph.add(NodeKind::Number, [10., 20.]).unwrap();
        let before = Project::new("元の作品", graph);
        let mut project = before.clone();
        let mut edits = super::super::EditTracker::new(&project);
        let mut history = History::default();
        edits.begin(&project, false);
        project.name = "変更後".into();
        assert_eq!(
            edits.finish(&project, false, false, &mut history),
            (true, false)
        );
        let bytes = persistence::encode_normal_copy(&project).unwrap();
        let restored = persistence::decode_project(&bytes).unwrap();
        assert_eq!(restored, project);
        let mut expected = before.clone();
        expected.name = "変更後".into();
        assert_eq!(restored, expected);
        assert!(history.undo(&mut project));
        assert_eq!(project, before);
        assert!(history.redo(&mut project));
        assert_eq!(project, expected);
    }
}
