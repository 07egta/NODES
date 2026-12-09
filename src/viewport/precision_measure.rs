//! Read-only numeric measurements. Candidate acquisition remains in the
//! object-snap subsystem; this module never performs picking or changes geometry.
use super::{Camera, V3, cross, dot, sub, valid};
use eframe::egui::{self, Color32, FontId, Pos2, Rect, Stroke, Vec2};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Kind {
    #[default]
    Distance,
    Angle,
    Radius,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Distance => "距離",
            Self::Angle => "角度",
            Self::Radius => "半径",
        }
    }

    fn unit(self) -> &'static str {
        match self {
            Self::Angle => "°",
            _ => "mm",
        }
    }
}

#[derive(Clone, Copy)]
struct Measurement {
    kind: Kind,
    points: [V3; 3],
    value: f64,
    approximate: bool,
}

#[derive(Default)]
struct Capture {
    points: [V3; 3],
    count: usize,
    generation: Option<u64>,
    approximate: bool,
}

#[derive(Default)]
pub(super) struct PrecisionMeasure {
    kind: Kind,
    inputs: [String; 3],
    result: Option<Measurement>,
    error: Option<&'static str>,
    capture: Option<Capture>,
    allow_approximate: bool,
}

fn parse_point(input: &str) -> Result<V3, &'static str> {
    let mut parts = input.split(',');
    let mut point = [0.0; 3];
    for value in &mut point {
        *value = parts
            .next()
            .ok_or("X,Y,Zの3成分を入力してください")?
            .trim()
            .parse::<f64>()
            .map_err(|_| "有効な数値を入力してください")?;
    }
    if parts.next().is_some() || !valid(point) {
        return Err("3成分の有限な座標が必要です（絶対値1e14以下）");
    }
    Ok(point)
}

fn length(v: V3) -> f64 {
    // hypot avoids squaring very small or large differences.
    v[0].hypot(v[1]).hypot(v[2])
}

fn unit(v: V3) -> Option<V3> {
    let n = length(v);
    (n > 0.0 && n.is_finite()).then(|| v.map(|x| x / n))
}

fn measure(kind: Kind, points: [V3; 3]) -> Result<Measurement, &'static str> {
    if !points.into_iter().all(valid) {
        return Err("座標が範囲外です");
    }
    let a = sub(points[1], points[0]);
    let value = match kind {
        Kind::Distance | Kind::Radius => length(a),
        Kind::Angle => {
            let a = unit(a).ok_or("角度には異なる3点が必要です")?;
            let b = unit(sub(points[2], points[0])).ok_or("角度には異なる3点が必要です")?;
            length(cross(a, b)).atan2(dot(a, b)).to_degrees()
        }
    };
    if !value.is_finite() || (kind == Kind::Radius && value == 0.0) {
        return Err("計測値が有限でないか、半径がゼロです");
    }
    Ok(Measurement {
        kind,
        points,
        value,
        approximate: false,
    })
}

fn label(value: f64, kind: Kind) -> String {
    let unit = kind.unit();
    if value != 0.0 && !(0.001..1.0e9).contains(&value) {
        format!("{value:.6e} {unit}")
    } else {
        let decimal = format!("{value:.3}");
        let trimmed = decimal.trim_end_matches('0');
        if trimmed.ends_with('.') {
            format!("{trimmed}0 {unit}")
        } else {
            format!("{trimmed} {unit}")
        }
    }
}

// Preserve the existing detailed precision, without the unit for numeric paste.
fn detailed_number(value: f64) -> String {
    if value != 0.0 && !(0.001..1.0e9).contains(&value) {
        format!("{value:e}")
    } else {
        format!("{value}")
    }
}

fn detailed_label(value: f64, kind: Kind) -> String {
    format!("{} {}", detailed_number(value), kind.unit())
}

