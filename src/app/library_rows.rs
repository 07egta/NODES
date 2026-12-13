//! The node catalog is large, but only the visible rows need widgets or help.
use crate::{node_shelf, theme, ui_polish};
use eframe::egui::{self, Align, Layout, PointerButton, Rect, Response, Sense, Ui, UiBuilder};
use nodes::model::NodeKind;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Category(&'static str),
    Node(NodeKind),
}

fn rows(kinds: &[NodeKind], grouped: bool) -> Vec<Row> {
    let mut result = Vec::with_capacity(kinds.len());
    let mut last = None;
    for &kind in kinds {
        if grouped {
            let category = kind.spec().category;
            if last != Some(category) {
                result.push(Row::Category(category));
                last = Some(category);
            }
        }
        result.push(Row::Node(kind));
    }
    result
}

fn window(viewport: Rect, pitch: f32, count: usize) -> Range<usize> {
    // Two extra rows keep Tab usable at the edge so focus can reveal the
    // next row, without registering hundreds of invisible buttons.
    let start = ((viewport.min.y / pitch).floor() as usize)
        .saturating_sub(2)
        .min(count);
    let end = ((viewport.max.y / pitch).ceil() as usize)
        .saturating_add(2)
        .min(count)
        .max(start);
    start..end
}

#[derive(Default)]
pub(super) struct Actions {
    pub add: Option<NodeKind>,
    pub favorite: Option<NodeKind>,
    #[cfg(test)]
    painted: usize,
}

fn reveal(ui: &Ui, response: &Response) {
    if response.gained_focus() && !ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
        response.scroll_to_me_animation(None, egui::style::ScrollAnimation::none());
    }
}

fn activated(ui: &Ui, response: &Response) -> bool {
    if !response.clicked() {
        return false;
    }
    if response.clicked_by(PointerButton::Primary) {
        // egui hit-tests the last layout. A scroll or resize can clip the
        // focused row before release, so also verify this frame's target.
        return ui.input(|i| {
            i.events
                .iter()
                .rev()
                .find_map(|event| match event {
                    egui::Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: false,
                        ..
                    } => Some(response.interact_rect.contains(*pos)),
                    _ => None,
                })
                .unwrap_or(false)
        });
    }
    if ui.input(|i| {
        i.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::Key {
                    key: egui::Key::Enter | egui::Key::Space,
                    pressed: true,
                    repeat: true,
                    ..
                }
            )
        })
    }) {
        return false;
    }
    if ui.clip_rect().contains_rect(response.rect) {
        true
    } else {
        response.scroll_to_me_animation(None, egui::style::ScrollAnimation::none());
        false
    }
}

