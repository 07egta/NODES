//! Melt 3D style widgets and small painters shared by the canvas and the panels.
use crate::{
    node_icons::{self, Part},
    theme,
};
use eframe::egui::{
    self, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, Ui,
};
use nodes::model::{DataType, Graph, NodeId};
use std::collections::BTreeMap;

/// Port outline per data type, so the type is readable without colour alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marker {
    Circle,
    Diamond,
    Pill,
    Square,
    Triangle,
    DownTriangle,
    Pentagon,
    Hexagon,
    Octagon,
    Cross,
    Ring,
    VerticalPill,
    Parallelogram,
}

/// Stable, non-colour cue for every declared port type. The type tooltip and
/// help legend remain available when a small canvas zoom obscures the outline.
pub fn marker_of(kind: DataType) -> Marker {
    match kind {
        DataType::Number => Marker::Circle,
        DataType::Point => Marker::Diamond,
        DataType::Curve => Marker::Pill,
        DataType::Surface => Marker::Square,
        DataType::Mesh => Marker::Triangle,
        DataType::Brep => Marker::DownTriangle,
        DataType::Geometry => Marker::Pentagon,
        DataType::Solid => Marker::Hexagon,
        DataType::DisplayGeometry => Marker::Octagon,
        DataType::Cage => Marker::Cross,
        DataType::Any => Marker::Ring,
        DataType::Gcode => Marker::VerticalPill,
        DataType::Plane => Marker::Parallelogram,
    }
}

fn radius(r: f32) -> CornerRadius {
    CornerRadius::same(r.round().clamp(0.0, 255.0) as u8)
}

/// Draws a port marker centred on `center` with half-size `r`.
pub fn port_marker(
    painter: &Painter,
    center: Pos2,
    r: f32,
    kind: DataType,
    fill: Color32,
    color: Color32,
    width: f32,
) {
    let stroke = Stroke::new(width, color);
    match marker_of(kind) {
        Marker::Circle => {
            painter.circle_filled(center, r, fill);
            painter.circle_stroke(center, r, stroke);
        }
        Marker::Diamond => {
            let d = r * 1.3;
            painter.add(Shape::convex_polygon(
                vec![
                    center + egui::vec2(0.0, -d),
                    center + egui::vec2(d, 0.0),
                    center + egui::vec2(0.0, d),
                    center + egui::vec2(-d, 0.0),
                ],
                fill,
                stroke,
            ));
        }
        Marker::Pill => {
            let rect = Rect::from_center_size(center, egui::vec2(r * 2.8, r * 1.8));
            painter.rect(rect, radius(r * 0.9), fill, stroke, StrokeKind::Inside);
        }
        Marker::Square => {
            let rect = Rect::from_center_size(center, egui::vec2(r * 1.9, r * 1.9));
            painter.rect(rect, radius(r * 0.3), fill, stroke, StrokeKind::Inside);
        }
        Marker::Triangle
        | Marker::DownTriangle
        | Marker::Pentagon
        | Marker::Hexagon
        | Marker::Octagon => {
            let (sides, start) = match marker_of(kind) {
                Marker::Triangle => (3, -std::f32::consts::FRAC_PI_2),
                Marker::DownTriangle => (3, std::f32::consts::FRAC_PI_2),
                Marker::Pentagon => (5, -std::f32::consts::FRAC_PI_2),
                Marker::Hexagon => (6, 0.0),
                _ => (8, std::f32::consts::FRAC_PI_8),
            };
            let points = (0..sides)
                .map(|i| {
                    let angle = start + std::f32::consts::TAU * i as f32 / sides as f32;
                    center + egui::vec2(angle.cos(), angle.sin()) * (r * 1.25)
                })
                .collect();
            painter.add(Shape::convex_polygon(points, fill, stroke));
        }
        Marker::Cross => {
            let rect = Rect::from_center_size(center, egui::vec2(r * 1.9, r * 1.9));
            painter.rect(rect, radius(r * 0.15), fill, stroke, StrokeKind::Inside);
            let detail = Stroke::new(
                width,
                if color == fill {
                    theme::canvas_bg()
                } else {
                    color
                },
            );
            painter.line_segment(
                [
                    center - egui::vec2(r * 0.55, 0.0),
                    center + egui::vec2(r * 0.55, 0.0),
                ],
                detail,
            );
            painter.line_segment(
                [
                    center - egui::vec2(0.0, r * 0.55),
                    center + egui::vec2(0.0, r * 0.55),
                ],
                detail,
            );
        }
        Marker::Ring => {
            painter.circle_filled(center, r, fill);
            painter.circle_stroke(center, r, stroke);
            let detail = if color == fill {
                theme::canvas_bg()
            } else {
                color
            };
            painter.circle_stroke(center, r * 0.44, Stroke::new(width * 0.75, detail));
        }
        Marker::VerticalPill => {
            let rect = Rect::from_center_size(center, egui::vec2(r * 1.35, r * 2.65));
            painter.rect(rect, radius(r * 0.65), fill, stroke, StrokeKind::Inside);
        }
        Marker::Parallelogram => {
            // A sheared quad reads as a plane seen at an angle.
            let (w, h, shear) = (r * 1.1, r * 0.8, r * 0.45);
            painter.add(Shape::convex_polygon(
                vec![
                    center + egui::vec2(-w + shear, -h),
                    center + egui::vec2(w + shear, -h),
                    center + egui::vec2(w - shear, h),
                    center + egui::vec2(-w - shear, h),
                ],
                fill,
                stroke,
            ));
        }
    }
}

