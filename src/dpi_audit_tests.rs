//! Headless common UI DPI fixtures. OS scale is supplied by eframe/winit;
//! user zoom is independent and must never be applied twice.
use eframe::egui::{self, CentralPanel, Context, Pos2, RawInput, Rect, vec2};

const OS_DPI_SCALES: [f32; 4] = [1.0, 1.25, 1.5, 2.0];
const PHYSICAL_VIEWPORT: egui::Vec2 = vec2(1600.0, 1200.0);

fn run_at_dpi(dpi: f32, zoom: f32) -> (egui::FullOutput, f32, egui::Rect, egui::Rect) {
    let ctx = Context::default();
    crate::theme::configure(&ctx, crate::theme::Mode::Melt);
    ctx.set_zoom_factor(zoom);
    let mut label_rect = Rect::NOTHING;
    let mut button_rect = Rect::NOTHING;
    let output = ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                PHYSICAL_VIEWPORT / (dpi * zoom),
            )),
            viewports: std::iter::once((
                egui::ViewportId::ROOT,
                egui::ViewportInfo {
                    native_pixels_per_point: Some(dpi),
                    ..Default::default()
                },
            ))
            .collect(),
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                label_rect = ui.label("DPI 拡大縮小・日本語 Aa").rect;
                button_rect = ui.button("保存 / Save").rect;
                let _ = egui::Window::new("DPI ダイアログ")
                    .default_size(vec2(320.0, 180.0))
                    .show(ctx, |ui| {
                        ui.label("日本語・アイコン・文字");
                        let _ = ui.button("OK");
                    });
            });
        },
    );
    (output, ctx.pixels_per_point(), label_rect, button_rect)
}

#[test]
fn dpi_matrix_keeps_common_ui_in_logical_coordinates() {
    for dpi in OS_DPI_SCALES {
        let (out, pixels_per_point, label, button) = run_at_dpi(dpi, 1.0);
        assert!((pixels_per_point - dpi).abs() < 0.001, "dpi={dpi}");
        assert!(
            out.shapes.len() > 5,
            "missing text, controls or dialog at {dpi}"
        );
        assert!(
            label.width() > 0.0
                && label.height() > 0.0
                && button.width() > 0.0
                && button.height() > 0.0,
            "dpi={dpi}"
        );
        assert!(label.width() >= 80.0 && label.height() >= 12.0, "dpi={dpi}");
        assert!(
            button.width() >= 50.0 && button.height() >= 20.0,
            "dpi={dpi}"
        );
        let screen = PHYSICAL_VIEWPORT / dpi;
        assert!(
            button.max.x < screen.x && button.max.y < screen.y,
            "dpi={dpi}"
        );
        assert!(
            (button.height() * pixels_per_point - button.height() * dpi).abs() < 0.01,
            "control did not scale physically at dpi={dpi}"
        );
    }
}

#[test]
fn user_zoom_multiplies_native_dpi_once() {
    for dpi in OS_DPI_SCALES {
        for zoom in [0.85, 1.0, 1.35] {
            let (_, ppp, _, button) = run_at_dpi(dpi, zoom);
            let expected = dpi * zoom;
            assert!(
                (ppp - expected).abs() < 0.001,
                "dpi={dpi} zoom={zoom} ppp={ppp}"
            );
            assert!(button.height() * ppp >= 20.0, "dpi={dpi} zoom={zoom}");
        }
    }
}
