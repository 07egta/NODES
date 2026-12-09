//! Purpose-based catalog of the export entry points actually wired on main.
//! No file generation or geometry conversion is performed here.

use eframe::egui;
use nodes::stl_export::OutputFormat;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Route {
    Mesh(OutputFormat),
    Step,
    Iges,
    Rhino,
    VaseGcode,
}

#[derive(Clone, Copy)]
struct Entry {
    title: &'static str,
    shapes: &'static str,
    route: Route,
}

impl Entry {
    fn enabled(self, step_ready: bool) -> bool {
        match self.route {
            Route::Step | Route::Iges => step_ready,
            Route::Mesh(_) | Route::Rhino | Route::VaseGcode => true,
        }
    }
}

const MESH: &str = "対応：三角形メッシュ、B-rep のプレビューメッシュ（近似）";
const EXACT: &str = "対応：STEP 書き出しノードに入力した B-rep。メッシュは対象外。";
const STEP_REQUIRED: &str = "有効な STEP 書き出しノードを1つ選び、計算を完了してください。";
const NO_2D: &str = "SVG・DXF などの2D形状ファイル書き出しは未対応です。";

const PRINT: &[Entry] = &[
    Entry {
        title: "STL バイナリ (.stl)",
        shapes: MESH,
        route: Route::Mesh(OutputFormat::StlBinary),
    },
    Entry {
        title: "STL ASCII (.stl)",
        shapes: MESH,
        route: Route::Mesh(OutputFormat::StlAscii),
    },
    Entry {
        title: "3MF (.3mf)・試験的",
        shapes: MESH,
        route: Route::Mesh(OutputFormat::ThreeMf),
    },
    Entry {
        title: "G-code (.gcode)・花瓶モード／実機未検証",
        shapes: "対応：閉じたメッシュ1個。花瓶モードの断面・機種条件を満たす必要があります。",
        route: Route::VaseGcode,
    },
];

const CAD: &[Entry] = &[
    Entry {
        title: "STEP (.step / .stp)",
        shapes: EXACT,
        route: Route::Step,
    },
    Entry {
        title: "IGES (.iges / .igs)",
        shapes: EXACT,
        route: Route::Iges,
    },
    Entry {
        title: "Rhino 3DM (.3dm)・制限あり",
        shapes: "対応：三角形メッシュ、平面のみの単一シェル B-rep を最大1体。曲面・複数シェル・点・独立曲線は未対応。",
        route: Route::Rhino,
    },
];

const CG: &[Entry] = &[
    Entry {
        title: "OBJ (.obj)",
        shapes: MESH,
        route: Route::Mesh(OutputFormat::Obj),
    },
    Entry {
        title: "PLY (.ply)",
        shapes: MESH,
        route: Route::Mesh(OutputFormat::Ply),
    },
];

const GROUPS: &[(&str, &[Entry])] = &[("3Dプリント", PRINT), ("CAD交換", CAD), ("CG", CG)];

fn draw_catalog(ui: &mut egui::Ui, step_ready: bool) -> Option<Route> {
    let mut chosen = None;
    ui.label("形式の対応範囲です。現在の形状が出力できるかは既存の検査・保存処理で確認します。");
    for &(purpose, entries) in GROUPS {
        ui.separator();
        ui.heading(purpose);
        for entry in entries {
            if ui
                .add_enabled(entry.enabled(step_ready), egui::Button::new(entry.title))
                .clicked()
            {
                chosen = Some(entry.route);
            }
            ui.label(entry.shapes);
        }
        if purpose == "CAD交換" {
            ui.label("STEP / IGES は保存先の拡張子で最終形式が決まります。");
            if !step_ready {
                ui.label(STEP_REQUIRED);
            }
        }
    }
    ui.separator();
    ui.heading("2D出力");
    ui.label(NO_2D);
    ui.label("glTF / GLB・FBX・その他の未統合形式は選択できません。");
    chosen
}

