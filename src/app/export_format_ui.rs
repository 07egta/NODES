//! Desktop export chooser. Only routes already implemented by the desktop are listed.
//! Geometry validation and file writing remain with the existing export workflows.

use super::{NodesApp, same_calculation};
use eframe::egui;
use nodes::stl_export::OutputFormat;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Mesh(OutputFormat),
    Step,
    Iges,
    Rhino3dm,
    VaseGcode,
}

#[derive(Clone, Copy, Debug, Default)]
struct Availability {
    updating: bool,
    step_ready: bool,
}

const GROUPS: [(&str, &[Format]); 4] = [
    (
        "3D プリント",
        &[
            Format::Mesh(OutputFormat::StlBinary),
            Format::Mesh(OutputFormat::StlAscii),
            Format::Mesh(OutputFormat::ThreeMf),
            Format::VaseGcode,
        ],
    ),
    (
        "CAD 交換",
        &[Format::Step, Format::Iges, Format::Rhino3dm],
    ),
    (
        "CG・3D ソフト",
        &[
            Format::Mesh(OutputFormat::Obj),
            Format::Mesh(OutputFormat::Ply),
        ],
    ),
    ("2D 出力", &[]),
];

impl Format {
    fn label(self) -> &'static str {
        match self {
            Self::Mesh(format) => format.label(),
            Self::Step => "STEP（.step / .stp）",
            Self::Iges => "IGES（.iges / .igs）",
            Self::Rhino3dm => "3DM（Rhino 7 互換）",
            Self::VaseGcode => "G-code（花瓶モード・実機未検証）",
        }
    }

    fn support(self) -> &'static str {
        match self {
            Self::Mesh(_) => "三角形メッシュ・B-rep のプレビューメッシュ（厳密形状ではありません）",
            Self::Step | Self::Iges => {
                "B-rep（STEP 書き出しノードの入力）。形状によって変換できない場合があります。"
            }
            Self::Rhino3dm => {
                "三角形メッシュ・単一シェルの平面 B-rep（最大1体）。曲面・NURBS B-rep は未対応。"
            }
            Self::VaseGcode => {
                "閉じたメッシュ1体。花瓶モード専用。一般的なスライサーの代替ではありません。"
            }
        }
    }

    fn enabled(self, availability: Availability) -> bool {
        !availability.updating
            && (!matches!(self, Self::Step | Self::Iges) || availability.step_ready)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Choose(Format),
    Cancel,
}

fn rows(ui: &mut egui::Ui, availability: Availability) -> Option<Format> {
    let mut choice = None;
    for (group, formats) in GROUPS {
        ui.label(egui::RichText::new(group).strong());
        if formats.is_empty() {
            ui.label("この画面では SVG・DXF などの2D形式の書き出しに未対応です。");
        }
        for &format in formats {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        format.enabled(availability),
                        egui::Button::new(format.label()),
                    )
                    .clicked()
                {
                    choice = Some(format);
                }
                ui.label(format.support());
            });
        }
        if group == "CAD 交換" && !availability.step_ready {
            ui.label("STEP・IGES は計算済みの STEP 書き出しノードを1つ選択してください。");
        }
        ui.separator();
    }
    choice
}

fn show(ctx: &egui::Context, availability: Availability) -> Option<Action> {
    let response = egui::Modal::new(egui::Id::new("export_format_chooser")).show(ctx, |ui| {
        ui.set_width((ctx.content_rect().width() - 64.0).clamp(260.0, 640.0));
        ui.heading("書き出し形式を選ぶ");
        ui.label("対応する形状と用途を確認し、形式を選択してください。現在の形状の検査は既存の書き出し処理で行います。");
        if availability.updating {
            ui.label("形状の計算が完了するまで書き出し形式を選択できません。");
        }
        let choice = egui::ScrollArea::vertical()
            .id_salt("export_format_rows")
            .max_height((ctx.content_rect().height() - 180.0).clamp(100.0, 560.0))
            .show(ui, |ui| rows(ui, availability))
            .inner;
        let cancel = ui.button("キャンセル").clicked();
        if cancel {
            Some(Action::Cancel)
        } else {
            choice.map(Action::Choose)
        }
    });
    response
        .inner
        .or_else(|| response.should_close().then_some(Action::Cancel))
}

impl NodesApp {
    fn export_format_conflict(&self) -> bool {
        self.file_picker.is_some()
            || self.confirm_action.is_some()
            || !self.recovery.is_empty()
            || self.external_open_failure.is_some()
            || self.stl_export.is_open()
            || self.gcode.is_open()
    }

    pub(super) fn open_export_formats(&mut self) {
        if !self.export_format_conflict() {
            self.export_format_open = true;
        }
    }

    fn export_format_availability(&self) -> Availability {
        Availability {
            updating: self.stale()
                || !same_calculation(&self.edits.previous.graph, &self.project.graph),
            step_ready: self.command_context().step_export_ready,
        }
    }

