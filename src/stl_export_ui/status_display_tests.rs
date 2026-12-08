//! Independent headless egui display fixtures for the mesh-export dialog.
//! Synthetic checks isolate presentation from the manufacturing evaluator.

use super::*;

fn render(mode: theme::Mode, mut draw: impl FnMut(&mut egui::Ui)) -> (egui::FullOutput, Color32) {
    let ctx = egui::Context::default();
    theme::configure(&ctx, mode);
    let background = ctx.style().visuals.window_fill;
    let output = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 650.0),
            )),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(background))
                .show(ctx, &mut draw);
        },
    );
    (output, background)
}

fn has_text(output: &egui::FullOutput, expected: &str) -> bool {
    fn in_shape(shape: &egui::Shape, expected: &str) -> bool {
        match shape {
            egui::Shape::Text(text) => text.galley.text() == expected,
            egui::Shape::Vec(shapes) => shapes.iter().any(|shape| in_shape(shape, expected)),
            _ => false,
        }
    }
    output
        .shapes
        .iter()
        .any(|shape| in_shape(&shape.shape, expected))
}

fn contrast(a: Color32, b: Color32) -> f64 {
    fn luminance(color: Color32) -> f64 {
        fn linear(channel: u8) -> f64 {
            let x = f64::from(channel) / 255.0;
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
    }
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn check(level: Level) -> Check {
    Check {
        level,
        title: "同一の検査項目",
        detail: "同一の検査内容".into(),
    }
}

fn sources() -> StlSources {
    StlSources {
        output: Ok(Vec::new()),
        selected: Ok(Vec::new()),
        selection: Vec::new(),
        output_follows_selection: false,
        revision: 0,
        base_name: "display-fixture".into(),
        start_dir: std::env::temp_dir(),
    }
}

#[test]
fn export_status_display_rows_have_explicit_severity_in_every_theme() {
    for mode in theme::Mode::ALL {
        let (output, background) = render(mode, |ui| {
            for level in [Level::Ok, Level::Warn, Level::Error] {
                check_row(ui, &check(level));
            }
        });
        for (level, expected) in [
            (Level::Ok, "正常"),
            (Level::Warn, "警告"),
            (Level::Error, "エラー"),
        ] {
            assert!(has_text(&output, expected), "{mode:?}: {expected}");
            let (_, color) = check_presentation(level);
            let ratio = contrast(color, background);
            assert!(ratio >= 4.5, "{mode:?} {level:?}: {ratio}");
        }
        assert!(has_text(&output, "同一の検査項目"));
        assert!(has_text(&output, "同一の検査内容"));
        assert!(!has_text(&output, "●"));
    }
}

#[test]
fn export_status_display_summary_preserves_flags_and_scope_caveat() {
    let dialog = StlExportUi::new();
    let sources = sources();
    for mode in [theme::Mode::Dark, theme::Mode::Light] {
        for (levels, expected, has_error) in [
            (
                vec![Level::Ok],
                "正常：この検査では問題は見つかりませんでした。自己交差・最小肉厚は未検査です。",
                false,
            ),
            (
                vec![Level::Ok, Level::Warn],
                "警告：注意があります。内容を確認してください。",
                false,
            ),
            (
                vec![Level::Warn, Level::Error],
                "エラー：印刷には向かない箇所があります。「自動修復」を試してから書き出してください。",
                true,
            ),
        ] {
            let (output, _) = render(mode, |ui| {
                let analysis = Analysis {
                    checks: levels.iter().copied().map(check).collect(),
                    stats: BodyStats::default(),
                    skipped: 0,
                };
                assert_eq!(
                    dialog.show_analysis(ui, &sources, Ok(analysis)),
                    (true, has_error, false)
                );
            });
            assert!(has_text(&output, expected), "{mode:?}: {expected}");
        }
        let (output, _) = render(mode, |ui| {
            assert_eq!(
                dialog.show_analysis(ui, &sources, Err("形状なし".into())),
                (false, false, false)
            );
        });
        assert!(has_text(&output, "検査未完了：形状なし"));
    }
}

#[test]
fn export_status_display_selected_source_is_readable_without_color() {
    for mode in theme::Mode::ALL {
        for (mut selected, expected, other) in [
            (SourceMode::Output, "選択中：完成形", "選択中：選択ノード"),
            (
                SourceMode::Selected,
                "選択中：選択ノード",
                "選択中：完成形",
            ),
        ] {
            let original = selected;
            let (output, background) = render(mode, |ui| {
                source_mode_row(ui, &mut selected);
            });
            assert_eq!(selected, original);
            assert!(has_text(&output, expected), "{mode:?}: {expected}");
            assert!(!has_text(&output, other), "{mode:?}: {other}");
            assert!(has_text(&output, "完成形（出力ノード）"));
            assert!(has_text(&output, "選択ノード"));
            let ratio = contrast(theme::muted(), background);
            assert!(ratio >= 4.5, "{mode:?}: {ratio}");
        }
    }
}