pub(super) fn show(
    ui: &mut Ui,
    viewport: Rect,
    ordered: &[NodeKind],
    grouped: bool,
    starred: impl Fn(NodeKind) -> bool,
) -> Actions {
    let rows = rows(ordered, grouped);
    let height = ui.spacing().interact_size.y.max(23.);
    let pitch = height + ui.spacing().item_spacing.y.max(1.);
    let mut actions = Actions::default();
    if rows.is_empty() {
        return actions;
    }
    let width = ui.available_width().max(1.);
    // Reserve the logical catalog height so the scrollbar and following part
    // controls retain their positions even when the middle has not been built.
    let (_, list) = ui.allocate_space(egui::vec2(width, rows.len() as f32 * pitch));
    for i in window(viewport, pitch, rows.len()) {
        #[cfg(test)]
        {
            actions.painted += 1;
        }
        let rect = Rect::from_min_size(
            list.min + egui::vec2(0., i as f32 * pitch),
            egui::vec2(width, height),
        );
        let builder = UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center));
        match rows[i] {
            Row::Category(category) => {
                let mut child = ui.new_child(builder.id(("library_category", i)));
                child.set_clip_rect(ui.clip_rect().intersect(rect));
                child.label(theme::small(category));
            }
            Row::Node(kind) => {
                // Global IDs are kind-based: a slot can display a different
                // result after scrolling, filtering or toggling favourites.
                let mut child = ui.new_child(builder.id(("library_result", kind as usize)));
                child.set_clip_rect(ui.clip_rect().intersect(rect));
                let spec = kind.spec();
                let starred = starred(kind);
                let star = child
                    .small_button(if starred { "★" } else { "☆" })
                    .on_hover_text(if starred {
                        "お気に入りから外す"
                    } else {
                        "お気に入りに追加"
                    });
                reveal(&child, &star);
                if activated(&child, &star) {
                    actions.favorite = Some(kind);
                }
                let (marker, _) = child.allocate_exact_size(egui::vec2(6., 17.), Sense::hover());
                child
                    .painter()
                    .rect_filled(marker, 2, theme::category_color(spec.category));
                let row_width = child.available_width().max(1.);
                let node = child
                    .add_sized(
                        [row_width, height],
                        egui::Button::new(ui_polish::one_line(spec.label, 10))
                            .truncate()
                            .frame(false),
                    )
                    .on_hover_ui(|ui| {
                        ui.label(format!(
                            "{}\n{}\n{}\n{}",
                            spec.label,
                            spec.description,
                            ui_polish::signature(kind),
                            node_shelf::palette_metadata::category_hint(kind)
                        ));
                    });
                #[cfg(test)]
                for (role, control) in [("node", &node), ("favorite", &star)] {
                    if child.clip_rect().contains(control.rect.center()) {
                        let frame = child.ctx().cumulative_frame_nr();
                        child.ctx().data_mut(|data| {
                            data.insert_temp(
                                egui::Id::new(("library_test_hit", role, kind as usize)),
                                (frame, control.rect.center()),
                            )
                        });
                    }
                }
                reveal(&child, &node);
                if activated(&child, &node) {
                    actions.add = Some(kind);
                }
            }
        }
    }
    actions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_window_stays_bounded_at_both_ends() {
        let view = |top, bottom| Rect::from_min_max(egui::pos2(0., top), egui::pos2(200., bottom));
        assert_eq!(window(view(0., 110.), 25., 900), 0..7);
        assert_eq!(window(view(2250., 2360.), 25., 900), 88..97);
        assert_eq!(window(view(22450., 22560.), 25., 900), 896..900);
        assert_eq!(window(view(27000., 27110.), 25., 900), 900..900);
        assert_eq!(window(view(0., 110.), 25., 0), 0..0);
    }

    #[test]
    fn category_rows_do_not_change_the_order_of_the_filtered_nodes() {
        let same = [
            NodeKind::Point,
            NodeKind::Number,
            NodeKind::Circle,
            NodeKind::Point,
        ];
        for grouped in [true, false] {
            let r = rows(&same, grouped);
            let emitted: Vec<_> = r
                .iter()
                .filter_map(|row| match row {
                    Row::Node(kind) => Some(*kind),
                    Row::Category(_) => None,
                })
                .collect();
            assert_eq!(emitted, same);
        }
    }

    #[test]
    fn large_catalog_allocates_only_the_visible_rows_at_each_desktop_scale() {
        let kinds = NodeKind::library();
        assert!(kinds.len() > 500);
        let mut painted = Vec::new();
        for scale in [1.5, 2.0] {
            let ctx = egui::Context::default();
            theme::configure(&ctx, theme::Mode::Melt);
            let mut raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(220., 260.),
                )),
                ..Default::default()
            };
            raw.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(scale);
            let _out = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let result = egui::ScrollArea::vertical()
                        .max_height(132.)
                        .show_viewport(ui, |ui, viewport| {
                            show(ui, viewport, &kinds, true, |_| false)
                        });
                    painted.push(result.inner.painted);
                    assert!(result.content_size.y > 12000.);
                    assert!(result.inner.add.is_none());
                });
            });
        }
        assert!(painted.iter().all(|n| (4..=12).contains(n)), "{painted:?}");
    }
}
