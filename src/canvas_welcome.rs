//! The empty canvas guide must fit the canvas, not the application window.
use crate::{melt, theme};
use eframe::egui::{self, Color32, FontId, Rect, Ui, pos2, vec2};

const LABELS: [&str; 2] = ["ノードを追加", "作品例を開く"];
const TIPS: [&str; 2] = [
    "検索してノードを置く  Tab / Ctrl+K",
    "できあがった作品例から始める",
];
const TOOLS: [melt::Tool; 2] = [melt::Tool::Plus, melt::Tool::Open];

pub(super) fn draw(ui: &mut Ui, canvas: Rect) -> [bool; 2] {
    let area = Rect::from_min_max(canvas.min + vec2(8., 6.), canvas.max - vec2(8., 35.));
    let area = area.intersect(ui.clip_rect());
    if area.width() < 64. || area.height() < 34. {
        // Do not leave clipped, focusable buttons under the footer.
        return [false; 2];
    }
    let painter = ui.painter().with_clip_rect(area);
    let font = if theme::is_melt() {
        FontId::proportional(13.)
    } else {
        egui::TextStyle::Button.resolve(ui.style())
    };
    let body = LABELS.map(|label| {
        painter
            .layout_no_wrap(label.into(), font.clone(), Color32::PLACEHOLDER)
            .size()
            .x
    });
    let widths = body.map(|width| {
        width
            + if theme::is_melt() {
                42.
            } else {
                ui.spacing().button_padding.x * 2. + 6.
            }
    });
    let gap = ui.spacing().item_spacing.x.max(5.);
    let height = ui.spacing().interact_size.y.max(28.);
    let stacked = widths[0] + widths[1] + gap + 4. > area.width()
        && widths[0].max(widths[1]) + 4. <= area.width()
        && 2. * height + 6. <= area.height();
    let labels = stacked || widths[0] + widths[1] + gap + 4. <= area.width();
    let widths = if labels { widths } else { [28.; 2] };
    let row_h = if stacked { 2. * height + 6. } else { height };
    let gap = gap.min((area.width() - 56.).max(5.));
    let row_w = widths[0] + widths[1] + gap;
    let header = (area.height() >= row_h + 52.)
        .then(|| {
            painter.layout(
                "ここから、形をつくろう。".into(),
                FontId::proportional(if labels { 21. } else { 15. }),
                theme::ink(),
                area.width(),
            )
        })
        .filter(|g| g.size().y + row_h + 12. <= area.height());
    let examples = [
        "1  Tab でノードを探す（例: 円）",
        "2  右の丸から次の左の丸へつなぐ",
        "3  Ctrl+S で保存。「書き出し」で形を出力",
    ];
    let notes = examples
        .map(|s| painter.layout_no_wrap(s.into(), FontId::proportional(12.), theme::muted()));
    let show_notes =
        area.height() >= row_h + 112. && notes.iter().all(|g| g.size().x <= area.width());
    let head_h = header.as_ref().map_or(0., |g| g.size().y + 14.);
    let notes_h = if show_notes { 62. } else { 0. };
    let top = area.center().y - (row_h + head_h + notes_h) * 0.5;
    if let Some(header) = header {
        painter.galley(
            pos2(area.center().x - header.size().x * 0.5, top),
            header,
            theme::ink(),
        );
    }
    let y = top + head_h;
    let mut clicked = [false; 2];
    for i in 0..2 {
        let cell_x = if stacked {
            area.center().x - widths[i] * 0.5
        } else {
            area.center().x - row_w * 0.5 + if i == 0 { 0. } else { widths[0] + gap }
        };
        let cell_y = y + if stacked && i == 1 { height + 6. } else { 0. };
        let cell = Rect::from_min_size(pos2(cell_x, cell_y), vec2(widths[i], height));
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .id(("canvas_welcome_action", i))
                .max_rect(cell)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        child.set_clip_rect(area.intersect(cell));
        let response = melt::tool_button(&mut child, TOOLS[i], LABELS[i], TIPS[i], i == 0, labels);
        #[cfg(test)]
        ui.ctx().data_mut(|data| {
            data.insert_temp(
                egui::Id::new(("canvas_welcome_hit", i)),
                (response.interact_rect, response.id),
            )
        });
        clicked[i] = response.clicked();
    }
    if show_notes {
        for (i, galley) in notes.into_iter().enumerate() {
            painter.galley(
                pos2(
                    area.center().x - galley.size().x * 0.5,
                    y + row_h + 14. + 16. * i as f32,
                ),
                galley,
                theme::muted(),
            );
        }
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(
        ctx: &egui::Context,
        size: egui::Vec2,
        scale: f32,
        events: Vec<egui::Event>,
    ) -> [bool; 2] {
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(640., 480.))),
            focused: true,
            events,
            ..Default::default()
        };
        raw.viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(scale);
        let mut clicked = [false; 2];
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let (canvas, _) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
                clicked = draw(ui, canvas);
            });
        });
        clicked
    }

    fn hit(ctx: &egui::Context, index: usize) -> (Rect, egui::Id) {
        ctx.data(|data| data.get_temp(egui::Id::new(("canvas_welcome_hit", index))))
            .expect("startup action not painted")
    }

    #[test]
    fn wide_and_narrow_guides_keep_both_actions_clickable_above_the_footer() {
        for mode in [theme::Mode::Melt, theme::Mode::Light, theme::Mode::Dark] {
            for (w, h) in [
                (88., 96.),
                (140., 120.),
                (183., 155.),
                (318., 240.),
                (700., 360.),
            ] {
                for scale in [1.25, 1.5, 2.] {
                    let ctx = egui::Context::default();
                    theme::configure(&ctx, mode);
                    let size = vec2(w, h);
                    frame(&ctx, size, scale, vec![]);
                    frame(&ctx, size, scale, vec![]);
                    let [left, right] = [hit(&ctx, 0).0, hit(&ctx, 1).0];
                    assert!(
                        !left.intersects(right),
                        "{mode:?} {size:?} {scale} {left:?} {right:?}"
                    );
                    for i in 0..2 {
                        let (rect, id) = hit(&ctx, i);
                        assert!(
                            rect.width() >= 26. && rect.height() >= 26. && rect.bottom() <= h - 22.,
                            "{mode:?} {size:?} {scale} {rect:?}"
                        );
                        let pos = rect.center();
                        let event = |pressed| egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        };
                        frame(
                            &ctx,
                            size,
                            scale,
                            vec![egui::Event::PointerMoved(pos), event(true)],
                        );
                        let expected = [i == 0, i == 1];
                        assert_eq!(
                            frame(&ctx, size, scale, vec![event(false)]),
                            expected,
                            "mouse {mode:?} {size:?} {scale}"
                        );
                        ctx.memory_mut(|m| m.request_focus(id));
                        let key = |pressed| egui::Event::Key {
                            key: egui::Key::Enter,
                            physical_key: None,
                            pressed,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        };
                        assert_eq!(
                            frame(&ctx, size, scale, vec![key(true)]),
                            expected,
                            "key {mode:?} {size:?} {scale}"
                        );
                        frame(&ctx, size, scale, vec![key(false)]);
                    }
                }
            }
        }
    }
}
