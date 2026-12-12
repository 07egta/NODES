//! Numeric input for the existing native direct-edit adapter.
//! The scene owner supplies an ordered, revision-stamped selection and owns
//! asynchronous execution, cancellation, object IDs, locks and atomic history.
use crate::direct_edit::{DirectCommand, DirectPreview, Stamp, prepare_direct};
use crate::kernel_bridge::{R, Stop, limits::MAX_COORDINATE};
use crate::model::Value;
use eframe::egui;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransformMode {
    Move,
    Rotate,
    Scale,
}

/// Explicitly confirmed UI input, not a committed document mutation.
#[derive(Debug)]
pub struct TransformRequest {
    stamp: Stamp,
    count: usize,
    command: DirectCommand,
}

impl TransformRequest {
    /// Call on the host's existing operation worker, using the captured
    /// world-space selection. The host must subsequently accept the preview
    /// against the *live* stamp and recheck IDs, locks and reference policy.
    pub fn prepare(self, current: Stamp, selection: &[Value], stop: Stop) -> R<DirectPreview> {
        if current != self.stamp || selection.len() != self.count {
            return Err("選択または作品が変更されました。".into());
        }
        prepare_direct(self.stamp, selection, &self.command, stop)
    }
}

#[derive(Debug)]
pub enum PanelAction {
    Idle,
    Cancelled,
    Invalidated,
    Confirmed(TransformRequest),
}

/// Ephemeral draft. No geometry is evaluated from the rendering callback.
pub struct NumericTransformPanel {
    stamp: Stamp,
    count: usize,
    active: bool,
    mode: TransformMode,
    delta: [String; 3],
    pivot: [String; 3],
    axis: [String; 3],
    angle: String,
    uniform: bool,
    factors: [String; 3],
}

fn fields(values: [f64; 3]) -> [String; 3] {
    values.map(|v| v.to_string())
}

fn scalar(value: &str, name: &str) -> R<f64> {
    let n = value
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("{name}: 有効な数値を入力してください。"))?;
    if !n.is_finite() {
        return Err(format!("{name}: 有限の数値を入力してください。"));
    }
    Ok(n)
}

fn vector(values: &[String; 3], name: &str) -> R<[f64; 3]> {
    Ok([
        scalar(&values[0], &format!("{name} X"))?,
        scalar(&values[1], &format!("{name} Y"))?,
        scalar(&values[2], &format!("{name} Z"))?,
    ])
}

fn coordinates(values: &[String; 3], name: &str) -> R<[f64; 3]> {
    let p = vector(values, name)?;
    if p.iter().any(|v| v.abs() > MAX_COORDINATE) {
        return Err(format!("{name}: 座標の上限を超えています。"));
    }
    Ok(p)
}

fn vector_fields(ui: &mut egui::Ui, title: &str, values: &mut [String; 3]) {
    ui.label(title);
    ui.horizontal_wrapped(|ui| {
        for (axis, value) in ["X", "Y", "Z"].into_iter().zip(values) {
            ui.label(axis);
            ui.add(egui::TextEdit::singleline(value).desired_width(70.));
        }
    });
}

impl NumericTransformPanel {
    pub fn begin(stamp: Stamp, count: usize, mode: TransformMode) -> R<Self> {
        if !(1..=64).contains(&count) {
            return Err("独立 CAD 形状を 1〜64 個選択してください。".into());
        }
        Ok(Self {
            stamp,
            count,
            active: true,
            mode,
            delta: fields([0.; 3]),
            pivot: fields([0.; 3]),
            axis: fields([0., 0., 1.]),
            angle: "0".into(),
            uniform: true,
            factors: fields([1.; 3]),
        })
    }

    pub fn cancel(&mut self) -> PanelAction {
        if !self.active {
            return PanelAction::Idle;
        }
        self.active = false;
        PanelAction::Cancelled
    }

    fn check_context(&mut self, current: Stamp, count: usize) -> Option<PanelAction> {
        if !self.active {
            return Some(PanelAction::Idle);
        }
        if current != self.stamp || count != self.count {
            self.active = false;
            return Some(PanelAction::Invalidated);
        }
        None
    }

