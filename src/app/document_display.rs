//! Read-only explanation of the existing document display conventions.
//! Project v1 has no per-document units or display-decimal setting.
use crate::data_view;
use eframe::egui;
use nodes::model::Value;

const UNITS: &str = "基本表示: 長さ mm / 角度 °（度）";
const ANGLES: &str = "角度の入力・出力単位は各ノードの仕様を確認（rad の場合もあります）。";
const PRECISION: &str = "「値を見る」の数値: 通常は小数点以下4桁";
const EXTREMES: &str = "極小・巨大な値は指数表記。丸めで表現範囲を超える場合は桁数を補います。";
const READ_ONLY: &str = "確認専用。形状・入力値・幾何許容誤差・保存データは変更しません。";
const FIXED: &str = "作品ごとの単位・桁数の設定は現在未対応です。";
const SCOPE: &str = "画面によって表示桁数は異なります。「値を見る」のコピーは元の精度です。";

fn preview(value: f64) -> String {
    data_view::value_text(&Value::Number(value))
}

pub(super) fn show(ui: &mut egui::Ui) {
    ui.set_max_width(320.);
    ui.strong("単位と表示精度");
    ui.label(UNITS);
    ui.label(ANGLES);
    ui.separator();
    ui.label(PRECISION);
    ui.label(EXTREMES);
    ui.label(SCOPE);
    for (label, value) in [
        ("通常値", 12.34567),
        ("極小値", 1e-12),
        ("巨大値", 1e12),
    ] {
        ui.label(format!("{label}: {}", preview(value)));
    }
    ui.separator();
    ui.label(FIXED);
    ui.label(READ_ONLY);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_examples_reuse_existing_preview_without_losing_extremes() {
        assert_eq!(preview(12.34567), "12.3457");
        assert_eq!(preview(1e-12), "1.0000e-12");
        assert_eq!(preview(1e12), "1.0000e12");
        assert_eq!(preview(0.), "0.0000");
        assert_eq!(preview(-0.), "-0.0000");

        for value in [
            f64::from_bits(1),
            -f64::from_bits(1),
            f64::MIN_POSITIVE,
            f64::MAX,
            -f64::MAX,
        ] {
            let text = preview(value);
            let parsed: f64 = text.parse().unwrap();
            assert!(text.contains('e') && text.len() <= 24, "{text}");
            assert!(parsed.is_finite() && parsed != 0., "{text}");
            assert_eq!(parsed.is_sign_negative(), value.is_sign_negative());
        }
    }

    #[test]
    fn rendered_readout_distinguishes_display_from_document_changes() {
        fn collect(shape: &egui::Shape, labels: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => labels.push(text.galley.text().to_owned()),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, labels);
                    }
                }
                _ => {}
            }
        }

        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900., 700.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, show);
            },
        );
        let mut labels = Vec::new();
        for shape in output.shapes {
            collect(&shape.shape, &mut labels);
        }
        let text = labels.join("\n");
        for expected in [
            UNITS,
            ANGLES,
            PRECISION,
            EXTREMES,
            SCOPE,
            FIXED,
            READ_ONLY,
            "通常値: 12.3457",
            "極小値: 1.0000e-12",
            "巨大値: 1.0000e12",
        ] {
            assert!(text.contains(expected), "{expected}: {text}");
        }
    }
}
