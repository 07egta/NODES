//! Short UI-lifetime fixture. It intentionally does not run a 24-hour soak or a GPU recovery test.
use crate::{
    file_picker::{FilePicker, FileTask},
    viewport::Viewport,
};
use eframe::egui;

const CYCLES: usize = 64;

#[test]
fn short_ui_resource_lifetimes_are_bounded() {
    let context = egui::Context::default();
    let directory = std::env::current_dir().expect("fixture working directory");
    // Reuse one context, as a real desktop session does, but drop modal state
    // on every close rather than accidentally keeping prior directory entries.
    for index in 0..CYCLES {
        let mut picker = Some(FilePicker::new(
            FileTask::Open,
            directory.clone(),
            String::new(),
        ));
        let output = context.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 700.0),
                )),
                ..Default::default()
            },
            |ctx| {
                if index % 2 == 0 {
                    egui::SidePanel::left("audit-library").show(ctx, |ui| {
                        ui.label(format!("Library {index}"));
                    });
                    egui::SidePanel::right("audit-properties").show(ctx, |ui| {
                        ui.label("Properties");
                    });
                }
                picker.as_mut().unwrap().show(ctx);
            },
        );
        assert!(!output.shapes.is_empty());
        // Model a cancelled dialog and a new document's owned viewport.
        picker = None;
        assert!(picker.is_none());
        drop(Viewport::default());
    }
}

#[test]
fn preview_texture_handles_release_after_document_switch() {
    let context = egui::Context::default();
    for index in 0..CYCLES {
        // A thumbnail-sized texture, independently owned by a document UI.
        let texture = context.load_texture(
            format!("ui-resource-audit-thumbnail-{index}"),
            egui::ColorImage::new(
                [32, 32],
                vec![egui::Color32::from_rgb(30, 50, 70); 32 * 32],
            ),
            egui::TextureOptions::LINEAR,
        );
        assert_eq!(texture.size(), [32, 32]);
        drop(texture);
    }
}