    fn command(&self) -> R<DirectCommand> {
        // Match the existing adapter's admission limits for immediate input
        // feedback. The adapter remains authoritative at operation execution.
        match self.mode {
            TransformMode::Move => Ok(DirectCommand::Move(coordinates(&self.delta, "移動量")?)),
            TransformMode::Rotate => {
                let pivot = coordinates(&self.pivot, "回転中心")?;
                let axis = coordinates(&self.axis, "回転軸")?;
                crate::curve_geometry::unit(axis)?;
                let degrees = scalar(&self.angle, "角度")?;
                if degrees.abs() > 360. {
                    return Err("回転角は -360〜360 度で指定してください。".into());
                }
                Ok(DirectCommand::Rotate {
                    pivot,
                    axis,
                    degrees,
                })
            }
            TransformMode::Scale => {
                let pivot = coordinates(&self.pivot, "拡大縮小の中心")?;
                let factors = if self.uniform {
                    [scalar(&self.factors[0], "均等倍率")?; 3]
                } else {
                    vector(&self.factors, "軸別倍率")?
                };
                if factors.iter().any(|v| !(1e-6..=1e6).contains(v)) {
                    return Err("倍率は 0.000001〜1000000 で指定してください。".into());
                }
                Ok(DirectCommand::Scale { pivot, factors })
            }
        }
    }

    fn confirm(&mut self, current: Stamp, count: usize) -> PanelAction {
        if let Some(action) = self.check_context(current, count) {
            return action;
        }
        let Ok(command) = self.command() else {
            return PanelAction::Idle;
        };
        self.active = false;
        PanelAction::Confirmed(TransformRequest {
            stamp: self.stamp,
            count: self.count,
            command,
        })
    }

    /// Embed in the ordinary CAD host. The same context must be updated when
    /// document, geometry, selection order, layer or lock state changes.
    pub fn show(&mut self, ui: &mut egui::Ui, current: Stamp, count: usize) -> PanelAction {
        self.render(ui, current, count).0
    }

