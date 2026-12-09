//! Desktop-only catalogue of actual export routes on this build.
//! Selecting a format opens its existing settings or picker; no codec runs here.

use super::NodesApp;
use eframe::egui;
use nodes::stl_export::OutputFormat;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Mesh(OutputFormat),
    Step,
    Iges,
    Rhino,
    Vase,
}

impl Choice {
    fn enabled(self, step_ready: bool) -> bool {
        !matches!(self, Self::Step | Self::Iges) || step_ready
    }
}

struct Entry {
    choice: Choice,
    label: &'static str,
    shapes: &'static str,
}

struct Group {
    label: &'static str,
    entries: &'static [Entry],
    note: &'static str,
}

const GROUPS: &[Group] = &[
    Group {
        label: "3Dプリント",
        entries: &[
            Entry {
                choice: Choice::Mesh(OutputFormat::StlBinary),
                label: "STL バイナリ (.stl)",
                shapes: "三角形メッシュ・B-rep のプレビューメッシュ（推奨）",
            },
            Entry {
                choice: Choice::Mesh(OutputFormat::StlAscii),
                label: "STL ASCII (.stl)",
                shapes: "三角形メッシュ・B-rep のプレビューメッシュ",
            },
            Entry {
                choice: Choice::Mesh(OutputFormat::ThreeMf),
                label: "3MF (.3mf)・試験的",
                shapes: "三角形メッシュ・B-rep のプレビューメッシュ、部品色は任意",
            },
            Entry {
                choice: Choice::Vase,
                label: "G-code (.gcode)・花瓶モード",
                shapes: "単一の閉じたメッシュ、単一外周などの条件あり。実機未検証",
            },
        ],
        note: "G-code は通常のスライスや機種専用 .gcode.3mf の出力ではありません。",
    },
    Group {
        label: "CAD交換",
        entries: &[
            Entry {
                choice: Choice::Step,
                label: "STEP (.step / .stp)",
                shapes: "B-rep（対応面・立体）。STEP 書き出しノードを使用",
            },
            Entry {
                choice: Choice::Iges,
                label: "IGES (.iges / .igs)",
                shapes: "B-rep（対応面・立体）。STEP 書き出しノードを使用",
            },
            Entry {
                choice: Choice::Rhino,
                label: "Rhino 3DM (.3dm)",
                shapes: "三角形メッシュ・平面 B-rep（単一シェル、最大1体）。曲面 B-rep は未対応",
            },
        ],
        note: "STEP / IGES は既存の共通保存画面で最終的な拡張子により形式が決まります。",
    },
    Group {
        label: "CG・メッシュ交換",
        entries: &[
            Entry {
                choice: Choice::Mesh(OutputFormat::Obj),
                label: "OBJ (.obj)",
                shapes: "三角形メッシュ・B-rep のプレビューメッシュ",
            },
            Entry {
                choice: Choice::Mesh(OutputFormat::Ply),
                label: "PLY (.ply)",
                shapes: "三角形メッシュ・B-rep のプレビューメッシュ、部品色は任意。点群専用出力ではない",
            },
        ],
        note: "glTF / GLB・FBX はこの画面から出力できません。",
    },
    Group {
        label: "2D出力",
        entries: &[],
        note: "SVG / DXF の図面・ベクター出力は現行 GUI では未対応です。",
    },
];

fn show(ctx: &egui::Context, open: &mut bool, step_ready: bool) -> Option<Choice> {
    if !*open {
        return None;
    }
    let mut choice = None;
    let modal = egui::Modal::new(egui::Id::new("export_format_chooser")).show(ctx, |ui| {
        let screen = ctx.content_rect();
        ui.set_width((screen.width() - 48.).clamp(200., 560.));
        ui.heading("書き出し形式を選ぶ");
        ui.label("用途と対応形状を確認してください。各出力画面で形状や設定を検査します。");
        let list_height = (screen.height() - 160.).clamp(72., 620.);
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), list_height),
            egui::Layout::top_down(egui::Align::LEFT),
            |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("export_format_choices")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for group in GROUPS {
                            ui.separator();
                            ui.heading(group.label);
                            for entry in group.entries {
                                if ui
                                    .add_enabled(
                                        entry.choice.enabled(step_ready),
                                        egui::Button::new(entry.label),
                                    )
                                    .clicked()
                                {
                                    choice = Some(entry.choice);
                                }
                                ui.label(entry.shapes);
                            }
                            if group.label == "CAD交換" && !step_ready {
                                ui.label("STEP / IGES：有効な STEP 書き出しノードを1つ選び、計算を完了してください。");
                            }
                            ui.label(group.note);
                        }
                        ui.separator();
                        ui.label("メッシュ出力は点・曲線・数値などを含みません。B-rep はメッシュ近似で出力します。");
                    });
            },
        );
        ui.separator();
        ui.button("キャンセル").clicked()
    });
    let escape = modal.is_top_modal
        && !modal.any_popup_open
        && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if modal.inner || escape {
        *open = false;
        return None;
    }
    if choice.is_some() {
        *open = false;
    }
    choice
}

