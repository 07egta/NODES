//! Numeric UI for the existing direct-edit commands.
//! The host owns ordered object IDs, locks, the document stamp, preview rendering,
//! and the atomic document/history commit. This panel never writes to the document.
use crate::direct_edit::{DirectCommand, DirectPreview, Replacement, Stamp, prepare_direct};
use crate::kernel_bridge::{R, Stop};
use crate::model::Value;
use eframe::egui;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Move,
    Rotate,
    Scale,
}

/// Returned only after an explicit confirmation of a valid preview.
/// Confirmation releases a replacement to the host, not a document mutation.
#[derive(Debug)]
pub enum PanelEvent {
    Idle,
    Cancelled,
    Confirmed(Replacement),
}

/// Session-local numeric fields and a disposable direct-edit preview.
/// The caller must update the stamp for every selection/document change,
/// including lock changes, and discard this panel on document replacement.
pub struct NumericTransformPanel {
    mode: Mode,
    delta: [String; 3],
    pivot: [String; 3],
    axis: [String; 3],
    angle: String,
    factors: [String; 3],
    preview: Option<(Stamp, DirectPreview)>,
    error: Option<String>,
}

impl Default for NumericTransformPanel {
    fn default() -> Self {
        Self {
            mode: Mode::Move,
            delta: ["0"; 3].map(str::to_owned),
            pivot: ["0"; 3].map(str::to_owned),
            axis: ["0", "0", "1"].map(str::to_owned),
            angle: "0".into(),
            factors: ["1"; 3].map(str::to_owned),
            preview: None,
            error: None,
        }
    }
}

fn number(text: &str, label: &str) -> R<f64> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| format!("{label}: 有限の数値を入力してください。"))
}

fn vector(fields: &[String; 3], label: &str) -> R<[f64; 3]> {
    Ok([
        number(&fields[0], &format!("{label} X"))?,
        number(&fields[1], &format!("{label} Y"))?,
        number(&fields[2], &format!("{label} Z"))?,
    ])
}

fn vector_fields(ui: &mut egui::Ui, label: &str, fields: &mut [String; 3]) -> bool {
    ui.label(label);
    ui.horizontal_wrapped(|ui| {
        let mut changed = false;
        for (axis, field) in ["X", "Y", "Z"].into_iter().zip(fields) {
            ui.label(axis);
            changed |= ui
                .add(egui::TextEdit::singleline(field).desired_width(76.0))
                .changed();
        }
        changed
    })
    .inner
}

impl NumericTransformPanel {
    fn command(&self) -> R<DirectCommand> {
        Ok(match self.mode {
            Mode::Move => DirectCommand::Move(vector(&self.delta, "移動量")?),
            Mode::Rotate => DirectCommand::Rotate {
                pivot: vector(&self.pivot, "中心")?,
                axis: vector(&self.axis, "軸")?,
                degrees: number(&self.angle, "角度")?,
            },
            Mode::Scale => DirectCommand::Scale {
                pivot: vector(&self.pivot, "中心")?,
                factors: vector(&self.factors, "倍率")?,
            },
        })
    }

    fn invalidate(&mut self) {
        self.preview = None;
        self.error = None;
    }

    fn sync_stamp(&mut self, current: Stamp) {
        if self.preview.as_ref().is_some_and(|(stamp, _)| *stamp != current) {
            self.invalidate();
            self.error = Some("選択または作品が変更されました。再プレビューしてください。".into());
        }
    }

    fn stage(&mut self, stamp: Stamp, selection: &[Value], stop: Stop) -> R<()> {
        self.invalidate();
        let command = self.command()?;
        let preview = prepare_direct(stamp, selection, &command, stop)?;
        self.preview = Some((stamp, preview));
        Ok(())
    }

    fn accept(&mut self, stamp: Stamp, stop: Stop) -> R<Replacement> {
        let (_, preview) = self.preview.take().ok_or("先にプレビューしてください。")?;
        preview.accept(stamp, stop)
    }

    /// Only render an unmodified, current-stamp preview. Host must remove the
    /// preview overlay when this returns None.
    pub fn preview_result(&self, stamp: Stamp) -> Option<&[Value]> {
        self.preview
            .as_ref()
            .filter(|(origin, _)| *origin == stamp)
            .map(|(_, preview)| preview.result())
    }

    /// Close/abort the active panel without changing any object.
    pub fn cancel(&mut self) {
        *self = Self::default();
    }