    fn dispatch_export_format(&mut self, format: Format) {
        if self.export_format_conflict() || !format.enabled(self.export_format_availability()) {
            return;
        }
        match format {
            Format::Mesh(format) => self.stl_export.open_format(format),
            Format::Step => self.open_exchange_export_from_selection("step"),
            Format::Iges => self.open_exchange_export_from_selection("iges"),
            Format::Rhino3dm => self.open_3dm_export(),
            Format::VaseGcode => {
                // This is the direct vase workflow, never a previously selected G-code node.
                self.gcode_node = None;
                self.gcode.open();
            }
        }
    }

    pub(super) fn export_format_dialog(&mut self, ctx: &egui::Context) {
        if !self.export_format_open {
            return;
        }
        if self.export_format_conflict() || ctx.input(|i| i.viewport().close_requested()) {
            self.export_format_open = false;
            return;
        }
        if let Some(action) = show(ctx, self.export_format_availability()) {
            self.export_format_open = false;
            if let Action::Choose(format) = action {
                self.dispatch_export_format(format);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_format_chooser_lists_each_desktop_route_once_and_no_2d_route() {
        let formats: Vec<_> = GROUPS
            .iter()
            .flat_map(|(_, formats)| formats.iter().copied())
            .collect();
        assert_eq!(formats.len(), OutputFormat::ALL.len() + 4);
        for format in OutputFormat::ALL {
            assert_eq!(
                formats.iter().filter(|f| **f == Format::Mesh(format)).count(),
                1
            );
        }
        for format in [Format::Step, Format::Iges, Format::Rhino3dm, Format::VaseGcode] {
            assert_eq!(formats.iter().filter(|f| **f == format).count(), 1);
        }
        assert_eq!(GROUPS[3], ("2D 出力", &[][..]));
        assert!(Format::Mesh(OutputFormat::Obj).support().contains("プレビュー"));
        assert!(Format::Rhino3dm.support().contains("最大1体"));
        assert!(Format::Rhino3dm.support().contains("未対応"));
        assert!(Format::VaseGcode.support().contains("メッシュ1体"));
        assert!(Format::VaseGcode.label().contains("実機未検証"));
        for format in formats {
            assert!(!format.support().is_empty());
            assert!(!format.label().is_empty());
        }
    }

    #[test]
    fn export_format_chooser_blocks_stale_data_and_gates_exact_exchange() {
        for format in GROUPS.iter().flat_map(|(_, formats)| formats.iter()) {
            assert!(!format.enabled(Availability {
                updating: true,
                step_ready: true,
            }));
            assert!(format.enabled(Availability {
                updating: false,
                step_ready: true,
            }));
            assert_eq!(
                format.enabled(Availability::default()),
                !matches!(format, Format::Step | Format::Iges)
            );
        }
    }

    fn collect_text(shape: &egui::Shape, out: &mut Vec<(String, egui::Pos2)>) {
        match shape {
            egui::Shape::Text(text) => out.push((
                text.galley.text().to_owned(),
                text.pos + text.galley.size() * 0.5,
            )),
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect_text(shape, out);
                }
            }
            _ => {}
        }
    }

    fn frame(
        ctx: &egui::Context,
        availability: Availability,
        events: Vec<egui::Event>,
    ) -> (Option<Format>, Vec<(String, egui::Pos2)>) {
        let mut choice = None;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1300.0, 900.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    choice = rows(ui, availability);
                });
            },
        );
        let mut labels = Vec::new();
        for clipped in &output.shapes {
            collect_text(&clipped.shape, &mut labels);
        }
        (choice, labels)
    }

    fn click(
        ctx: &egui::Context,
        availability: Availability,
        label: &str,
    ) -> Option<Format> {
        frame(ctx, availability, vec![]);
        let (_, labels) = frame(ctx, availability, vec![]);
        let (_, pos) = labels.iter().find(|(text, _)| text == label).unwrap();
        let button = |pressed| egui::Event::PointerButton {
            pos: *pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            ctx,
            availability,
            vec![egui::Event::PointerMoved(*pos), button(true)],
        );
        frame(ctx, availability, vec![button(false)]).0
    }

    #[test]
    fn export_format_chooser_paints_group_labels_and_clicks_only_enabled_formats() {
        let ctx = egui::Context::default();
        let unavailable = Availability::default();
        frame(&ctx, unavailable, vec![]);
        let (_, labels) = frame(&ctx, unavailable, vec![]);
        for (group, formats) in GROUPS {
            assert!(labels.iter().any(|(text, _)| text == group));
            for format in formats {
                assert!(labels.iter().any(|(text, _)| text == format.label()));
            }
        }
        assert!(labels.iter().any(|(text, _)| text.contains("SVG・DXF")));
        assert!(!labels.iter().any(|(text, _)| text == "SVG" || text == "DXF"));
        assert_eq!(click(&ctx, unavailable, Format::Iges.label()), None);
        let available = Availability {
            updating: false,
            step_ready: true,
        };
        assert_eq!(
            click(&ctx, available, Format::Iges.label()),
            Some(Format::Iges)
        );
        let obj = Format::Mesh(OutputFormat::Obj);
        assert_eq!(click(&ctx, available, obj.label()), Some(obj));
    }
}