impl Measurement {
    fn text(self, detailed: bool) -> String {
        let value = if detailed {
            detailed_label(self.value, self.kind)
        } else {
            label(self.value, self.kind)
        };
        if self.approximate {
            format!("近似 {value}")
        } else {
            value
        }
    }

    fn display_text(self, detailed: bool) -> String {
        format!("{} {}", self.kind.name(), self.text(detailed))
    }
}

// Positions and sizes below are in egui points, not world units or pixels.
fn label_bounds(viewport: Rect) -> Rect {
    Rect::from_min_max(
        viewport.min + Vec2::new(8.0, 44.0),
        viewport.max - Vec2::new(8.0, 28.0),
    )
}

fn label_fits(viewport: Rect, bounds: Rect, label: Rect) -> bool {
    if !bounds.is_positive() || !bounds.contains(label.min) || !bounds.contains(label.max) {
        return false;
    }
    // The existing orientation triad occupies the lower-right corner.
    if viewport.width() >= 250.0 && viewport.height() >= 160.0 {
        let axes = Rect::from_min_max(
            viewport.max - Vec2::new(86.0, 103.0),
            viewport.max - Vec2::new(10.0, 27.0),
        );
        if axes.intersects(label) {
            return false;
        }
    }
    true
}

fn measurement_anchor(kind: Kind, screen: &[Pos2]) -> (Pos2, Vec2) {
    let ray = screen[1] - screen[0];
    if kind == Kind::Angle {
        // Only the label placement uses projected rays; the angle itself
        // is the original world-space value.
        let other = screen[2] - screen[0];
        let direction = ray.normalized() + other.normalized();
        (screen[0], direction.normalized())
    } else {
        (screen[0] + ray * 0.5, Vec2::new(ray.y, -ray.x).normalized())
    }
}

fn nearby_label(viewport: Rect, kind: Kind, screen: &[Pos2], size: Vec2) -> Option<Rect> {
    let bounds = label_bounds(viewport);
    let (anchor, preferred) = measurement_anchor(kind, screen);
    if !viewport.contains(anchor) {
        return None;
    }
    let preferred = if preferred.length_sq() > 0.0 {
        preferred
    } else {
        Vec2::new(0.0, -1.0)
    };
    for normal in [
        preferred,
        -preferred,
        Vec2::new(0.0, -1.0),
        Vec2::new(0.0, 1.0),
        Vec2::new(1.0, 0.0),
        Vec2::new(-1.0, 0.0),
    ] {
        let offset = normal.x.abs() * size.x * 0.5 + normal.y.abs() * size.y * 0.5 + 10.0;
        let label = Rect::from_center_size(anchor + normal * offset, size);
        if label_fits(viewport, bounds, label)
            && screen.iter().all(|p| !label.expand(6.0).contains(*p))
        {
            return Some(label);
        }
    }
    None
}

fn fallback_label(viewport: Rect, size: Vec2) -> Option<Rect> {
    let bounds = label_bounds(viewport);
    let y = bounds.max.y - size.y * 0.5;
    [
        Pos2::new(bounds.center().x, y),
        Pos2::new(bounds.min.x + size.x * 0.5, y),
        Pos2::new(bounds.center().x, bounds.min.y + size.y * 0.5),
    ]
    .into_iter()
    .map(|center| Rect::from_center_size(center, size))
    .find(|label| label_fits(viewport, bounds, *label))
}

impl PrecisionMeasure {
    pub(super) fn clear(&mut self) {
        self.result = None;
        self.error = None;
        self.capture = None;
    }

    pub(super) fn capturing(&self) -> bool {
        self.capture.is_some()
    }

    pub(super) fn begin_capture(&mut self) {
        self.clear();
        self.capture = Some(Capture::default());
    }

    #[cfg(test)]
    pub(super) fn captured_value(&self) -> Option<f64> {
        self.result.map(|result| result.value)
    }

    fn required(&self) -> usize {
        if self.kind == Kind::Angle { 3 } else { 2 }
    }

