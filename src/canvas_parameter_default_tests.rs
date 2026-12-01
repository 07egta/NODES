//! Headless checks on the canvas value widget's actual egui text.
use super::parameter_number;
use crate::theme;
use eframe::egui;

fn text_paint(shape: &egui::Shape, expected: &str) -> Option<egui::Color32> {
    match shape {
        egui::Shape::Text(text) if text.galley.text() == expected => {
            Some(text.override_text_color.unwrap_or_else(|| {
                let color = text.galley.job.sections[0].format.color;
                if color == egui::Color32::PLACEHOLDER {
                    text.fallback_color
                } else {
                    color
                }
            }))
        }
        egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| text_paint(shape, expected)),
        _ => None,
    }
}

fn luminance(color: egui::Color32) -> f64 {
    let linear = |channel| {
        let v = f64::from(channel) / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
}

fn visible_contrast(color: egui::Color32, background: egui::Color32) -> f64 {
    let text = luminance(color);
    let background = luminance(background);
    (text.max(background) + 0.05) / (text.min(background) + 0.05)
}

fn value_paint(ctx: &egui::Context, initial: f64, hover: bool) -> egui::Color32 {
    let mut value = initial;
    let rect = egui::Rect::from_min_size(egui::pos2(48., 44.), egui::vec2(85., 24.));
    let event = hover.then(|| egui::Event::PointerMoved(rect.center()));
    let output = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400., 300.),
            )),
            events: event.into_iter().collect(),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let spec = &nodes::model::NodeKind::Number.spec().inputs[0];
                let response = parameter_number(ui, rect, 0, spec, &mut value, 1.);
                assert!(!response.changed());
            });
        },
    );
    assert_eq!(initial.to_bits(), value.to_bits());
    let expected = initial.to_string();
    output
        .shapes
        .iter()
        .find_map(|shape| text_paint(&shape.shape, &expected))
        .expect("numeric text in actual widget output")
}

#[test]
fn default_value_is_muted_but_readable_when_the_widget_is_idle() {
    let ctx = egui::Context::default();
    theme::configure(&ctx, theme::Mode::Melt);
    let passive_default = value_paint(&ctx, 1., false);
    let overridden = value_paint(&ctx, 1.25, false);
    let hovered_default = value_paint(&ctx, 1., true);
    assert_eq!(passive_default, theme::MELT_DIM);
    assert_eq!(overridden, theme::MELT_TEXT);
    assert_eq!(hovered_default, theme::MELT_TEXT);
    let surface = ctx.style().visuals.widgets.inactive.weak_bg_fill;
    assert!(visible_contrast(passive_default, surface) >= 4.5);
    assert!(visible_contrast(passive_default, surface) < visible_contrast(overridden, surface));
}