pub(super) fn show(ctx: &egui::Context, open: &mut bool, step_ready: bool) -> Option<Route> {
    let mut chosen = None;
    let mut cancel = false;
    let width = (ctx.content_rect().width() - 48.0).clamp(220.0, 540.0);
    let height = (ctx.content_rect().height() - 125.0).max(40.0);
    let response = egui::Modal::new(egui::Id::new("export_format_catalog")).show(ctx, |ui| {
        ui.set_width(width);
        ui.heading("書き出し形式を選ぶ");
        egui::ScrollArea::vertical()
            .id_salt("export_format_catalog_list")
            .max_height(height)
            .show(ui, |ui| {
                chosen = draw_catalog(ui, step_ready);
            });
        ui.separator();
        cancel = ui.button("キャンセル").clicked();
    });
    if chosen.is_some() || cancel || response.should_close() {
        *open = false;
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_format_catalog_matches_all_existing_mesh_formats_once() {
        let entries: Vec<_> = GROUPS
            .iter()
            .flat_map(|(_, entries)| entries.iter())
            .collect();
        assert_eq!(entries.len(), OutputFormat::ALL.len() + 4);
        for format in OutputFormat::ALL {
            let matching: Vec<_> = entries
                .iter()
                .filter(|entry| entry.route == Route::Mesh(format))
                .collect();
            assert_eq!(matching.len(), 1);
            assert!(
                matching[0]
                    .title
                    .contains(&format!(".{}", format.extension()))
            );
            assert_eq!(matching[0].shapes, MESH);
        }
        for route in [Route::Step, Route::Iges, Route::Rhino, Route::VaseGcode] {
            assert_eq!(
                entries.iter().filter(|entry| entry.route == route).count(),
                1
            );
        }
    }

    #[test]
    fn export_format_catalog_cad_readiness_and_limitations() {
        for entry in CAD {
            match entry.route {
                Route::Step | Route::Iges => {
                    assert!(!entry.enabled(false));
                    assert!(entry.enabled(true));
                    assert!(entry.shapes.contains("B-rep"));
                    assert!(entry.shapes.contains("メッシュは対象外"));
                }
                Route::Rhino => {
                    assert!(entry.enabled(false));
                    assert!(entry.shapes.contains("最大1体"));
                    assert!(entry.shapes.contains("曲面・複数シェル"));
                }
                _ => panic!("unexpected CAD format"),
            }
        }
        for entry in PRINT.iter().chain(CG.iter()) {
            assert!(entry.enabled(false));
        }
        assert!(PRINT[3].title.contains("実機未検証"));
        assert!(PRINT[3].shapes.contains("閉じたメッシュ1個"));
        assert!(NO_2D.contains("未対応"));
    }

    fn has_text(output: &egui::FullOutput, expected: &str) -> bool {
        fn matches(shape: &egui::Shape, expected: &str) -> bool {
            match shape {
                egui::Shape::Text(text) => text.galley.text() == expected,
                egui::Shape::Vec(shapes) => shapes.iter().any(|s| matches(s, expected)),
                _ => false,
            }
        }
        output.shapes.iter().any(|s| matches(&s.shape, expected))
    }

    #[test]
    fn export_format_catalog_paints_categories_and_truthful_availability() {
        for step_ready in [false, true] {
            let ctx = egui::Context::default();
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 1400.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        assert_eq!(draw_catalog(ui, step_ready), None);
                    });
                },
            );
            for &(purpose, entries) in GROUPS {
                assert!(has_text(&output, purpose), "{purpose}");
                for entry in entries {
                    assert!(has_text(&output, entry.title), "{}", entry.title);
                    assert!(has_text(&output, entry.shapes), "{}", entry.shapes);
                }
            }
            assert!(has_text(&output, "2D出力"));
            assert!(has_text(&output, NO_2D));
            assert_eq!(has_text(&output, STEP_REQUIRED), !step_ready);
        }
    }
}
