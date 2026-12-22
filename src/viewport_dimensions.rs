//! Optional, screen-space annotation of the displayed model's bounding box.
//! This is a size readout, not a point-to-point or surface measurement.
use super::V3;
use eframe::egui::{Color32, FontId, Painter, Pos2, Rect, Stroke, Vec2};
use nodes::print_info;

const AXIS_NAMES: [&str; 3] = ["X", "Y", "Z"];

// Keep the familiar one-decimal CAD readout for ordinary dimensions.
// Small nonzero extents must not look like a flat axis.
fn format_mm(size: f64) -> String {
    if size == 0. {
        "0.0".into()
    } else if size >= 1. {
        format!("{size:.1}")
    } else if size >= 0.001 {
        let label = format!("{size:.4}");
        let trimmed = label.trim_end_matches('0');
        if trimmed.ends_with('.') {
            label[..trimmed.len() + 1].into()
        } else {
            trimmed.into()
        }
    } else {
        format!("{size:.2e}")
    }
}

fn labels(min: V3, max: V3) -> Option<[String; 3]> {
    if (0..3).any(|i| !min[i].is_finite() || !max[i].is_finite() || min[i] > max[i]) {
        return None;
    }
    let sizes = print_info::size_of(min, max);
    sizes
        .iter()
        .all(|size| size.is_finite())
        .then(|| std::array::from_fn(|i| format!("{} {} mm", AXIS_NAMES[i], format_mm(sizes[i]))))
}

fn box_corners(min: V3, max: V3) -> [V3; 8] {
    std::array::from_fn(|corner| {
        std::array::from_fn(|axis| {
            if corner & (1 << axis) == 0 {
                min[axis]
            } else {
                max[axis]
            }
        })
    })
}

#[derive(Debug)]
struct EdgeAnnotation {
    edge: [Pos2; 2],
    line: [Pos2; 2],
    normal: Vec2,
    label: Rect,
}

fn inside(outer: Rect, inner: Rect) -> bool {
    outer.contains(inner.min) && outer.contains(inner.max)
}

fn has_room(bounds: Rect, label: Rect, occupied: &[Rect]) -> bool {
    inside(bounds, label) && occupied.iter().all(|other| !other.intersects(label))
}

fn outside_edge(
    corners: &[Pos2; 8],
    axis: usize,
    line_bounds: Rect,
    label_bounds: Rect,
    label_size: Vec2,
    occupied: &[Rect],
) -> Option<EdgeAnnotation> {
    let bit = 1 << axis;
    let mut best: Option<(f32, EdgeAnnotation)> = None;
    for i in 0..8 {
        if i & bit != 0 {
            continue;
        }
        let edge = [corners[i], corners[i | bit]];
        let vector = edge[1] - edge[0];
        let length = vector.length();
        if !length.is_finite() || length < 10.0 {
            continue;
        }
        let perpendicular = Vec2::new(-vector.y, vector.x) / length;
        for normal in [perpendicular, -perpendicular] {
            // Neither the line nor the label should lie across the projected
            // bounding box. Test all eight corners, not just their center.
            if corners.iter().any(|p| (*p - edge[0]).dot(normal) > 0.75) {
                continue;
            }
            let line = edge.map(|point| point + normal * 13.0);
            if !line.iter().all(|p| line_bounds.contains(*p)) {
                continue;
            }
            let label_offset =
                normal.x.abs() * label_size.x * 0.5 + normal.y.abs() * label_size.y * 0.5 + 4.0;
            let label =
                Rect::from_center_size(line[0] + vector * 0.5 + normal * label_offset, label_size);
            if !has_room(label_bounds, label, occupied) {
                continue;
            }
            if best
                .as_ref()
                .is_none_or(|(best_length, _)| length > *best_length)
            {
                best = Some((
                    length,
                    EdgeAnnotation {
                        edge,
                        line,
                        normal,
                        label,
                    },
                ));
            }
        }
    }
    best.map(|(_, annotation)| annotation)
}

fn fallback_label(
    rect: Rect,
    size: Vec2,
    occupied: &[Rect],
    view_cube: Option<Rect>,
) -> Option<Rect> {
    let top = Pos2::new(rect.max.x - size.x, rect.min.y);
    let first_slot = |start| {
        (0..3).find_map(|index| {
            let label =
                Rect::from_min_size(start + Vec2::new(0., (size.y + 4.) * index as f32), size);
            has_room(rect, label, occupied).then_some(label)
        })
    };
    first_slot(top).or_else(|| {
        let cube = view_cube?;
        first_slot(Pos2::new(top.x, top.y.max(cube.max.y + 4.))).or_else(|| {
            // In a short pane, there may be room to the left but not below.
            first_slot(Pos2::new(top.x.min(cube.min.x - size.x - 4.), top.y))
        })
    })
}