    pub(super) fn validate_capture(&mut self, generation: u64, fresh: bool) {
        if self.capture.as_ref().is_some_and(|capture| {
            !fresh || capture.generation.is_some_and(|saved| saved != generation)
        }) {
            self.capture = None;
            self.error = Some("表示形状またはフォーカスが変化したため計測を中止しました");
        }
    }

    pub(super) fn capture_hit(&mut self, point: Option<(V3, bool)>, generation: u64) {
        let needed = self.required();
        self.validate_capture(generation, true);
        let Some(capture) = &mut self.capture else {
            return;
        };
        let Some((point, approximate)) = point.filter(|(p, _)| valid(*p)) else {
            self.error = Some("有効な3Dスナップ候補がありません");
            return;
        };
        if approximate && !self.allow_approximate {
            self.error = Some("近似候補です。近似点を許可するか厳密な候補を選んでください");
            return;
        }
        capture.generation = Some(generation);
        capture.points[capture.count] = point;
        capture.count += 1;
        capture.approximate |= approximate;
        self.error = None;
        if capture.count == needed {
            let Some(capture) = self.capture.take() else {
                return;
            };
            match measure(self.kind, capture.points) {
                Ok(mut result) => {
                    result.approximate = capture.approximate;
                    self.result = Some(result);
                }
                Err(error) => self.error = Some(error),
            }
        }
    }

    // An old result is never a substitute for a pending or failed measurement.
    fn confirmed_result(&self) -> Option<Measurement> {
        if self.capturing() || self.error.is_some() {
            return None;
        }
        self.result
            .filter(|result| result.kind == self.kind && result.value.is_finite())
    }

    fn numeric_input_changed(&mut self) {
        // Editing numeric coordinates invalidates their previous result, but
        // does not interfere with an independent in-progress 3D capture.
        if !self.capturing() {
            self.clear();
        }
    }

    fn result_controls(&self, ui: &mut egui::Ui) -> egui::Response {
        let result = self.confirmed_result();
        if let Some(result) = result {
            ui.label(format!(
                "計測結果（確定時の座標・詳細値）: {}",
                result.display_text(true)
            ));
        } else if self.error.is_some() && !self.capturing() {
            ui.label("計測結果: 失敗");
        } else {
            ui.label("計測結果: 未確定");
        }
        if let Some(error) = self.error {
            ui.colored_label(crate::theme::error(), error);
        }
        let copy = ui
            .add_enabled(result.is_some(), egui::Button::new("数値をコピー"))
            .on_hover_text("丸め前の数値のみ。単位と近似の印は含まれません。");
        if copy.clicked()
            && let Some(result) = result
        {
            ui.ctx().copy_text(detailed_number(result.value));
        }
        copy
    }