    /// Draw in the active command panel/modal only. Coordinates must be supplied
    /// in a consistent world-mm frame by the host; axis is a direction, not an
    /// angle. Preview calculation occurs only on explicit request and currently
    /// runs synchronously. Never call this for a hidden panel.
    ///
    /// The host must check stable IDs, locks, link policy and stamp again before
    /// atomically applying a Confirmed replacement. Do not apply it to source
    /// graph nodes. A placement/world-value conversion belongs to the host.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        stamp: Stamp,
        selection: &[Value],
        stop: Stop,
    ) -> PanelEvent {
        self.show_inner(ui, stamp, selection, stop).0
    }

    fn show_inner(
        &mut self,
        ui: &mut egui::Ui,
        stamp: Stamp,
        selection: &[Value],
        stop: Stop,
    ) -> (PanelEvent, [egui::Rect; 3]) {
        self.sync_stamp(stamp);
        let escape = ui.input_mut(|input| {
            input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
        });
        ui.heading("数値変換");
        ui.label(format!("選択: {} 個（ワールド座標 / mm）", selection.len()));
        let previous_mode = self.mode;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.mode, Mode::Move, "移動");
            ui.selectable_value(&mut self.mode, Mode::Rotate, "回転");
            ui.selectable_value(&mut self.mode, Mode::Scale, "拡大縮小");
        });
        let mut changed = previous_mode != self.mode;
        match self.mode {
            Mode::Move => {
                changed |= vector_fields(ui, "相対移動量 (mm)", &mut self.delta);
            }
            Mode::Rotate => {
                changed |= vector_fields(ui, "回転中心 (mm)", &mut self.pivot);
                changed |= vector_fields(ui, "回転軸方向", &mut self.axis);
                ui.label("角度 (度、-360〜360)");
                changed |= ui
                    .add(egui::TextEdit::singleline(&mut self.angle).desired_width(96.0))
                    .changed();
            }
            Mode::Scale => {
                changed |= vector_fields(ui, "拡大縮小中心 (mm)", &mut self.pivot);
                changed |= vector_fields(ui, "XYZ 倍率 (0.000001〜1000000)", &mut self.factors);
            }
        }
        if changed || selection.is_empty() {
            self.invalidate();
        }
        let ready = self.preview_result(stamp).is_some();
        if selection.is_empty() {
            ui.label("変換する形状を選択してください。");
        } else if ready {
            ui.label("プレビュー済み。確定または取消を選択してください。");
        }
        let (preview, confirm, cancel) = ui
            .horizontal_wrapped(|ui| {
                (
                    ui.add_enabled(!selection.is_empty(), egui::Button::new("プレビュー")),
                    ui.add_enabled(ready, egui::Button::new("確定")),
                    ui.button("取消"),
                )
            })
            .inner;
        let rects = [preview.rect, confirm.rect, cancel.rect];
        let event = if escape || cancel.clicked() {
            self.cancel();
            PanelEvent::Cancelled
        } else if preview.clicked() {
            if let Err(error) = self.stage(stamp, selection, stop) {
                self.error = Some(error);
            }
            PanelEvent::Idle
        } else if confirm.clicked() {
            match self.accept(stamp, stop) {
                Ok(replacement) => PanelEvent::Confirmed(replacement),
                Err(error) => {
                    self.error = Some(error);
                    PanelEvent::Idle
                }
            }
        } else {
            PanelEvent::Idle
        };
        if let Some(error) = &self.error {
            ui.label(error);
        }
        (event, rects)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAMP: Stamp = Stamp {
        session: 2,
        revision: 3,
    };

    fn never() -> bool {
        false
    }

    fn points() -> [Value; 2] {
        [Value::Point([2., 1., 0.]), Value::Point([1., 3., 0.])]
    }

    fn assert_point(value: &Value, expected: [f64; 3]) {
        let Value::Point(point) = value else {
            panic!("expected point");
        };
        for (actual, expected) in point.iter().zip(expected) {
            assert!((actual - expected).abs() < 1e-9);
        }
    }

    #[test]
    fn numeric_transform_move_two_points_preserves_order_and_originals() {
        let source = points();
        let mut panel = NumericTransformPanel {
            delta: ["-2.5", "3", "4"].map(str::to_owned),
            ..Default::default()
        };
        panel.stage(STAMP, &source, &never).unwrap();
        let preview = panel.preview_result(STAMP).unwrap();
        assert_point(&preview[0], [-0.5, 4., 4.]);
        assert_point(&preview[1], [-1.5, 6., 4.]);
        assert_eq!(source, points());
        let accepted = panel.accept(STAMP, &never).unwrap();
        assert_eq!(accepted.before, source);
        assert_point(&accepted.after[0], [-0.5, 4., 4.]);
        assert_point(&accepted.after[1], [-1.5, 6., 4.]);
        assert!(panel.preview_result(STAMP).is_none());
        assert!(panel.accept(STAMP, &never).is_err());
    }

    #[test]
    fn numeric_transform_rotate_and_scale_use_shared_pivot() {
        let source = points();
        let mut panel = NumericTransformPanel {
            mode: Mode::Rotate,
            pivot: ["1", "1", "0"].map(str::to_owned),
            angle: "-90".into(),
            ..Default::default()
        };
        panel.stage(STAMP, &source, &never).unwrap();
        let result = panel.accept(STAMP, &never).unwrap();
        assert_point(&result.after[0], [1., 0., 0.]);
        assert_point(&result.after[1], [3., 1., 0.]);
        panel.mode = Mode::Scale;
        panel.factors = ["2", "0.5", "3"].map(str::to_owned);
        panel.stage(STAMP, &source, &never).unwrap();
        let result = panel.accept(STAMP, &never).unwrap();
        assert_point(&result.after[0], [3., 1., 0.]);
        assert_point(&result.after[1], [1., 2., 0.]);
        assert_eq!(result.before, source);
    }

    #[test]
    fn numeric_transform_invalid_inputs_and_selection_bounds_clear_preview() {
        let source = points();
        let mut panel = NumericTransformPanel::default();
        for invalid in ["", "NaN", "inf", "1e999", "不正"] {
            panel.delta[0] = "2".into();
            panel.stage(STAMP, &source, &never).unwrap();
            panel.delta[0] = invalid.into();
            assert!(panel.stage(STAMP, &source, &never).is_err());
            assert!(panel.preview_result(STAMP).is_none());
        }
        panel.mode = Mode::Rotate;
        panel.angle = "361".into();
        assert!(panel.stage(STAMP, &source, &never).is_err());
        panel.angle = "90".into();
        panel.axis = ["0"; 3].map(str::to_owned);
        assert!(panel.stage(STAMP, &source, &never).is_err());
        panel.mode = Mode::Scale;
        for invalid in ["0", "-1", "0.0000001", "1000001"] {
            panel.factors[0] = invalid.into();
            assert!(panel.stage(STAMP, &source, &never).is_err());
            assert!(panel.preview_result(STAMP).is_none());
        }
        panel.cancel();
        assert!(panel.stage(STAMP, &[], &never).is_err());
        assert!(
            panel
                .stage(STAMP, &vec![source[0].clone(); 65], &never)
                .is_err()
        );
        assert_eq!(source, points());
    }

    #[test]
    fn numeric_transform_cancel_and_stale_stamp_never_emit_replacement() {
        let source = points();
        let newer = Stamp {
            revision: STAMP.revision + 1,
            ..STAMP
        };
        let mut panel = NumericTransformPanel::default();
        panel.stage(STAMP, &source, &never).unwrap();
        assert!(panel.preview_result(newer).is_none());
        assert!(panel.accept(newer, &never).is_err());
        panel.stage(STAMP, &source, &never).unwrap();
        panel.sync_stamp(newer);
        assert!(panel.accept(STAMP, &never).is_err());
        panel.stage(STAMP, &source, &never).unwrap();
        assert!(panel.accept(STAMP, &|| true).is_err());
        panel.stage(STAMP, &source, &never).unwrap();
        panel.cancel();
        assert!(panel.accept(STAMP, &never).is_err());
        assert!(panel.stage(STAMP, &source, &|| true).is_err());
        assert_eq!(source, points());
    }

    #[test]
    fn numeric_transform_headless_pointer_preview_cancel_and_confirm() {
        let source = points();
        let mut panel = NumericTransformPanel {
            delta: ["2", "0", "0"].map(str::to_owned),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let mut frame = |events| {
            let mut event = PanelEvent::Idle;
            let mut centers = [egui::Pos2::ZERO; 3];
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(520., 420.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (action, rects) = panel.show_inner(ui, STAMP, &source, &never);
                        event = action;
                        centers = rects.map(|rect| rect.center());
                    });
                },
            );
            (event, centers, panel.preview_result(STAMP).is_some())
        };
        let pointer = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        type Frame = (PanelEvent, [egui::Pos2; 3], bool);
        let click = |frame: &mut dyn FnMut(Vec<egui::Event>) -> Frame, pos| {
            frame(vec![egui::Event::PointerMoved(pos), pointer(pos, true)]);
            frame(vec![pointer(pos, false)])
        };
        let (_, centers, ready) = frame(Vec::new());
        assert!(!ready);
        let (event, centers, ready) = click(&mut frame, centers[1]);
        assert!(matches!(event, PanelEvent::Idle));
        assert!(!ready);
        let (event, _, ready) = click(&mut frame, centers[0]);
        assert!(matches!(event, PanelEvent::Idle));
        assert!(ready);
        // Preview status adds a line above the controls on the next frame.
        let (_, centers, ready) = frame(Vec::new());
        assert!(ready);
        let (event, _, ready) = click(&mut frame, centers[1]);
        let PanelEvent::Confirmed(result) = event else {
            panic!("confirmation did not emit a replacement");
        };
        assert!(!ready);
        assert_point(&result.after[0], [4., 1., 0.]);
        assert_eq!(result.before, source);
        let (_, centers, _) = frame(Vec::new());
        let (_, _, ready) = click(&mut frame, centers[0]);
        assert!(ready);
        let (_, centers, _) = frame(Vec::new());
        let (event, _, ready) = click(&mut frame, centers[2]);
        assert!(matches!(event, PanelEvent::Cancelled));
        assert!(!ready);
        assert_eq!(source, points());
    }
}