/// Colour of a wire carrying `kind`, dimmed when idle and full when selected.
pub fn wire_color(kind: DataType, selected: bool) -> Color32 {
    let base = theme::port_color(kind);
    if selected {
        base
    } else {
        base.gamma_multiply(0.7)
    }
}

/// Wire width: thicker when selected.
pub fn wire_width(selected: bool) -> f32 {
    if selected { 3.2 } else { 1.8 }
}

/// A node is blocked by its real, active wired or named dependency.
pub fn failed_input(
    graph: &Graph,
    node: &nodes::model::Node,
    is_failed: &dyn Fn(NodeId) -> bool,
    remote_inputs: &BTreeMap<NodeId, NodeId>,
) -> Option<NodeId> {
    if node.off || node.baked.is_some() {
        return None;
    }
    node.kind
        .spec()
        .inputs
        .iter()
        .take(nodes::cluster::real_input_count(graph, node))
        .filter_map(|spec| node.inputs.get(spec.key).copied())
        .find(|&source| source != node.id && is_failed(source))
        .or_else(|| remote_inputs.get(&node.id).copied())
}

/// Follows failed inputs upstream until a node whose own inputs are all fine: the root cause.
/// A malformed dependency cycle has no root; in that case keep the hovered node.
pub fn root_cause(
    graph: &Graph,
    is_failed: &dyn Fn(NodeId) -> bool,
    remote_inputs: &BTreeMap<NodeId, NodeId>,
    start: NodeId,
) -> NodeId {
    let mut current = start;
    let mut by_id = None;
    for step in 0..graph.nodes.len() {
        // Shallow tooltips need no allocation. Deep walks must not linearly rescan the
        // entire graph at each hop.
        let node = if step < 32 {
            graph.node(current)
        } else {
            by_id
                .get_or_insert_with(|| {
                    let mut index = BTreeMap::new();
                    for node in &graph.nodes {
                        index.entry(node.id).or_insert(node);
                    }
                    index
                })
                .get(&current)
                .copied()
        };
        let Some(node) = node else {
            return current;
        };
        match failed_input(graph, node, is_failed, remote_inputs) {
            Some(next) => current = next,
            _ => return current,
        }
    }
    // After as many hops as there are nodes, a remaining in-graph ID was already
    // visited. A missing source still produces the same dangling-source fallback.
    if graph.node(current).is_some() {
        start
    } else {
        current
    }
}

/// Root errors are red; blocked downstream nodes use the muted theme token.
pub fn error_badge(painter: &Painter, card: Rect, zoom: f32, blocked: bool) -> Rect {
    let center = card.right_top() + egui::vec2(-3.0, 3.0) * zoom;
    let r = (5.5 * zoom).max(3.5);
    painter.circle_filled(center, r + 1.5, theme::canvas_bg());
    painter.circle_filled(
        center,
        r,
        if blocked {
            theme::muted()
        } else {
            theme::error()
        },
    );
    Rect::from_center_size(center, egui::vec2(r * 2.0 + 6.0, r * 2.0 + 6.0))
}

/// How much of a card is drawn at a zoom level: the whole card, the header only, or just the shape.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lod {
    Full,
    Header,
    Shape,
}

/// Level of detail for the canvas zoom. While a wire is being pulled every port stays visible.
pub fn lod(zoom: f32, connecting: bool) -> Lod {
    if connecting {
        Lod::Full
    } else if zoom < 0.38 {
        Lod::Shape
    } else if zoom < 0.62 {
        Lod::Header
    } else {
        Lod::Full
    }
}

const EYE: &[Part] = &[
    Part::Line(&[
        [0.06, 0.5],
        [0.28, 0.3],
        [0.5, 0.24],
        [0.72, 0.3],
        [0.94, 0.5],
        [0.72, 0.7],
        [0.5, 0.76],
        [0.28, 0.7],
        [0.06, 0.5],
    ]),
    Part::Ring([0.5, 0.5, 0.13]),
];
const EYE_OFF: &[Part] = &[Part::Line(&[[0.15, 0.85], [0.85, 0.15]])];

/// The per-node preview eye: open when the node is shown, struck through when hidden.
pub fn eye(painter: &Painter, rect: Rect, shown: bool, color: Color32) {
    node_icons::draw(painter, rect, EYE, color);
    if !shown {
        node_icons::draw(painter, rect, EYE_OFF, color);
    }
}

/// Toolbar glyphs, drawn from the same stroke tables as the node icons.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Plus,
    Open,
    Save,
    Export,
    Library,
    Cube,
    Diag,
    Grid,
    Map,
    Fit,
}

impl Tool {
    // "on" also highlights the empty-canvas Add action. Only persistent
    // visibility controls should announce a state.
    fn visibility(self, on: bool) -> Option<bool> {
        match self {
            Self::Library | Self::Cube | Self::Diag | Self::Grid | Self::Map => Some(on),
            Self::Plus | Self::Open | Self::Save | Self::Export | Self::Fit => None,
        }
    }