pub(super) fn paint(
    painter: &Painter,
    rect: Rect,
    (min, max): (V3, V3),
    enabled: [bool; 3],
    dark: bool,
    view_cube: Option<Rect>,
    project: impl FnMut(V3) -> Pos2,
) {
    let Some(labels) = labels(min, max) else {
        return;
    };
    let corners = box_corners(min, max).map(project);
    if !corners.iter().all(|p| p.x.is_finite() && p.y.is_finite()) {
        return;
    }
    let line_bounds = rect.shrink(7.);
    let label_bounds = rect.shrink2(Vec2::new(8., 9.));
    if !label_bounds.is_positive() {
        return;
    }
    let bg = if dark {
        Color32::from_rgb(28, 42, 53)
    } else {
        Color32::from_rgb(246, 250, 253)
    };
    let ink = if dark {
        Color32::from_rgb(227, 242, 251)
    } else {
        Color32::from_rgb(35, 65, 82)
    };
    let stroke = Stroke::new(1.0_f32, ink);
    let extension = Stroke::new(0.8_f32, ink.gamma_multiply(0.65));
    let mut occupied = Vec::with_capacity(4);
    // The opaque view cube is painted later. Reserve its actual rectangle
    // so both edge annotations and end-on labels avoid being covered.
    occupied.extend(view_cube);
    for (axis, text) in labels.into_iter().enumerate() {
        if !enabled[axis] {
            continue;
        }
        let galley = painter.layout_no_wrap(text, FontId::proportional(11.0), ink);
        let size = galley.size() + Vec2::new(10., 6.);
        let label = if let Some(annotation) =
            outside_edge(&corners, axis, line_bounds, label_bounds, size, &occupied)
        {
            painter.line_segment(annotation.line, stroke);
            for (edge, end) in annotation.edge.into_iter().zip(annotation.line) {
                painter.line_segment([edge + annotation.normal * 3., end], extension);
                let mark = annotation.normal * 3.;
                painter.line_segment([end - mark, end + mark], stroke);
            }
            annotation.label
        } else if let Some(label) = fallback_label(label_bounds, size, &occupied, view_cube) {
            // End-on or off-screen projection: retain the numeric size
            // without inventing a direction in the current camera view.
            label
        } else {
            continue;
        };
        occupied.push(label);
        painter.rect_filled(label, 4.0, bg);
        painter.galley(label.center() - galley.size() * 0.5, galley, ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translated_box_labels_use_model_millimeters() {
        assert_eq!(
            labels([100., -251., 17.], [140., -221., 29.]),
            Some(["X 40.0 mm".into(), "Y 30.0 mm".into(), "Z 12.0 mm".into()])
        );
        assert!(labels([0.; 3], [1., f64::NAN, 1.]).is_none());
        assert!(labels([0.; 3], [-1., 1., 1.]).is_none());
    }

    #[test]
    fn submillimeter_labels_do_not_round_to_a_flat_axis() {
        assert_eq!(
            labels([0.; 3], [0.001, 0.025, 0.]),
            Some(["X 0.001 mm".into(), "Y 0.025 mm".into(), "Z 0.0 mm".into()])
        );
        assert_eq!(format_mm(0.99999), "1.0");
        assert_eq!(format_mm(1e-8), "1.00e-8");
        assert_eq!(format_mm(-0.), "0.0");
    }

    #[test]
    fn painter_only_displays_enabled_axes_even_if_one_points_end_on() {
        use eframe::egui::{self, Shape};

        fn has_text(shape: &Shape, wanted: &str) -> bool {
            match shape {
                Shape::Vec(children) => children.iter().any(|child| has_text(child, wanted)),
                Shape::Text(text) => text.galley.text() == wanted,
                _ => false,
            }
        }
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(400., 300.));
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let painter = ui.painter_at(rect);
                    paint(
                        &painter,
                        rect,
                        ([0., 0., 0.], [40., 30., 12.]),
                        [true, false, true],
                        true,
                        None,
                        |[x, y, _]| Pos2::new(100. + x as f32 * 2., 90. + y as f32 * 2.),
                    );
                });
            },
        );
        let shows = |label| output.shapes.iter().any(|s| has_text(&s.shape, label));
        assert!(shows("X 40.0 mm"));
        assert!(shows("Z 12.0 mm"));
        assert!(!shows("Y 30.0 mm"));
    }

    #[test]
    fn cube_fallback_keeps_default_slot_and_handles_short_or_too_narrow_panes() {
        let short = Rect::from_min_size(Pos2::ZERO, Vec2::new(200., 28.));
        let size = Vec2::new(52., 15.);
        let standard = fallback_label(short, size, &[], None).unwrap();
        assert_eq!(standard.min, Pos2::new(148., 0.));

        let cube = Rect::from_min_max(Pos2::new(132., 0.), Pos2::new(194., 62.));
        let left = fallback_label(short, size, &[cube], Some(cube)).unwrap();
        assert!(inside(short, left));
        assert!(left.max.x < cube.min.x && !left.intersects(cube));

        let tiny = Rect::from_min_size(Pos2::ZERO, Vec2::new(76., 28.));
        let cube = Rect::from_min_max(Pos2::new(8., 0.), Pos2::new(70., 62.));
        assert!(fallback_label(tiny, size, &[cube], Some(cube)).is_none());
    }

    #[test]
    fn visible_line_sits_outside_the_shape_and_end_on_axis_keeps_a_label() {
        let corners = box_corners([40., 35., 0.], [120., 95., 4.])
            .map(|[x, y, _]| Pos2::new(x as f32, y as f32));
        let viewport = Rect::from_min_max(Pos2::ZERO, Pos2::new(172., 140.));
        let size = Vec2::new(52., 15.);
        let x = outside_edge(&corners, 0, viewport, viewport, size, &[]).unwrap();
        assert!(inside(viewport, x.label));
        assert!(
            corners
                .iter()
                .all(|p| (*p - x.line[0]).dot(x.normal) <= -12.0)
        );
        assert!(outside_edge(&corners, 2, viewport, viewport, size, &[x.label]).is_none());
        let fallback = fallback_label(viewport, size, &[x.label], None).unwrap();
        assert!(inside(viewport, fallback) && !fallback.intersects(x.label));
    }
}