impl NodesApp {
    pub(super) fn export_format_dialog(&mut self, ctx: &egui::Context) {
        if !self.export_formats_open {
            return;
        }
        if self.file_picker.is_some()
            || self.confirm_action.is_some()
            || !self.recovery.is_empty()
            || self.external_open_failure.is_some()
            || self.stl_export.is_open()
            || self.gcode.is_open()
        {
            self.export_formats_open = false;
            return;
        }
        let step_ready = self.command_context().step_export_ready;
        if let Some(choice) = show(ctx, &mut self.export_formats_open, step_ready) {
            match choice {
                Choice::Mesh(format) => self.stl_export.open_format(format),
                Choice::Step => self.open_step_export_from_selection("step"),
                Choice::Iges => self.open_step_export_from_selection("iges"),
                Choice::Rhino => self.open_3dm_export(),
                Choice::Vase => {
                    self.gcode_node = None;
                    self.gcode.open();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, FullOutput, Modifiers, Pos2, RawInput, Rect, vec2};

    #[test]
    fn catalogue_covers_each_existing_mesh_format_exactly_once() {
        let choices: Vec<_> = GROUPS
            .iter()
            .flat_map(|group| group.entries.iter().map(|entry| entry.choice))
            .collect();
        for format in OutputFormat::ALL {
            assert_eq!(
                choices
                    .iter()
                    .filter(|&&choice| choice == Choice::Mesh(format))
                    .count(),
                1
            );
        }
        for choice in [Choice::Step, Choice::Iges, Choice::Rhino, Choice::Vase] {
            assert_eq!(choices.iter().filter(|&&item| item == choice).count(), 1);
        }
        assert_eq!(choices.len(), OutputFormat::ALL.len() + 4);
    }

    #[test]
    fn unsupported_formats_are_notes_not_choices_and_step_is_gated() {
        assert!(
            GROUPS
                .iter()
                .any(|group| group.label == "2D出力" && group.entries.is_empty())
        );
        for entry in GROUPS.iter().flat_map(|group| group.entries) {
            assert!(!entry.shapes.is_empty());
            for unsupported in ["SVG", "DXF", "glTF", "GLB", "FBX"] {
                assert!(!entry.label.contains(unsupported));
            }
            assert_eq!(
                entry.choice.enabled(false),
                !matches!(entry.choice, Choice::Step | Choice::Iges)
            );
            assert!(entry.choice.enabled(true));
        }
    }

    struct Fixture {
        ctx: egui::Context,
        open: bool,
        step_ready: bool,
        screen: Rect,
    }

    impl Fixture {
        fn new(step_ready: bool) -> Self {
            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Melt);
            Self {
                ctx,
                open: true,
                step_ready,
                screen: Rect::from_min_size(Pos2::ZERO, vec2(1100., 1000.)),
            }
        }

        fn frame(&mut self, events: Vec<Event>) -> (FullOutput, Option<Choice>) {
            let mut choice = None;
            let output = self.ctx.run(
                RawInput {
                    screen_rect: Some(self.screen),
                    events,
                    ..Default::default()
                },
                |ctx| choice = show(ctx, &mut self.open, self.step_ready),
            );
            (output, choice)
        }

        fn position(&mut self, label: &str) -> Pos2 {
            fn bounds(shape: &egui::Shape, label: &str) -> Option<Rect> {
                match shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.visual_bounding_rect())
                    }
                    egui::Shape::Vec(shapes) => {
                        shapes.iter().find_map(|shape| bounds(shape, label))
                    }
                    _ => None,
                }
            }
            self.frame(vec![]);
            let output = self.frame(vec![]).0;
            output
                .shapes
                .iter()
                .find_map(|shape| {
                    let rect = bounds(&shape.shape, label)?;
                    self.screen
                        .intersect(shape.clip_rect)
                        .contains_rect(rect)
                        .then_some(rect.center())
                })
                .unwrap_or_else(|| panic!("button not visible: {label}"))
        }

        fn click(&mut self, pos: Pos2) -> Option<Choice> {
            self.frame(vec![Event::PointerMoved(pos)]);
            let event = |pressed| Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![event(true)]);
            self.frame(vec![event(false)]).1
        }
    }

    #[test]
    fn selecting_mesh_format_returns_only_that_route() {
        let mut fixture = Fixture::new(false);
        let pos = fixture.position("STL ASCII (.stl)");
        assert_eq!(
            fixture.click(pos),
            Some(Choice::Mesh(OutputFormat::StlAscii))
        );
        assert!(!fixture.open);
        assert_eq!(fixture.frame(vec![]).1, None);
    }

    #[test]
    fn cancel_returns_no_route() {
        let mut fixture = Fixture::new(true);
        let pos = fixture.position("キャンセル");
        assert_eq!(fixture.click(pos), None);
        assert!(!fixture.open);
    }
}
