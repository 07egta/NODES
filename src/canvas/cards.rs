//! Read-only, bounded port previews. No traversal of mesh faces or list contents.
use super::*;
use nodes::model::{Tree, Value};

fn number(v: f64) -> String {
    if v == 0. {
        return "0".into();
    }
    if !(0.001..100_000.).contains(&v.abs()) {
        return format!("{v:.2e}");
    }
    format!("{v:.3}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

fn summary(tree: &Tree) -> String {
    if tree.branches.len() > 1 {
        return format!("{} 枝", tree.branches.len());
    }
    let Some(values) = tree.branches.values().next() else {
        return "空".into();
    };
    match values.as_slice() {
        [] => "空".into(),
        [Value::Number(n)] => number(*n),
        [Value::Point([x, y, z])] => format!("{}  {}  {}", number(*x), number(*y), number(*z)),
        [Value::Text(s)] => s
            .chars()
            .take(15)
            .map(|ch| if ch.is_control() { ' ' } else { ch })
            .collect(),
        [value] => value.kind().label().into(),
        values => format!("{} 個", values.len()),
    }
}

/// Zoomed-out card: category colour over the whole card and the name at a readable screen size.
/// Cards too small for text keep only the colour.
pub(super) fn overview(painter: &egui::Painter, card: Rect, node: &Node, color: Color32) {
    const FONT: f32 = 10.;
    painter.rect_filled(
        card.shrink(1.),
        8,
        color.gamma_multiply(if node.off { 0.06 } else { 0.18 }),
    );
    let area = card.shrink2(egui::vec2(5., 3.));
    if area.width() < 36. || area.height() < FONT {
        return;
    }
    let Some(painter) = clipped_card_painter(painter, area) else {
        return;
    };
    let ink = if node.off {
        theme::muted()
    } else {
        theme::ink()
    };
    let mut job = egui::text::LayoutJob::simple(
        node.name.replace(['\r', '\n'], " "),
        FontId::proportional(FONT),
        ink,
        area.width(),
    );
    job.halign = egui::Align::Center;
    job.wrap.max_rows = ((area.height() / (FONT * 1.45)) as usize).clamp(1, 3);
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let galley = painter.layout_job(job);
    let top = egui::pos2(area.center().x, area.center().y - galley.size().y * 0.5);
    painter.galley(top, galley, ink);
}

/// Drop a trailing explanation such as 「方式 (0:…)」 when the whole label does not fit.
/// The full label stays in the port's hover text.
fn fitting_label<'a>(painter: &egui::Painter, text: &'a str, font: f32, width: f32) -> &'a str {
    let short = match text.find(['(', '（']) {
        Some(at) if at > 0 => text[..at].trim_end(),
        _ => return text,
    };
    let full = painter.layout_no_wrap(text.into(), FontId::proportional(font), Color32::WHITE);
    if full.size().x <= width || short.is_empty() {
        text
    } else {
        short
    }
}

pub(super) fn label(
    painter: &egui::Painter,
    rect: Rect,
    text: &str,
    font: f32,
    color: Color32,
    right: bool,
) {
    let Some(p) = clipped_card_painter(painter, rect) else {
        return;
    };
    let mut job =
        egui::text::LayoutJob::simple(text.into(), FontId::proportional(font), color, rect.width());
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let galley = p.layout_job(job);
    let x = if right {
        rect.right() - galley.size().x
    } else {
        rect.left()
    };
    p.galley(
        egui::pos2(x, rect.center().y - galley.size().y * 0.5),
        galley,
        color,
    );
}

pub(super) fn input(
    painter: &egui::Painter,
    anchor: Pos2,
    zoom: f32,
    node: &Node,
    spec: &InputSpec,
    evaluation: Option<&Evaluation>,
) {
    let source = node.inputs.get(spec.key);
    let show_value = source.is_some() || spec.default.is_none() || zoom <= 0.62;
    let end = if show_value { 108. } else { 85. };
    let area = |x: f32, width: f32| {
        Rect::from_min_size(
            anchor + egui::vec2(x, -13.) * zoom,
            egui::vec2(width, 26.) * zoom,
        )
    };
    let font = (12.5 * zoom).max(8.5);
    let name = area(13., end - 13.);
    label(
        painter,
        name,
        fitting_label(painter, spec.label, font, name.width()),
        font,
        if node.off {
            theme::muted()
        } else {
            theme::ink()
        },
        false,
    );
    if !show_value {
        return;
    }
    let slot = area(111., 92.);
    if !painter.clip_rect().intersects(slot) {
        return;
    }
    let (value, color) = if let Some(id) = source {
        match evaluation.and_then(|e| e.outputs.get(id)) {
            Some(Ok(tree)) => (summary(tree), theme::teal()),
            Some(Err(_)) => ("エラー".into(), theme::error()),
            None => ("接続中".into(), theme::muted()),
        }
    } else if let Some(default) = spec.default {
        (
            number(node.params.get(spec.key).copied().unwrap_or(default)),
            theme::ink(),
        )
    } else {
        (spec.kind.label().into(), theme::muted())
    };
    label(painter, slot, &value, font, color, true);
}

pub(super) fn toggle(
    ui: &mut egui::Ui,
    at: Pos2,
    zoom: f32,
    node: &mut Node,
    spec: &InputSpec,
    default: f64,
) {
    let enabled = node.params.get(spec.key).copied().unwrap_or(default) != 0.;
    let rect = Rect::from_center_size(
        at + egui::vec2(175., 0.) * zoom,
        egui::vec2(54., 22.) * zoom,
    );
    let r = ui.interact(
        rect,
        Id::new(("inline_switch", node.id, spec.key)),
        Sense::click(),
    );
    if r.clicked() {
        node.params
            .insert(spec.key.into(), if enabled { 0. } else { 1. });
    }
    let track = rect.shrink(2. * zoom);
    let p = ui.painter();
    p.rect_filled(
        track,
        track.height() / 2.,
        if enabled {
            theme::teal()
        } else {
            theme::card_border()
        },
    );
    let center = track.center() + egui::vec2(if enabled { 15. } else { -15. }, 0.) * zoom;
    p.circle_filled(center, 6. * zoom, theme::card_bg());
    if r.has_focus() || r.hovered() {
        p.rect_stroke(
            rect,
            rect.height() / 2.,
            Stroke::new(1.0_f32, theme::focus_ring()),
            egui::StrokeKind::Inside,
        );
    }
    r.on_hover_text(if enabled {
        "オン → オフ"
    } else {
        "オフ → オン"
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_is_short_and_preserves_small_nonzero_values() {
        assert_eq!(summary(&Tree::single(Value::Number(3.125))), "3.125");
        assert_ne!(number(0.000000125), "0");
        assert_eq!(
            summary(&Tree::single(Value::Point([1., -2.5, 3.]))),
            "1  -2.5  3"
        );
        assert_eq!(summary(&Tree::single(Value::Text("a\nb".into()))), "a b");
    }
}