    pub(super) fn controls(&mut self, ui: &mut egui::Ui) {
        let previous_kind = self.kind;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.kind, Kind::Distance, "距離");
            ui.selectable_value(&mut self.kind, Kind::Angle, "角度");
            ui.selectable_value(&mut self.kind, Kind::Radius, "半径");
        });
        if self.kind != previous_kind {
            self.clear();
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("3D上の点を計測").clicked() {
                self.begin_capture();
            }
            if self.capturing() && ui.button("点の選択を中止").clicked() {
                self.clear();
            }
            ui.checkbox(&mut self.allow_approximate, "近似点を許可");
        });
        if let Some(capture) = &self.capture {
            ui.label(format!(
                "3D候補をONにし、点をクリック ({}/{})。Ctrlで一時解除、Escで中止。",
                capture.count,
                self.required()
            ));
        }
        let names: &[&str] = match self.kind {
            Kind::Distance => &["始点", "終点"],
            Kind::Angle => &["頂点", "点A", "点B"],
            Kind::Radius => &["中心", "円周上の点"],
        };
        ui.label("X,Y,Z（mm・指数表記可）。形状は変更しません。");
        let mut edited = false;
        for (name, input) in names.iter().zip(&mut self.inputs) {
            ui.label(*name);
            edited |= ui
                .add(egui::TextEdit::singleline(input).hint_text("0,0,0"))
                .changed();
        }
        if edited {
            self.numeric_input_changed();
        }
        ui.horizontal(|ui| {
            if ui.button("計測").clicked() {
                self.clear();
                let calculate = || -> Result<Measurement, &'static str> {
                    let mut points = [[0.0; 3]; 3];
                    for (point, input) in points.iter_mut().zip(&self.inputs).take(names.len()) {
                        *point = parse_point(input)?;
                    }
                    measure(self.kind, points)
                };
                match calculate() {
                    Ok(result) => self.result = Some(result),
                    Err(error) => self.error = Some(error),
                }
            }
            if ui.button("消去").clicked() {
                self.clear();
            }
        });
        let _ = self.result_controls(ui);
    }

    pub(super) fn paint(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        camera: Camera,
        color: Color32,
    ) {
        let Some(result) = self.result else {
            return;
        };
        let count = if result.kind == Kind::Angle { 3 } else { 2 };
        let screen = result.points.map(|point| camera.project(point));
        // Do not feed unbounded screen coordinates to the painter. The
        // result remains available in the controls when off screen.
        let safe = rect.expand(rect.width().max(rect.height()));
        let points = &screen[..count];
        let safe_projection = points
            .iter()
            .all(|p| p.x.is_finite() && p.y.is_finite() && safe.contains(*p));
        let painter = painter.with_clip_rect(rect);
        if safe_projection {
            let stroke = Stroke::new(2.0, color);
            painter.line_segment([screen[0], screen[1]], stroke);
            if count == 3 {
                painter.line_segment([screen[0], screen[2]], stroke);
            }
            for p in points {
                if rect.contains(*p) {
                    painter.circle_filled(*p, 3.0, color);
                }
            }
        }

        let font = FontId::proportional(13.0);
        let padding = Vec2::new(12.0, 8.0);
        let galley = painter.layout_no_wrap(result.display_text(false), font.clone(), color);
        let size = galley.size() + padding;
        let local = safe_projection
            .then(|| nearby_label(rect, result.kind, points, size))
            .flatten();
        let (galley, label) = if let Some(label) = local {
            (galley, label)
        } else {
            // A detached readout must not imply a visible measurement anchor.
            let galley = painter.layout_no_wrap(
                format!("計測結果: {}", result.display_text(false)),
                font,
                color,
            );
            let Some(label) = fallback_label(rect, galley.size() + padding) else {
                // The detailed value remains available in the controls.
                return;
            };
            (galley, label)
        };
        // The caller supplies light ink on a dark viewport, or dark ink on
        // a light viewport. Use a solid contrasting surface over geometry.
        let background = if color.r() > 127 {
            Color32::from_rgb(25, 40, 48)
        } else {
            Color32::from_rgb(250, 253, 253)
        };
        painter.rect_filled(label, 4.0, background);
        painter.galley(label.center() - galley.size() * 0.5, galley, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_box_diagonal_and_translated_points() {
        for origin in [0.0, 1.0e12] {
            let points = [
                [origin; 3],
                [origin + 3.0, origin + 4.0, origin + 12.0],
                [0.0; 3],
            ];
            assert_eq!(measure(Kind::Distance, points).unwrap().value, 13.0);
        }
    }

    #[test]
    fn tiny_measurements_and_angle_do_not_underflow() {
        let points = [[0.0; 3], [1.0e-200, 0.0, 0.0], [0.0, 1.0e-200, 0.0]];
        assert_eq!(measure(Kind::Radius, points).unwrap().value, 1.0e-200);
        assert_eq!(measure(Kind::Angle, points).unwrap().value, 90.0);
        assert!(label(1.0e-200, Kind::Radius).contains("e-200"));
    }

    #[test]
    fn opposite_rays_and_degenerate_inputs() {
        let points = [[0.0; 3], [1.0, 0.0, 0.0], [-1.0, 0.0, 0.0]];
        assert_eq!(measure(Kind::Angle, points).unwrap().value, 180.0);
        assert!(measure(Kind::Angle, [[0.0; 3]; 3]).is_err());
        assert!(measure(Kind::Radius, [[0.0; 3]; 3]).is_err());
        assert_eq!(measure(Kind::Distance, [[0.0; 3]; 3]).unwrap().value, 0.0);
    }

    #[test]
    fn click_capture_uses_candidate_positions_and_distinguishes_approximation() {
        let mut m = PrecisionMeasure::default();
        m.begin_capture();
        m.capture_hit(Some(([0.; 3], false)), 7);
        m.capture_hit(Some(([3., 4., 12.], true)), 7);
        assert!(m.capturing());
        assert!(m.result.is_none());
        m.allow_approximate = true;
        m.capture_hit(Some(([3., 4., 12.], true)), 7);
        let result = m.result.unwrap();
        assert_eq!(result.value, 13.0);
        assert!(result.approximate);
        assert!(result.text(true).starts_with("近似 "));
        assert!(!m.capturing());
    }

    #[test]
    fn capture_rejects_missing_candidates_and_geometry_revision_changes() {
        let mut m = PrecisionMeasure::default();
        m.begin_capture();
        m.capture_hit(None, 1);
        assert_eq!(m.capture.as_ref().unwrap().count, 0);
        m.capture_hit(Some(([0.; 3], false)), 1);
        m.capture_hit(Some(([3., 4., 12.], false)), 2);
        assert!(!m.capturing());
        assert!(m.result.is_none());
        m.begin_capture();
        m.validate_capture(2, false);
        assert!(!m.capturing());
        assert!(m.result.is_none());
    }

    #[test]
    fn detailed_values_roundtrip_without_rounding_nonzero_results_to_zero() {
        for value in [1e-200, 0.123456789, 13.0, 1e14 + 0.25] {
            let text = detailed_label(value, Kind::Distance);
            assert_eq!(
                text.strip_suffix(" mm").unwrap().parse::<f64>().unwrap(),
                value
            );
        }
    }

    #[test]
    fn known_measurements_identify_kind_units_and_approximation() {
        let cases = [
            (
                Kind::Distance,
                [[0.0; 3], [3.0, 4.0, 12.0], [0.0; 3]],
                13.0,
                "距離 13.0 mm",
            ),
            (
                Kind::Angle,
                [[0.0; 3], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]],
                90.0,
                "角度 90.0 °",
            ),
            (
                Kind::Radius,
                [[2.0, 3.0, 0.0], [5.0, 7.0, 0.0], [0.0; 3]],
                5.0,
                "半径 5.0 mm",
            ),
        ];
        for (kind, points, value, expected) in cases {
            let mut result = measure(kind, points).unwrap();
            assert_eq!(result.value, value);
            assert_eq!(result.display_text(false), expected);
            result.approximate = true;
            assert!(result.display_text(false).contains("近似 "));
        }
        assert_eq!(label(0.125, Kind::Distance), "0.125 mm");
        assert_eq!(label(0.0, Kind::Distance), "0.0 mm");
        assert_eq!(label(12.34567, Kind::Radius), "12.346 mm");
        assert!(label(1.0e-8, Kind::Angle).contains("e-8"));
    }

    #[test]
    fn projected_labels_follow_segments_and_angle_vertex() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::new(480.0, 360.0));
        let size = Vec2::new(84.0, 24.0);
        let segment = [Pos2::new(100.0, 160.0), Pos2::new(220.0, 160.0)];
        for kind in [Kind::Distance, Kind::Radius] {
            let label = nearby_label(viewport, kind, &segment, size).unwrap();
            assert_eq!(label.center(), Pos2::new(160.0, 138.0));
            assert!(label.max.y < 160.0);
            let shifted = segment.map(|p| p + Vec2::new(40.0, 30.0));
            let moved = nearby_label(viewport, kind, &shifted, size).unwrap();
            assert_eq!(moved.center() - label.center(), Vec2::new(40.0, 30.0));
        }
        let rays = [
            Pos2::new(180.0, 160.0),
            Pos2::new(280.0, 160.0),
            Pos2::new(180.0, 260.0),
        ];
        let angle = nearby_label(viewport, Kind::Angle, &rays, size).unwrap();
        assert!(angle.center().x > rays[0].x && angle.center().y > rays[0].y);
        assert!(angle.center().distance(rays[0]) < 70.0);
        assert!(label_fits(viewport, label_bounds(viewport), angle));
        let opposite = [rays[0], rays[1], Pos2::new(80.0, 160.0)];
        assert!(nearby_label(viewport, Kind::Angle, &opposite, size).is_some());
    }

    #[test]
    fn edge_end_on_and_detached_labels_remain_bounded() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::new(480.0, 360.0));
        let size = Vec2::new(84.0, 24.0);
        let near_top = [Pos2::new(120.0, 50.0), Pos2::new(240.0, 50.0)];
        let label = nearby_label(viewport, Kind::Distance, &near_top, size).unwrap();
        assert!(label.min.y > 50.0);
        let end_on = [Pos2::new(160.0, 150.0); 2];
        let label = nearby_label(viewport, Kind::Radius, &end_on, size).unwrap();
        assert!(!label.expand(6.0).contains(end_on[0]));
        let outside = [Pos2::new(-180.0, -100.0), Pos2::new(-120.0, -100.0)];
        assert!(nearby_label(viewport, Kind::Distance, &outside, size).is_none());
        let fallback = fallback_label(viewport, size).unwrap();
        assert!(label_fits(viewport, label_bounds(viewport), fallback));
        let tiny = Rect::from_min_size(Pos2::ZERO, Vec2::new(50.0, 60.0));
        assert!(fallback_label(tiny, size).is_none());
    }

    #[test]
    fn painter_emits_geometry_linked_and_detached_readouts() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::new(480.0, 360.0));
        let camera = Camera {
            right: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            eye: [0.0, 0.0, 1.0],
            target: [0.0; 3],
            scale: 10.0,
            center: Pos2::new(180.0, 160.0),
            perspective: false,
            distance: 100.0,
        };
        let cases = [
            ([[0.0; 3], [10.0, 0.0, 0.0], [0.0; 3]], "距離 10.0 mm", true),
            (
                [[1000.0, 0.0, 0.0], [1010.0, 0.0, 0.0], [0.0; 3]],
                "計測結果: 距離 10.0 mm",
                false,
            ),
        ];
        for (points, expected, local) in cases {
            let m = PrecisionMeasure {
                result: Some(measure(Kind::Distance, points).unwrap()),
                ..Default::default()
            };
            let ctx = egui::Context::default();
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(viewport),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        m.paint(&ui.painter_at(viewport), viewport, camera, Color32::WHITE);
                    });
                },
            );
            let readout = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == expected => {
                        Some(Rect::from_min_size(text.pos, text.galley.size()))
                    }
                    _ => None,
                })
                .expect("measurement label must be painted");
            assert!(viewport.contains(readout.min) && viewport.contains(readout.max));
            if local {
                assert!((readout.center().x - 230.0).abs() < 0.1);
                assert!(readout.max.y < 160.0);
            } else {
                assert!(readout.min.y > 270.0);
            }
        }
    }

    #[test]
    fn copy_number_preserves_detailed_precision_and_units_stay_in_display() {
        for kind in [Kind::Distance, Kind::Angle, Kind::Radius] {
            for value in [0.0, 1e-200, 0.123456789, 90.0, 1e14 + 0.25] {
                let result = Measurement {
                    kind,
                    points: [[0.0; 3]; 3],
                    value,
                    approximate: true,
                };
                let copied = detailed_number(result.value);
                assert_eq!(copied.parse::<f64>().unwrap().to_bits(), value.to_bits());
                assert_eq!(
                    result.display_text(true),
                    format!("{} 近似 {copied} {}", kind.name(), kind.unit())
                );
            }
        }
    }

    #[test]
    fn pending_failed_edited_and_cleared_results_cannot_be_copied() {
        let mut m = PrecisionMeasure::default();
        assert!(m.confirmed_result().is_none());
        m.begin_capture();
        m.capture_hit(Some(([0.0; 3], false)), 7);
        assert!(m.confirmed_result().is_none());
        m.capture_hit(None, 7);
        assert!(m.confirmed_result().is_none());
        m.capture_hit(Some(([3.0, 4.0, 12.0], false)), 7);
        assert_eq!(m.confirmed_result().unwrap().value, 13.0);
        m.numeric_input_changed();
        assert!(m.confirmed_result().is_none());
        m.kind = Kind::Radius;
        m.begin_capture();
        m.capture_hit(Some(([0.0; 3], false)), 8);
        m.capture_hit(Some(([0.0; 3], false)), 8);
        assert!(m.error.is_some());
        assert!(!m.capturing());
        assert!(m.confirmed_result().is_none());
        m.clear();
        assert!(m.confirmed_result().is_none());
    }

    // Exercise the actual egui button and clipboard output, not OS clipboard
    // ownership (which requires an interactive Windows desktop).
    fn result_frame(
        m: &PrecisionMeasure,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> (egui::FullOutput, Pos2) {
        let mut center = Pos2::ZERO;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 480.0))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    center = m.result_controls(ui).rect.center();
                });
            },
        );
        (output, center)
    }

    #[test]
    fn result_display_and_actual_copy_button_fixture() {
        let points = [[0.0; 3], [0.123456789, 0.0, 0.0], [0.0; 3]];
        let mut result = measure(Kind::Distance, points).unwrap();
        result.approximate = true;
        let cases = [
            (
                PrecisionMeasure {
                    result: Some(result),
                    ..Default::default()
                },
                "計測結果（確定時の座標・詳細値）: 距離 近似 0.123456789 mm",
                Some("0.123456789"),
            ),
            (
                PrecisionMeasure::default(),
                "計測結果: 未確定",
                None,
            ),
            (
                PrecisionMeasure {
                    error: Some("計測失敗"),
                    ..Default::default()
                },
                "計測結果: 失敗",
                None,
            ),
            (
                PrecisionMeasure {
                    capture: Some(Capture::default()),
                    ..Default::default()
                },
                "計測結果: 未確定",
                None,
            ),
        ];
        for (m, expected, clipboard) in cases {
            let ctx = egui::Context::default();
            let (initial, center) = result_frame(&m, &ctx, Vec::new());
            assert!(initial.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == expected)
            }));
            let event = |pressed| egui::Event::PointerButton {
                pos: center,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let (pressed, _) =
                result_frame(&m, &ctx, vec![egui::Event::PointerMoved(center), event(true)]);
            let (released, _) = result_frame(&m, &ctx, vec![event(false)]);
            let copies: Vec<_> = pressed
                .platform_output
                .commands
                .iter()
                .chain(&released.platform_output.commands)
                .filter_map(|command| match command {
                    egui::OutputCommand::CopyText(text) => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            assert_eq!(copies, clipboard.into_iter().collect::<Vec<_>>());
        }
    }

    #[test]
    fn strict_numeric_entry() {
        assert_eq!(parse_point("1e-12, -2.5, 3").unwrap(), [1e-12, -2.5, 3.0]);
        for bad in ["1,2", "1,2,3,4", "NaN,0,0", "inf,0,0", "1e15,0,0"] {
            assert!(parse_point(bad).is_err(), "{bad}");
        }
    }
}