    fn glyph(self) -> &'static [Part] {
        match self {
            Tool::Plus => &[
                Part::Line(&[[0.5, 0.125], [0.5, 0.875]]),
                Part::Line(&[[0.125, 0.5], [0.875, 0.5]]),
            ],
            Tool::Open => &[
                Part::Line(&[
                    [0.09, 0.81],
                    [0.09, 0.19],
                    [0.38, 0.19],
                    [0.5, 0.31],
                    [0.81, 0.31],
                    [0.81, 0.47],
                ]),
                Part::Line(&[
                    [0.09, 0.81],
                    [0.21, 0.47],
                    [0.94, 0.47],
                    [0.82, 0.81],
                    [0.09, 0.81],
                ]),
            ],
            Tool::Save => &[
                Part::Line(&[
                    [0.125, 0.125],
                    [0.69, 0.125],
                    [0.875, 0.31],
                    [0.875, 0.875],
                    [0.125, 0.875],
                    [0.125, 0.125],
                ]),
                Part::Line(&[[0.31, 0.125], [0.31, 0.37], [0.63, 0.37], [0.63, 0.125]]),
                Part::Line(&[[0.31, 0.875], [0.31, 0.59], [0.69, 0.59], [0.69, 0.875]]),
            ],
            Tool::Export => node_icons::EXPORT,
            Tool::Library => &[
                // Keep the cross-shaped gap open even on the compact toolbar.
                Part::Line(&[
                    [0.125, 0.125],
                    [0.4, 0.125],
                    [0.4, 0.4],
                    [0.125, 0.4],
                    [0.125, 0.125],
                ]),
                Part::Line(&[
                    [0.6, 0.125],
                    [0.875, 0.125],
                    [0.875, 0.4],
                    [0.6, 0.4],
                    [0.6, 0.125],
                ]),
                Part::Line(&[
                    [0.125, 0.6],
                    [0.4, 0.6],
                    [0.4, 0.875],
                    [0.125, 0.875],
                    [0.125, 0.6],
                ]),
                Part::Line(&[
                    [0.6, 0.6],
                    [0.875, 0.6],
                    [0.875, 0.875],
                    [0.6, 0.875],
                    [0.6, 0.6],
                ]),
            ],
            Tool::Cube => node_icons::BOX,
            Tool::Diag => &[Part::Line(&[
                [0.08, 0.55],
                [0.3, 0.55],
                [0.4, 0.2],
                [0.58, 0.85],
                [0.68, 0.5],
                [0.92, 0.5],
            ])],
            Tool::Grid => &[
                Part::Dot([0.2, 0.2]),
                Part::Dot([0.5, 0.2]),
                Part::Dot([0.8, 0.2]),
                Part::Dot([0.2, 0.5]),
                Part::Dot([0.5, 0.5]),
                Part::Dot([0.8, 0.5]),
                Part::Dot([0.2, 0.8]),
                Part::Dot([0.5, 0.8]),
                Part::Dot([0.8, 0.8]),
            ],
            Tool::Map => &[
                Part::Line(&[[0.1, 0.2], [0.9, 0.2], [0.9, 0.8], [0.1, 0.8], [0.1, 0.2]]),
                Part::Line(&[
                    [0.43, 0.39],
                    [0.73, 0.39],
                    [0.73, 0.63],
                    [0.43, 0.63],
                    [0.43, 0.39],
                ]),
            ],
            Tool::Fit => &[
                Part::Line(&[[0.125, 0.39], [0.125, 0.125], [0.39, 0.125]]),
                Part::Line(&[[0.61, 0.125], [0.875, 0.125], [0.875, 0.39]]),
                Part::Line(&[[0.875, 0.61], [0.875, 0.875], [0.61, 0.875]]),
                Part::Line(&[[0.39, 0.875], [0.125, 0.875], [0.125, 0.61]]),
            ],
        }
    }
}

/// Fill and edge of a Melt button from its hover / chosen amounts (0..1) and press state.
pub fn button_colors(hot: f32, on: f32, pressed: bool) -> (Color32, Color32) {
    let hot = hot.clamp(0.0, 1.0);
    let on = on.clamp(0.0, 1.0);
    let base = if pressed {
        theme::BTN_DOWN
    } else {
        theme::BTN_FILL.lerp_to_gamma(theme::BTN_HOT, hot)
    };
    let fill = base.lerp_to_gamma(theme::BTN_ON, on);
    let edge = theme::BTN_EDGE
        .lerp_to_gamma(theme::MELT_DIM, hot * 0.45)
        .lerp_to_gamma(theme::BTN_ON_EDGE, on);
    (fill, edge)
}

fn tool_rail(rect: Rect) -> Rect {
    Rect::from_center_size(
        egui::pos2(rect.left() + 4.75, rect.center().y),
        egui::vec2(2.0, 10.0),
    )
}

// The common painter includes margins. Center a 20-point drawing box in
// the existing 16-point slot without moving labels or changing click targets.
fn tool_art(slot: Rect) -> Rect {
    Rect::from_center_size(slot.center(), egui::vec2(20.0, 20.0))
}