    fn render(
        &mut self,
        ui: &mut egui::Ui,
        current: Stamp,
        count: usize,
    ) -> (PanelAction, Option<[egui::Rect; 2]>) {
        if let Some(action) = self.check_context(current, count) {
            return (action, None);
        }
        ui.heading("数値変換");
        ui.label(format!("選択: {} 個 / ワールド座標", self.count));
        ui.horizontal_wrapped(|ui| {
            ui.radio_value(&mut self.mode, TransformMode::Move, "移動");
            ui.radio_value(&mut self.mode, TransformMode::Rotate, "回転");
            ui.radio_value(&mut self.mode, TransformMode::Scale, "拡大縮小");
        });
        match self.mode {
            TransformMode::Move => vector_fields(ui, "相対移動量 (mm)", &mut self.delta),
            TransformMode::Rotate => {
                vector_fields(ui, "回転中心 (mm)", &mut self.pivot);
                vector_fields(ui, "回転軸方向", &mut self.axis);
                ui.horizontal(|ui| {
                    ui.label("角度 (度)");
                    ui.add(egui::TextEdit::singleline(&mut self.angle).desired_width(90.));
                });
            }
            TransformMode::Scale => {
                vector_fields(ui, "拡大縮小の中心 (mm)", &mut self.pivot);
                ui.checkbox(&mut self.uniform, "均等倍率");
                if self.uniform {
                    ui.horizontal(|ui| {
                        ui.label("倍率");
                        ui.add(egui::TextEdit::singleline(&mut self.factors[0]).desired_width(90.));
                    });
                } else {
                    vector_fields(ui, "軸別倍率", &mut self.factors);
                }
            }
        }
        let validation = self.command();
        if let Err(message) = &validation {
            ui.label(message);
        }
        let (confirm, cancel) = ui
            .horizontal(|ui| {
                (
                    ui.add_enabled(validation.is_ok(), egui::Button::new("確定")),
                    ui.button("取消"),
                )
            })
            .inner;
        let action = if cancel.clicked() {
            self.cancel()
        } else if confirm.clicked() {
            self.confirm(current, count)
        } else {
            PanelAction::Idle
        };
        (action, Some([confirm.rect, cancel.rect]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAMP: Stamp = Stamp {
        session: 1,
        revision: 7,
    };

    fn never() -> bool {
        false
    }

    fn request(panel: &mut NumericTransformPanel) -> TransformRequest {
        let PanelAction::Confirmed(request) = panel.confirm(STAMP, panel.count) else {
            panic!("expected one explicit confirmation");
        };
        request
    }

    fn assert_points(values: &[Value], expected: &[[f64; 3]]) {
        assert_eq!(values.len(), expected.len());
        for (value, expected) in values.iter().zip(expected) {
            let Value::Point(p) = value else {
                panic!("expected point");
            };
            for (&a, &b) in p.iter().zip(expected) {
                assert!((a - b).abs() < 1e-9, "{a} != {b}");
            }
        }
    }

    #[test]
    fn move_multiple_negative_and_exponent_inputs_preserve_order() {
        let mut panel = NumericTransformPanel::begin(STAMP, 2, TransformMode::Move).unwrap();
        panel.delta = ["-2.5".into(), "3e1".into(), " 0.25 ".into()];
        let source = [Value::Point([1., 2., 3.]), Value::Point([-5., 0., 1.])];
        let preview = request(&mut panel).prepare(STAMP, &source, &never).unwrap();
        assert_points(preview.result(), &[[-1.5, 32., 3.25], [-7.5, 30., 1.25]]);
        let replacement = preview.accept(STAMP, &never).unwrap();
        assert_eq!(replacement.before, source.to_vec());
        assert_points(&source, &[[1., 2., 3.], [-5., 0., 1.]]);
        assert!(matches!(panel.confirm(STAMP, 2), PanelAction::Idle));
    }

    #[test]
    fn rotation_and_axis_scale_use_one_explicit_world_pivot() {
        let source = [Value::Point([2., 1., 0.]), Value::Point([1., 3., 0.])];
        let mut rotate = NumericTransformPanel::begin(STAMP, 2, TransformMode::Rotate).unwrap();
        rotate.pivot = fields([1., 1., 0.]);
        rotate.angle = "90".into();
        let preview = request(&mut rotate)
            .prepare(STAMP, &source, &never)
            .unwrap();
        assert_points(preview.result(), &[[1., 2., 0.], [-1., 1., 0.]]);
        let rotated = preview.accept(STAMP, &never).unwrap().after;
        let mut scale = NumericTransformPanel::begin(STAMP, 2, TransformMode::Scale).unwrap();
        scale.pivot = fields([1., 1., 0.]);
        scale.uniform = false;
        scale.factors = fields([2., 0.5, 3.]);
        let preview = request(&mut scale)
            .prepare(STAMP, &rotated, &never)
            .unwrap();
        assert_points(preview.result(), &[[1., 1.5, 0.], [-3., 1., 0.]]);
    }

    #[test]
    fn uniform_scale_default_and_hidden_invalid_fields() {
        let source = [Value::Point([3., -2., 4.])];
        let mut panel = NumericTransformPanel::begin(STAMP, 1, TransformMode::Scale).unwrap();
        panel.factors[0] = "0.5".into();
        panel.factors[1] = "invalid".into();
        let preview = request(&mut panel).prepare(STAMP, &source, &never).unwrap();
        assert_points(preview.result(), &[[1.5, -1., 2.]]);
        let mut identity = NumericTransformPanel::begin(STAMP, 1, TransformMode::Scale).unwrap();
        let preview = request(&mut identity)
            .prepare(STAMP, &source, &never)
            .unwrap();
        assert_points(preview.result(), &[[3., -2., 4.]]);
    }

    #[test]
    fn invalid_input_never_submits_and_can_be_corrected() {
        let mut panel = NumericTransformPanel::begin(STAMP, 1, TransformMode::Move).unwrap();
        for invalid in ["", "abc", "NaN", "inf", "1e999"] {
            panel.delta[0] = invalid.into();
            assert!(matches!(panel.confirm(STAMP, 1), PanelAction::Idle));
        }
        panel.delta[0] = (MAX_COORDINATE * 2.).to_string();
        assert!(panel.command().is_err());
        panel.mode = TransformMode::Rotate;
        panel.axis = fields([0.; 3]);
        assert!(panel.command().is_err());
        panel.axis = fields([0., 0., 1.]);
        panel.angle = "361".into();
        assert!(panel.command().is_err());
        panel.mode = TransformMode::Scale;
        for invalid in ["0", "-1", "1e-7", "1e7"] {
            panel.factors[0] = invalid.into();
            assert!(panel.command().is_err());
        }
        panel.factors[0] = "2".into();
        assert!(matches!(panel.confirm(STAMP, 1), PanelAction::Confirmed(_)));
        assert!(NumericTransformPanel::begin(STAMP, 0, TransformMode::Move).is_err());
        assert!(NumericTransformPanel::begin(STAMP, 65, TransformMode::Move).is_err());
    }

    #[test]
    fn cancel_stale_selection_and_failed_batch_emit_no_replacement() {
        let changed = Stamp {
            revision: 8,
            ..STAMP
        };
        let source = [Value::Point([1., 2., 3.]), Value::Number(2.)];
        let mut cancelled = NumericTransformPanel::begin(STAMP, 2, TransformMode::Move).unwrap();
        assert!(matches!(cancelled.cancel(), PanelAction::Cancelled));
        assert!(matches!(cancelled.confirm(STAMP, 2), PanelAction::Idle));
        let mut stale = NumericTransformPanel::begin(STAMP, 2, TransformMode::Move).unwrap();
        assert!(matches!(
            stale.confirm(changed, 2),
            PanelAction::Invalidated
        ));
        let mut pending = NumericTransformPanel::begin(STAMP, 2, TransformMode::Move).unwrap();
        assert!(
            request(&mut pending)
                .prepare(changed, &source, &never)
                .is_err()
        );
        let mut wrong_count = NumericTransformPanel::begin(STAMP, 2, TransformMode::Move).unwrap();
        assert!(
            request(&mut wrong_count)
                .prepare(STAMP, &source[..1], &never)
                .is_err()
        );
        let mut failed = NumericTransformPanel::begin(STAMP, 2, TransformMode::Move).unwrap();
        assert!(
            request(&mut failed)
                .prepare(STAMP, &source, &never)
                .is_err()
        );
        assert_eq!(source, [Value::Point([1., 2., 3.]), Value::Number(2.)]);
        let mut stopped = NumericTransformPanel::begin(STAMP, 1, TransformMode::Move).unwrap();
        assert!(
            request(&mut stopped)
                .prepare(STAMP, &source[..1], &|| true)
                .is_err()
        );
        let mut accepted = NumericTransformPanel::begin(STAMP, 1, TransformMode::Move).unwrap();
        let preview = request(&mut accepted)
            .prepare(STAMP, &source[..1], &never)
            .unwrap();
        assert!(preview.accept(changed, &never).is_err());
    }

    fn frame(
        ctx: &egui::Context,
        panel: &mut NumericTransformPanel,
        events: Vec<egui::Event>,
    ) -> (PanelAction, Option<[egui::Rect; 2]>) {
        let mut result = (PanelAction::Idle, None);
        let _ = ctx.run(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640., 480.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let next = panel.render(ui, STAMP, 1);
                    if matches!(&result.0, PanelAction::Idle) {
                        result = next;
                    }
                });
            },
        );
        result
    }

