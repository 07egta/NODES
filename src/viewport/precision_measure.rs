//! Read-only numeric measurements. Candidate acquisition remains in the
//! object-snap subsystem; this module never performs picking or changes geometry.
use super::{Camera, V3, cross, dot, sub, valid};
use eframe::egui::{self, Align2, Color32, FontId, Rect, Stroke};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Kind {
    #[default]
    Distance,
    Angle,
    Radius,
}

impl Kind {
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

pub(super) struct CaptureHit {
    pub(super) position: V3,
    pub(super) approximate: bool,
    pub(super) section_exempt: bool,
}

#[derive(Default)]
struct Capture {
    points: [V3; 3],
    section_exempt: [bool; 3],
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
    if value != 0.0 && !(0.1..1.0e9).contains(&value) {
        format!("{value:.6e} {unit}")
    } else {
        format!("{value:.1} {unit}")
    }
}

fn detailed_label(value: f64, kind: Kind) -> String {
    let unit = kind.unit();
    if value != 0.0 && !(0.001..1.0e9).contains(&value) {
        format!("{value:e} {unit}")
    } else {
        format!("{value} {unit}")
    }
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

    #[cfg(test)]
    pub(super) fn allow_approximate_for_test(&mut self) {
        self.allow_approximate = true;
    }

    pub(super) fn begin_capture(&mut self) {
        self.clear();
        self.capture = Some(Capture::default());
    }

    #[cfg(test)]
    pub(super) fn captured_value(&self) -> Option<f64> {
        self.result.map(|result| result.value)
    }

    pub(super) fn update_section(
        &mut self,
        previous: Option<super::section_display::Plane>,
        active: Option<super::section_display::Plane>,
    ) {
        if previous == active {
            return;
        }
        let Some(active) = active else { return };
        if let Some(capture) = &mut self.capture
            && capture.points[..capture.count]
                .iter()
                .zip(&capture.section_exempt)
                .any(|(&point, &exempt)| {
                    !exempt
                        && previous.is_none_or(|plane| plane.contains(point))
                        && !active.contains(point)
                })
        {
            // Keep the measuring tool active, but don't combine anchors from
            // opposite sections. Completed/manual measurements aren't capture.
            *capture = Capture::default();
            self.error = Some("断面で計測点が非表示になりました。最初の点から選び直してください");
        }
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

    pub(super) fn capture_hit(&mut self, point: Option<CaptureHit>, generation: u64) {
        let needed = self.required();
        self.validate_capture(generation, true);
        let Some(capture) = &mut self.capture else {
            return;
        };
        let Some(hit) = point.filter(|hit| valid(hit.position)) else {
            self.error = Some("有効な3Dスナップ候補がありません");
            return;
        };
        if hit.approximate && !self.allow_approximate {
            self.error = Some("近似候補です。近似点を許可するか厳密な候補を選んでください");
            return;
        }
        capture.generation = Some(generation);
        capture.points[capture.count] = hit.position;
        capture.section_exempt[capture.count] = hit.section_exempt;
        capture.count += 1;
        capture.approximate |= hit.approximate;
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

    pub(super) fn controls(&mut self, ui: &mut egui::Ui) {
        let previous_kind = self.kind;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.kind, Kind::Distance, "距離");
            ui.selectable_value(&mut self.kind, Kind::Angle, "角度");
            ui.selectable_value(&mut self.kind, Kind::Radius, "半径");
        });
        if self.kind != previous_kind && self.capturing() {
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
        for (name, input) in names.iter().zip(&mut self.inputs) {
            ui.label(*name);
            ui.add(egui::TextEdit::singleline(input).hint_text("0,0,0"));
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
        if let Some(result) = self.result {
            ui.label(format!(
                "計測結果（確定時の座標・詳細値）: {}",
                result.text(true)
            ));
        }
        if let Some(error) = self.error {
            ui.colored_label(crate::theme::error(), error);
        }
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
        if !screen[..count]
            .iter()
            .all(|p| p.x.is_finite() && p.y.is_finite() && safe.contains(*p))
        {
            return;
        }
        let stroke = Stroke::new(2.0_f32, color);
        painter.line_segment([screen[0], screen[1]], stroke);
        if count == 3 {
            painter.line_segment([screen[0], screen[2]], stroke);
        }
        for p in &screen[..count] {
            if rect.contains(*p) {
                painter.circle_filled(*p, 3.0, color);
            }
        }
        painter.text(
            rect.center_top() + egui::vec2(0.0, 12.0),
            Align2::CENTER_TOP,
            result.text(false),
            FontId::proportional(13.0),
            color,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn candidate(position: V3, approximate: bool) -> Option<CaptureHit> {
        Some(CaptureHit {
            position,
            approximate,
            section_exempt: false,
        })
    }

    #[test]
    fn displayed_grid_anchor_is_not_discarded_by_section_motion() {
        use super::super::section_display::{Axis, Plane};
        let mut m = PrecisionMeasure::default();
        m.begin_capture();
        m.capture_hit(
            Some(CaptureHit {
                position: [3., 0., 0.],
                approximate: false,
                section_exempt: true,
            }),
            7,
        );
        m.update_section(
            None,
            Some(Plane {
                axis: Axis::X,
                position: 0.,
                keep_positive: false,
            }),
        );
        m.capture_hit(candidate([0.; 3], false), 7);
        assert_eq!(m.captured_value(), Some(3.));
    }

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
        m.capture_hit(candidate([0.; 3], false), 7);
        m.capture_hit(candidate([3., 4., 12.], true), 7);
        assert!(m.capturing());
        assert!(m.result.is_none());
        m.allow_approximate = true;
        m.capture_hit(candidate([3., 4., 12.], true), 7);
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
        m.capture_hit(candidate([0.; 3], false), 1);
        m.capture_hit(candidate([3., 4., 12.], false), 2);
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
    fn strict_numeric_entry() {
        assert_eq!(parse_point("1e-12, -2.5, 3").unwrap(), [1e-12, -2.5, 3.0]);
        for bad in ["1,2", "1,2,3,4", "NaN,0,0", "inf,0,0", "1e15,0,0"] {
            assert!(parse_point(bad).is_err(), "{bad}");
        }
    }
}