/// Make the action name available even when the compact toolbar hides labels.
/// Keyboard hints yield to the normal hover help as soon as the pointer moves.
fn tool_help(
    response: Response,
    label: &str,
    tip: &str,
    icon_only: bool,
    explicitly_focused: bool,
    visibility: Option<bool>,
) -> Response {
    // Callers flip visibility on click just after this function returns.
    // Announce the new state in that event, not the previous frame's value.
    let visibility = visibility.map(|shown| shown ^ response.clicked());
    response.widget_info(|| match visibility {
        Some(shown) => {
            egui::WidgetInfo::selected(egui::WidgetType::Button, response.enabled(), shown, label)
        }
        None => egui::WidgetInfo::labeled(egui::WidgetType::Button, response.enabled(), label),
    });
    let title = |ui: &mut Ui| {
        if let Some(shown) = visibility {
            let state = if shown { "表示中" } else { "非表示" };
            ui.label(format!("{label}：{state}"));
        } else {
            ui.label(label);
        }
    };
    if icon_only && response.has_focus() && response.enabled() {
        let key = response.id.with("tool_focus_hint");
        let gained = explicitly_focused || response.gained_focus();
        let dismiss = (response.clicked() && visibility.is_none())
            || response.ctx.input(|i| {
                i.key_pressed(egui::Key::Escape)
                    || i.events.iter().any(|event| {
                        matches!(
                            event,
                            egui::Event::PointerMoved(_) | egui::Event::PointerButton { .. }
                        )
                    })
            });
        let show = response.ctx.data_mut(|data| {
            if dismiss && !explicitly_focused {
                data.remove::<bool>(key);
            } else if gained {
                data.insert_temp(key, true);
            }
            data.get_temp::<bool>(key).unwrap_or(false)
        });
        if show && !response.hovered() {
            egui::Tooltip::for_widget(&response).show(title);
            return response;
        }
    }
    if icon_only && visibility.is_some() {
        response.on_hover_ui(|ui| {
            title(ui);
            ui.label(tip);
        })
    } else {
        response.on_hover_text(tip)
    }
}

/// Icon with optional label. Hover strengthens the edge, selection adds a
/// short rail and keyboard focus has an independent continuous inner ring.
/// `on` marks a toggle that is switched on. With `show_label` false only the icon is drawn.
/// Other themes use the current egui selectable button visuals.
pub fn tool_button(
    ui: &mut Ui,
    tool: Tool,
    label: &str,
    tip: &str,
    on: bool,
    show_label: bool,
) -> Response {
    tool_button_focused(ui, tool, label, tip, on, show_label, false)
}

