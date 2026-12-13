//! Small section markers matching assets/ui/workspace-section-icons.svg.
//! Painted as vector paths so there is no texture, loading or DPI dependency.
use crate::theme;
use eframe::egui::{self, Pos2, Rect, RichText, Sense, Stroke};

#[derive(Clone, Copy)]
pub(super) enum Section {
    Library,
    Canvas,
    Preview,
}

pub(super) fn section_title(ui: &mut egui::Ui, section: Section, label: &'static str) {
    if ui.available_width() >= 176. {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(16., 16.), Sense::hover());
        let p = |x: f32, y: f32| Pos2::new(rect.min.x + x, rect.min.y + y);
        let ink = theme::teal();
        let stroke = Stroke::new(1.25_f32, ink);
        let painter = ui.painter();
        let line =
            |a: (f32, f32), b: (f32, f32)| painter.line_segment([p(a.0, a.1), p(b.0, b.1)], stroke);
        match section {
            Section::Library => {
                for (x, y) in [(5., 4.), (8., 8.), (11., 12.)] {
                    line((3., y), (13., y));
                    painter.circle_filled(p(x, y), 1.2, ink);
                }
            }
            Section::Canvas => {
                for (x, y) in [(2.5, 2.5), (9.5, 9.5)] {
                    painter.rect_stroke(
                        Rect::from_min_max(p(x, y), p(x + 4., y + 4.)),
                        0.7,
                        stroke,
                        egui::StrokeKind::Inside,
                    );
                }
                line((6.5, 4.5), (9.5, 4.5));
                line((9.5, 4.5), (11.5, 6.5));
                line((11.5, 6.5), (11.5, 9.5));
            }
            Section::Preview => {
                let points = [
                    (8., 2.),
                    (13.25, 5.),
                    (13.25, 11.),
                    (8., 14.),
                    (2.75, 11.),
                    (2.75, 5.),
                    (8., 2.),
                ];
                for segment in points.windows(2) {
                    line(segment[0], segment[1]);
                }
                line((2.75, 5.), (8., 8.));
                line((8., 8.), (13.25, 5.));
                line((8., 8.), (8., 14.));
            }
        }
    }
    ui.label(RichText::new(label).size(13.).strong().color(theme::ink()));
}

/// Original open N. The graph terminals use the restrained brand accent.
/// Same geometry in the standalone monochrome SVG; the Rust painter picks
/// the current theme's ink so the mark has no hard-coded background.
pub(super) fn brand_mark(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(22., 22.), Sense::hover());
    let f = rect.width() / 32.;
    let p = |x: f32, y: f32| Pos2::new(rect.left() + x * f, rect.top() + y * f);
    let ink = theme::ink();
    for (x, y, w, h) in [(4., 6., 4., 17.), (24., 9., 4., 17.)] {
        ui.painter()
            .rect_filled(Rect::from_min_max(p(x, y), p(x + w, y + h)), 0., ink);
    }
    ui.painter()
        .line_segment([p(6., 6.), p(26., 26.)], Stroke::new(4. * f, ink));
    for pt in [p(6., 6.), p(26., 26.)] {
        ui.painter().circle_filled(pt, 4. * f, theme::ink());
    }
    for pt in [p(6., 26.), p(26., 6.)] {
        ui.painter()
            .circle_stroke(pt, 2. * f, Stroke::new(2. * f, theme::teal()));
    }
}