    fn click(
        ctx: &egui::Context,
        panel: &mut NumericTransformPanel,
        pos: egui::Pos2,
    ) -> PanelAction {
        let event = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = frame(
            ctx,
            panel,
            vec![egui::Event::PointerMoved(pos), event(true)],
        );
        frame(ctx, panel, vec![event(false)]).0
    }

    #[test]
    fn headless_pointer_confirm_cancel_and_disabled_confirm() {
        let ctx = egui::Context::default();
        let mut panel = NumericTransformPanel::begin(STAMP, 1, TransformMode::Move).unwrap();
        panel.delta[0] = "bad".into();
        let buttons = frame(&ctx, &mut panel, vec![]).1.unwrap();
        assert!(matches!(
            click(&ctx, &mut panel, buttons[0].center()),
            PanelAction::Idle
        ));
        panel.delta[0] = "2".into();
        let buttons = frame(&ctx, &mut panel, vec![]).1.unwrap();
        let PanelAction::Confirmed(request) = click(&ctx, &mut panel, buttons[0].center()) else {
            panic!("valid confirm button did not submit");
        };
        let preview = request
            .prepare(STAMP, &[Value::Point([1., 2., 3.])], &never)
            .unwrap();
        assert_points(preview.result(), &[[3., 2., 3.]]);
        assert!(matches!(
            frame(&ctx, &mut panel, vec![]).0,
            PanelAction::Idle
        ));

        let ctx = egui::Context::default();
        let mut panel = NumericTransformPanel::begin(STAMP, 1, TransformMode::Rotate).unwrap();
        let buttons = frame(&ctx, &mut panel, vec![]).1.unwrap();
        assert!(matches!(
            click(&ctx, &mut panel, buttons[1].center()),
            PanelAction::Cancelled
        ));
        assert!(matches!(
            frame(&ctx, &mut panel, vec![]).0,
            PanelAction::Idle
        ));
    }
}