pub(super) fn tool_button_focused(
    ui: &mut Ui,
    tool: Tool,
    label: &str,
    tip: &str,
    on: bool,
    show_label: bool,
    request_focus: bool,
) -> Response {
    let visibility = tool.visibility(on);
    if !theme::is_melt() {
        if show_label {
            let response = ui.selectable_label(on, label);
            if request_focus && response.enabled() {
                response.request_focus();
            }
            return response.on_hover_text(tip);
        }
        // Draw the same selected button frame, but emit a single named
        // accessibility event instead of the empty button's anonymous one.
        let response = ui.add_sized([28.0, 28.0], |ui: &mut Ui| {
            let response = ui.allocate_response(
                egui::vec2(28., ui.spacing().interact_size.y.max(28.)),
                Sense::click(),
            );
            if request_focus && response.enabled() {
                response.request_focus();
            }
            let v = ui.style().interact_selectable(&response, on);
            if ui.visuals().button_frame {
                ui.painter().rect(
                    response.rect.expand(v.expansion),
                    v.corner_radius,
                    v.weak_bg_fill,
                    v.bg_stroke,
                    StrokeKind::Inside,
                );
            }
            // Light uses the same fill for hover and selection. Keep the
            // state visible under the pointer without dimming the glyph.
            if on && tool != Tool::Plus {
                ui.painter()
                    .rect_filled(tool_rail(response.rect), 1, v.fg_stroke.color);
            }
            response
        });
        let icon_rect = Rect::from_center_size(response.rect.center(), egui::vec2(16.0, 16.0));
        node_icons::draw(
            ui.painter(),
            tool_art(icon_rect),
            tool.glyph(),
            ui.style().interact(&response).fg_stroke.color,
        );
        return tool_help(response, label, tip, true, request_focus, visibility);
    }
    let enabled = ui.is_enabled();
    let galley = show_label.then(|| {
        ui.painter().layout_no_wrap(
            label.to_owned(),
            FontId::proportional(13.0),
            Color32::PLACEHOLDER,
        )
    });
    let icon_size = 16.0;
    let width = match &galley {
        Some(g) => 10.0 + icon_size + 6.0 + g.size().x + 10.0,
        None => 28.0,
    };
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(width, 28.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    // Focus must be requested before painting and emitting the widget info.
    if request_focus && enabled {
        resp.request_focus();
    }
    let ctx = ui.ctx();
    let hot = ctx.animate_value_with_time(
        resp.id.with("hot"),
        if resp.hovered() && enabled { 1.0 } else { 0.0 },
        theme::motion_secs(ctx, 0.10),
    );
    let on_t = ctx.animate_value_with_time(
        resp.id.with("on"),
        if on { 1.0 } else { 0.0 },
        theme::motion_secs(ctx, 0.12),
    );
    let pressed = enabled && resp.is_pointer_button_down_on();
    // Reserve strong colour for the small persistent mark, not the whole
    // toolbar when several panels are visible at once.
    let (fill, edge) = button_colors(hot, on_t * 0.18, pressed);
    let weight: f32 = if enabled && resp.hovered() && !resp.has_focus() {
        1.5
    } else {
        1.0
    };
    ui.painter()
        .rect(rect, 6, fill, Stroke::new(weight, edge), StrokeKind::Inside);
    if on {
        ui.painter().rect_filled(
            tool_rail(rect),
            1,
            if enabled {
                theme::BTN_ON_EDGE
            } else {
                theme::MELT_DIM
            },
        );
    }
    if enabled && resp.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            5,
            Stroke::new(2.0_f32, theme::MELT_FOCUS),
            StrokeKind::Inside,
        );
    }
    let ink = if !enabled {
        theme::MELT_DIM.gamma_multiply(0.5)
    } else if on {
        Color32::WHITE
    } else {
        theme::MELT_TEXT.lerp_to_gamma(Color32::WHITE, hot * 0.6)
    };
    let icon_rect = if galley.is_some() {
        Rect::from_min_size(
            egui::pos2(rect.left() + 10.0, rect.center().y - icon_size / 2.0),
            egui::vec2(icon_size, icon_size),
        )
    } else {
        Rect::from_center_size(rect.center(), egui::vec2(icon_size, icon_size))
    };
    node_icons::draw(ui.painter(), tool_art(icon_rect), tool.glyph(), ink);
    if let Some(g) = galley {
        let pos = egui::pos2(icon_rect.right() + 6.0, rect.center().y - g.size().y / 2.0);
        ui.painter().galley(pos, g, ink);
    }
    tool_help(resp, label, tip, !show_label, request_focus, visibility)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_states_follow_the_melt_tokens() {
        let (idle, idle_edge) = button_colors(0.0, 0.0, false);
        assert_eq!(idle, theme::BTN_FILL);
        assert_eq!(idle_edge, theme::BTN_EDGE);
        let (hot, _) = button_colors(1.0, 0.0, false);
        assert_eq!(hot, theme::BTN_HOT);
        let (on, on_edge) = button_colors(0.0, 1.0, false);
        assert_eq!(on, theme::BTN_ON);
        assert_eq!(on_edge, theme::BTN_ON_EDGE);
        let (down, _) = button_colors(1.0, 0.0, true);
        assert_eq!(down, theme::BTN_DOWN);
    }

    fn paint_tools(
        ctx: &egui::Context,
        time: f64,
        events: Vec<egui::Event>,
        enabled: bool,
    ) -> ([Response; 2], egui::FullOutput) {
        let mut controls = None;
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(720.0, 440.0))),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::TopBottomPanel::top("tools").show(ctx, |ui| {
                    ui.add_enabled_ui(enabled, |ui| {
                        ui.horizontal(|ui| {
                            controls = Some([
                                tool_button(ui, Tool::Open, "開く", "開く", false, false),
                                tool_button(ui, Tool::Save, "保存", "保存", false, true),
                            ]);
                        });
                    });
                });
            },
        );
        (controls.unwrap(), out)
    }

    fn button_rect(output: &egui::FullOutput, target: Rect) -> Option<&egui::epaint::RectShape> {
        output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Rect(printed) if printed.rect == target => Some(printed),
            _ => None,
        })
    }

    fn focus_ring(output: &egui::FullOutput, button: &Response) -> bool {
        button_rect(output, button.rect.shrink(1.0)).is_some_and(|shape| {
            shape.stroke == Stroke::new(2.0_f32, theme::MELT_FOCUS)
                && shape.fill == Color32::TRANSPARENT
        })
    }

    fn key_press(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn melt_toolbar_marks_keyboard_focus_and_keeps_enter_activation() {
        let ctx = egui::Context::default();
        theme::configure(&ctx, theme::Mode::Melt);
        paint_tools(&ctx, 0.0, vec![], true);
        let ([open, save], idle) = paint_tools(&ctx, 0.5, vec![], true);
        assert!(!focus_ring(&idle, &open) && !focus_ring(&idle, &save));

        let ([open, save], first) = paint_tools(&ctx, 1.0, vec![key_press(egui::Key::Tab)], true);
        assert!(open.has_focus() && !save.has_focus());
        assert!(focus_ring(&first, &open) && !focus_ring(&first, &save));

        let ([open, save], second) = paint_tools(&ctx, 1.5, vec![key_press(egui::Key::Tab)], true);
        assert!(!open.has_focus() && save.has_focus());
        assert!(!focus_ring(&second, &open) && focus_ring(&second, &save));

        let ([open, save], _) = paint_tools(&ctx, 2.0, vec![key_press(egui::Key::Enter)], true);
        assert!(!open.clicked() && save.clicked());
    }

    #[test]
    fn compact_keyboard_focus_names_the_action_without_mouse_hover() {
        for mode in theme::Mode::ALL {
            let ctx = egui::Context::default();
            theme::configure(&ctx, mode);
            theme::set_reduce_motion(&ctx, true);
            paint_tools(&ctx, 0., vec![], true);
            let ([open, _], first) = paint_tools(&ctx, 0.1, vec![key_press(egui::Key::Tab)], true);
            assert!(open.has_focus() && !open.hovered());
            assert_eq!(first.platform_output.events.len(), 1);
            assert!(
                first.platform_output.events_description().contains("開く"),
                "{mode:?}"
            );
            let shows_name = |out: &egui::FullOutput| {
                out.shapes
                    .iter()
                    .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text()=="開く"))
            };
            let (_, focused) = paint_tools(&ctx, 0.2, vec![], true);
            assert!(shows_name(&focused), "{mode:?}");
            paint_tools(&ctx, 0.3, vec![key_press(egui::Key::Escape)], true);
            let (_, dismissed) = paint_tools(&ctx, 0.4, vec![], true);
            assert!(!shows_name(&dismissed), "{mode:?}");
        }
    }

    #[test]
    fn compact_toggle_reports_visibility_and_updates_the_keyboard_hint() {
        // The Add action can be highlighted without being a toggle.
        assert_eq!(Tool::Plus.visibility(true), None);
        for mode in theme::Mode::ALL {
            let ctx = egui::Context::default();
            theme::configure(&ctx, mode);
            theme::set_reduce_motion(&ctx, true);
            let frame = |time, on, events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(360., 240.))),
                        time: Some(time),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::TopBottomPanel::top("tools").show(ctx, |ui| {
                            tool_button(ui, Tool::Grid, "格子", "格子を切り替え", on, false);
                        });
                    },
                )
            };
            let check = |out: egui::FullOutput, shown| {
                assert_eq!(out.platform_output.events.len(), 1);
                let info = out.platform_output.events[0].widget_info();
                assert_eq!(info.label.as_deref(), Some("格子"));
                assert_eq!(info.selected, Some(shown), "{mode:?}");
            };
            let hint = |out: egui::FullOutput, text: &str| {
                out.shapes
                    .iter()
                    .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == text))
            };
            frame(0., false, vec![]);
            check(frame(0.1, false, vec![key_press(egui::Key::Tab)]), false);
            assert!(hint(frame(0.2, false, vec![]), "格子：非表示"));
            check(frame(0.3, false, vec![key_press(egui::Key::Enter)]), true);
            assert!(hint(frame(0.4, true, vec![]), "格子：表示中"));
            frame(0.5, true, vec![key_press(egui::Key::Escape)]);
            assert!(!hint(frame(0.6, true, vec![]), "格子：表示中"));
        }
    }

    #[test]
    fn melt_toolbar_preserves_idle_and_pressed_paint_without_a_disabled_ring() {
        let ctx = egui::Context::default();
        theme::configure(&ctx, theme::Mode::Melt);
        paint_tools(&ctx, 0.0, vec![], true);
        let ([open, _], idle) = paint_tools(&ctx, 0.5, vec![], true);
        let base = button_rect(&idle, open.rect).unwrap();
        assert_eq!(
            (base.fill, base.stroke.color),
            (theme::BTN_FILL, theme::BTN_EDGE)
        );

        let pos = open.rect.center();
        let pointer = |pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let ([open, _], pressed) = paint_tools(
            &ctx,
            1.0,
            vec![egui::Event::PointerMoved(pos), pointer(true)],
            true,
        );
        assert!(open.is_pointer_button_down_on());
        assert_eq!(
            button_rect(&pressed, open.rect).unwrap().fill,
            theme::BTN_DOWN
        );

        let ([open, _], released) = paint_tools(&ctx, 1.5, vec![pointer(false)], true);
        assert!(open.clicked());
        open.request_focus();
        let ([open, _], focused) = paint_tools(&ctx, 2.0, vec![], true);
        assert!(open.has_focus());
        assert!(focus_ring(&focused, &open));
        let ([open, save], disabled) =
            paint_tools(&ctx, 2.5, vec![key_press(egui::Key::Enter)], false);
        assert!(!open.clicked() && !save.clicked());
        assert!(!focus_ring(&disabled, &open) && !focus_ring(&disabled, &save));
        assert!(button_rect(&released, open.rect).is_some());
    }

    #[test]
    fn toolbar_rail_hover_and_focus_remain_distinct_at_laptop_scales() {
        for scale in [1.5, 2.0] {
            let ctx = egui::Context::default();
            theme::configure(&ctx, theme::Mode::Melt);
            theme::set_reduce_motion(&ctx, true);
            let frame = |on, events| {
                let mut input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 540.))),
                    events,
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(scale);
                let mut buttons = None;
                let output = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            buttons = Some([
                                tool_button(ui, Tool::Grid, "格子", "格子", on, false),
                                tool_button(ui, Tool::Map, "地図", "地図", on, true),
                            ]);
                        });
                    });
                });
                assert_eq!(output.pixels_per_point, scale);
                (buttons.unwrap(), output)
            };
            let rail = |r: Rect| {
                Rect::from_center_size(
                    egui::pos2(r.left() + 4.75, r.center().y),
                    egui::vec2(2., 10.),
                )
            };
            let (idle, output) = frame(false, vec![]);
            assert_eq!(idle[0].rect.size(), egui::vec2(28., 28.));
            assert!(idle[1].rect.width() > idle[0].rect.width());
            assert!(
                idle.iter()
                    .all(|b| button_rect(&output, rail(b.rect)).is_none())
            );
            let (hover, output) = frame(
                false,
                vec![egui::Event::PointerMoved(idle[0].rect.center())],
            );
            assert!(hover[0].hovered());
            assert_eq!(
                button_rect(&output, hover[0].rect).unwrap().stroke.width,
                1.5
            );
            assert!(button_rect(&output, rail(hover[0].rect)).is_none());
            assert!(!focus_ring(&output, &hover[0]));
            hover[1].request_focus();
            let (active, output) = frame(true, vec![]);
            for (i, b) in active.iter().enumerate() {
                assert_eq!(b.id, idle[i].id);
                assert_eq!(b.rect, idle[i].rect);
                assert!(b.rect.shrink(3.).contains_rect(rail(b.rect)));
                assert_eq!(
                    button_rect(&output, rail(b.rect)).unwrap().fill,
                    theme::BTN_ON_EDGE
                );
                assert_eq!(focus_ring(&output, b), i == 1);
            }
            let (activated, _) = frame(true, vec![key_press(egui::Key::Enter)]);
            assert!(!activated[0].clicked() && activated[1].clicked());
            let (_, off) = frame(false, vec![egui::Event::PointerGone]);
            assert!(
                idle.iter()
                    .all(|b| button_rect(&off, rail(b.rect)).is_none())
            );
        }
    }

    #[test]
    fn compact_selected_rail_survives_hover_in_non_melt_themes() {
        for mode in theme::Mode::ALL {
            if mode == theme::Mode::Melt {
                continue;
            }
            let ctx = egui::Context::default();
            theme::configure(&ctx, mode);
            let frame = |on, events| {
                let mut button = None;
                let output = ctx.run(
                    egui::RawInput {
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            button = Some(tool_button(ui, Tool::Grid, "格子", "格子", on, false));
                        });
                    },
                );
                (button.unwrap(), output)
            };
            let (idle, _) = frame(false, vec![]);
            let rail = tool_rail(idle.rect);
            let (off, output) = frame(false, vec![egui::Event::PointerMoved(idle.rect.center())]);
            assert!(off.hovered());
            assert!(button_rect(&output, rail).is_none());
            let (on, output) = frame(true, vec![]);
            assert!(on.hovered());
            assert_eq!(off.id, on.id);
            assert_eq!(off.rect, on.rect);
            assert_eq!(
                button_rect(&output, rail).unwrap().fill,
                ctx.style().visuals.selection.stroke.color,
                "{mode:?}"
            );
            let (_, output) = frame(false, vec![]);
            assert!(button_rect(&output, rail).is_none());
        }
    }

    use nodes::model::NodeKind;

    #[test]
    fn root_cause_walks_to_the_first_failed_node() {
        let mut graph = Graph::default();
        let kind = NodeKind::Reroute;
        let a = graph.add(kind, [0.0, 0.0]).expect("add");
        let b = graph.add(kind, [10.0, 0.0]).expect("add");
        let c = graph.add(kind, [20.0, 0.0]).expect("add");
        graph.connect(a, b, "value").unwrap();
        graph.connect(b, c, "value").unwrap();
        let failed = |id: NodeId| id == a || id == b || id == c;
        assert_eq!(root_cause(&graph, &failed, &BTreeMap::new(), c), a);
        let only_c = |id: NodeId| id == c;
        assert_eq!(root_cause(&graph, &only_c, &BTreeMap::new(), c), c);
    }

    fn long_failure_chain(hops: NodeId) -> (Graph, NodeId, NodeId) {
        let mut graph = Graph::default();
        let root = graph.add(NodeKind::Divide, [0., 0.]).unwrap();
        graph.node_mut(root).unwrap().name = "実際の原因".into();
        graph.node_mut(root).unwrap().params.insert("b".into(), 0.);
        let first = graph.add(NodeKind::Reroute, [1., 0.]).unwrap();
        let prototype = graph.node(first).unwrap().clone();
        graph.nodes.pop();
        let mut upstream = root;
        for hop in 1..=hops {
            let mut node = prototype.clone();
            // Sparse IDs keep this fixture independent of Vec indices.
            node.id = hop * 3;
            node.position = [hop as f32, 0.];
            node.inputs.insert("value".into(), upstream);
            upstream = node.id;
            graph.nodes.push(node);
        }
        graph.next_id = upstream + 1;
        graph.nodes.reverse();
        graph.validate().unwrap();
        (graph, root, upstream)
    }

    #[test]
    fn root_cause_reaches_the_real_evaluator_error_beyond_256_hops() {
        let (graph, root, end) = long_failure_chain(260);
        let evaluation = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
        let failed = |id| evaluation.outputs.get(&id).is_some_and(Result::is_err);
        assert!(graph.nodes.iter().all(|node| failed(node.id)));
        assert_eq!(root_cause(&graph, &failed, &BTreeMap::new(), end), root);
    }

    #[test]
    fn root_cause_walk_is_bounded_on_large_chains_and_malformed_cycles() {
        let (mut graph, root, end) = long_failure_chain(8_192);
        let lookups = std::cell::Cell::new(0);
        let failed = |_| {
            lookups.set(lookups.get() + 1);
            true
        };
        assert_eq!(root_cause(&graph, &failed, &BTreeMap::new(), end), root);
        assert_eq!(lookups.get(), 8_192);

        graph.node_mut(root).unwrap().inputs.insert("a".into(), end);
        assert!(graph.validate().is_err());
        lookups.set(0);
        assert_eq!(root_cause(&graph, &failed, &BTreeMap::new(), end), end);
        assert_eq!(lookups.get(), graph.nodes.len());
    }

    #[test]
    fn failed_input_ignores_inactive_and_undeclared_edges() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let target = graph.add(NodeKind::Reroute, [1., 0.]).unwrap();
        graph
            .node_mut(target)
            .unwrap()
            .inputs
            .insert("unused".into(), source);
        assert_eq!(
            failed_input(
                &graph,
                graph.node(target).unwrap(),
                &|_| true,
                &BTreeMap::new()
            ),
            None
        );
        graph.node_mut(target).unwrap().inputs.remove("unused");
        graph.connect(source, target, "value").unwrap();
        assert_eq!(
            failed_input(
                &graph,
                graph.node(target).unwrap(),
                &|_| true,
                &BTreeMap::new()
            ),
            Some(source)
        );
        graph.node_mut(target).unwrap().off = true;
        assert_eq!(
            failed_input(
                &graph,
                graph.node(target).unwrap(),
                &|_| true,
                &BTreeMap::new()
            ),
            None
        );
    }

    fn remote_failure_graph() -> (Graph, NodeId, NodeId, NodeId, NodeId) {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Divide, [0., 0.]).unwrap();
        let sender = graph.add(NodeKind::RemoteSend, [200., 0.]).unwrap();
        let receiver = graph.add(NodeKind::RemoteReceive, [400., 0.]).unwrap();
        let downstream = graph.add(NodeKind::Add, [600., 0.]).unwrap();
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("b".into(), 0.);
        for id in [sender, receiver] {
            graph.node_mut(id).unwrap().script = "測定".into();
        }
        graph.connect(source, sender, "value").unwrap();
        graph.connect(receiver, downstream, "a").unwrap();
        (graph, source, sender, receiver, downstream)
    }

    #[test]
    fn live_remote_failure_leads_to_its_real_failed_source() {
        let (graph, source, sender, receiver, downstream) = remote_failure_graph();
        let eval = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
        let failed = |id| eval.outputs.get(&id).is_some_and(Result::is_err);
        assert!(
            [source, sender, receiver, downstream]
                .into_iter()
                .all(failed)
        );
        let remote = nodes::remote_nodes::failed_live_inputs(&graph, &failed);
        assert_eq!(remote, BTreeMap::from([(receiver, source)]));
        assert_eq!(
            failed_input(&graph, graph.node(receiver).unwrap(), &failed, &remote),
            Some(source)
        );
        assert_eq!(root_cause(&graph, &failed, &remote, downstream), source);
    }

    #[test]
    fn a_deep_chain_preserves_the_live_remote_root_and_clears_on_recovery() {
        let (mut graph, source, _, receiver, mut end) = remote_failure_graph();
        graph.node_mut(source).unwrap().name = "実際の原因".into();
        for i in 0..260 {
            let next = graph
                .add(NodeKind::Reroute, [800. + 8. * i as f32, 0.])
                .unwrap();
            graph.connect(end, next, "value").unwrap();
            end = next;
        }
        let view = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
        let failed = |id| view.outputs.get(&id).is_some_and(Result::is_err);
        let remote = nodes::remote_nodes::failed_live_inputs(&graph, &failed);
        assert!(failed(end));
        assert_eq!(remote.get(&receiver), Some(&source));
        assert_eq!(root_cause(&graph, &failed, &remote, end), source);

        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("b".into(), 2.);
        let recovered = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
        let failed = |id| recovered.outputs.get(&id).is_some_and(Result::is_err);
        let remote = nodes::remote_nodes::failed_live_inputs(&graph, &failed);
        assert!(recovered.outputs.get(&end).is_some_and(Result::is_ok));
        assert!(!failed(end));
        assert!(remote.is_empty());
    }

    #[test]
    fn remote_input_diagnostics_do_not_reclassify_local_or_fixed_states() {
        use nodes::model::{Tree, Value};
        let (base, source, sender, receiver, _) = remote_failure_graph();
        for mode in [
            "blank",
            "missing",
            "duplicate",
            "no input",
            "disabled",
            "fixed sender",
            "fixed receiver",
        ] {
            let mut graph = base.clone();
            match mode {
                "blank" => graph.node_mut(receiver).unwrap().script.clear(),
                "missing" => graph.node_mut(receiver).unwrap().script = "別".into(),
                "duplicate" => {
                    let duplicate = graph.add(NodeKind::RemoteSend, [200., 100.]).unwrap();
                    let node = graph.node_mut(duplicate).unwrap();
                    node.script = "測定".into();
                    // It still makes the name ambiguous even though it is disabled.
                    node.off = true;
                }
                "no input" => graph.disconnect(sender, "value"),
                "disabled" => graph.node_mut(sender).unwrap().off = true,
                "fixed sender" => graph
                    .bake_node(sender, &Tree::single(Value::Number(7.)))
                    .unwrap(),
                "fixed receiver" => graph
                    .bake_node(receiver, &Tree::single(Value::Number(7.)))
                    .unwrap(),
                _ => unreachable!(),
            }
            let eval = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
            let failed = |id| eval.outputs.get(&id).is_some_and(Result::is_err);
            assert!(failed(source), "{mode}");
            assert!(
                nodes::remote_nodes::failed_live_inputs(&graph, &failed).is_empty(),
                "{mode}"
            );
            let state = &eval.outputs[&receiver];
            if matches!(mode, "disabled" | "fixed sender" | "fixed receiver") {
                assert!(state.is_ok(), "{mode}: {state:?}");
            } else {
                assert!(state.is_err(), "{mode}: {state:?}");
            }
        }
    }

    #[test]
    fn every_data_type_has_a_marker_and_shapes_differ() {
        assert_eq!(marker_of(DataType::Number), Marker::Circle);
        assert_eq!(marker_of(DataType::Point), Marker::Diamond);
        assert_eq!(marker_of(DataType::Curve), Marker::Pill);
        let kinds = [
            DataType::Number,
            DataType::Point,
            DataType::Curve,
            DataType::Surface,
            DataType::Mesh,
            DataType::Brep,
            DataType::Geometry,
            DataType::Solid,
            DataType::DisplayGeometry,
            DataType::Cage,
            DataType::Any,
            DataType::Gcode,
            DataType::Plane,
        ];
        for (index, kind) in kinds.iter().enumerate() {
            for other in &kinds[index + 1..] {
                assert_ne!(
                    marker_of(*kind),
                    marker_of(*other),
                    "{kind:?} and {other:?}"
                );
            }
        }
    }

    #[test]
    fn lod_thresholds() {
        assert_eq!(lod(0.3, false), Lod::Shape);
        assert_eq!(lod(0.5, false), Lod::Header);
        assert_eq!(lod(0.9, false), Lod::Full);
        assert_eq!(lod(0.3, true), Lod::Full);
    }

    #[test]
    fn selected_wires_are_thicker() {
        assert!(wire_width(true) > wire_width(false));
    }
}
