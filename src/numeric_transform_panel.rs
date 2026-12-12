//! Numeric input frontend for the existing independent-object direct-edit adapter.
//! The host owns selection IDs, eligibility, document revisions, jobs and history.
use crate::direct_edit::{DirectCommand, DirectPreview, Stamp, prepare_direct};
use crate::kernel_bridge::{R, Stop, limits::MAX_COORDINATE};
use crate::model::Value;
use eframe::egui;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Move,
    Rotate,
    Scale,
}

/// An explicit confirmation, not a mutation. Run prepare off the UI thread
/// with the captured, eligible world-space values, then accept the preview
/// against the live stamp and atomically commit through the document owner.
#[derive(Debug)]
pub struct TransformRequest {
    stamp: Stamp,
    count: usize,
    command: DirectCommand,
}

impl TransformRequest {
    pub fn prepare(self, current: Stamp, values: &[Value], stop: Stop<'_>) -> R<DirectPreview> {
        if current != self.stamp || values.len() != self.count {
            return Err("作品または選択が変更されました。操作をやり直してください。".into());
        }
        prepare_direct(self.stamp, values, &self.command, stop)
    }
}

/// A host must discard pending requests/results on cancellation or a changed
/// session stamp. A Confirmed action still requires successful preparation,
/// live-stamp acceptance, eligibility recheck and a single history commit.
#[must_use]
#[derive(Debug)]
pub enum PanelAction {
    Idle,
    Cancelled,
    Stale,
    Confirmed(TransformRequest),
}

pub struct NumericTransformPanel {
    stamp: Stamp,
    count: usize,
    open: bool,
    mode: Mode,
    delta: [String; 3],
    pivot: [String; 3],
    axis: [String; 3],
    angle: String,
    uniform: bool,
    factors: [String; 3],
    error: Option<String>,
}

fn text_values(values: [&str; 3]) -> [String; 3] {
    values.map(str::to_owned)
}

fn finite(value: &str, label: &str) -> R<f64> {
    value
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("{label}: 有限の数値を入力してください。"))
}

fn vector(values: &[String; 3], label: &str, bounded: bool) -> R<[f64; 3]> {
    let mut result = [0.; 3];
    for (i, axis) in ["X", "Y", "Z"].iter().enumerate() {
        result[i] = finite(&values[i], &format!("{label} {axis}"))?;
        if bounded && result[i].abs() > MAX_COORDINATE {
            return Err(format!("{label} {axis}: 座標上限を超えています。"));
        }
    }
    Ok(result)
}

fn field(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(
            egui::TextEdit::singleline(value)
                .desired_width(110.)
                .char_limit(64),
        );
    });
}

fn fields(ui: &mut egui::Ui, label: &str, values: &mut [String; 3]) {
    ui.push_id(label, |ui| {
        ui.label(label);
        for (axis, value) in ["X", "Y", "Z"].into_iter().zip(values.iter_mut()) {
            field(ui, axis, value);
        }
    });
}

impl NumericTransformPanel {
    /// Only the document owner can resolve selected object IDs, including
    /// effective locks, links and placement. Never pass preview-node values.
    pub fn begin(stamp: Stamp, count: usize) -> R<Self> {
        if !(1..=64).contains(&count) {
            return Err("編集可能な独立 CAD 形状を 1〜64 個選択してください。".into());
        }
        Ok(Self {
            stamp,
            count,
            open: true,
            mode: Mode::Move,
            delta: text_values(["0", "0", "0"]),
            pivot: text_values(["0", "0", "0"]),
            axis: text_values(["0", "0", "1"]),
            angle: "0".into(),
            uniform: true,
            factors: text_values(["1", "1", "1"]),
            error: None,
        })
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn cancel(&mut self) {
        self.open = false;
        self.error = None;
    }

    fn command(&self) -> R<DirectCommand> {
        // Only input validation/dispatch here; direct_edit remains the
        // authority for geometry, axis normalization and transform semantics.
        match self.mode {
            Mode::Move => Ok(DirectCommand::Move(vector(&self.delta, "移動量", true)?)),
            Mode::Rotate => {
                let pivot = vector(&self.pivot, "中心", true)?;
                let axis = vector(&self.axis, "回転軸", true)?;
                if axis.iter().all(|v| *v == 0.) {
                    return Err("回転軸をゼロ以外にしてください。".into());
                }
                let degrees = finite(&self.angle, "角度")?;
                if degrees.abs() > 360. {
                    return Err("回転角は -360〜360 度で指定してください。".into());
                }
                Ok(DirectCommand::Rotate {
                    pivot,
                    axis,
                    degrees,
                })
            }
            Mode::Scale => {
                let pivot = vector(&self.pivot, "中心", true)?;
                let factors = if self.uniform {
                    [finite(&self.factors[0], "倍率")?; 3]
                } else {
                    vector(&self.factors, "倍率", false)?
                };
                if factors.iter().any(|f| !(1e-6..=1e6).contains(f)) {
                    return Err("倍率は 0.000001〜1000000 の範囲にしてください。".into());
                }
                Ok(DirectCommand::Scale { pivot, factors })
            }
        }
    }

    fn draw(&mut self, ui: &mut egui::Ui) -> (egui::Response, egui::Response) {
        ui.heading("数値変換");
        ui.label(format!("選択: {} 個 / ワールド座標", self.count));
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.mode, Mode::Move, "移動");
            ui.selectable_value(&mut self.mode, Mode::Rotate, "回転");
            ui.selectable_value(&mut self.mode, Mode::Scale, "拡大縮小");
        });
        match self.mode {
            Mode::Move => fields(ui, "相対移動量 (mm)", &mut self.delta),
            Mode::Rotate => {
                fields(ui, "回転中心 (mm)", &mut self.pivot);
                fields(ui, "回転軸 (方向)", &mut self.axis);
                field(ui, "角度 (度)", &mut self.angle);
            }
            Mode::Scale => {
                fields(ui, "拡大縮小の中心 (mm)", &mut self.pivot);
                ui.checkbox(&mut self.uniform, "均等倍率");
                if self.uniform {
                    field(ui, "倍率", &mut self.factors[0]);
                } else {
                    fields(ui, "軸別倍率", &mut self.factors);
                }
                ui.small("1 = 等倍。0 や負の倍率は不可。");
            }
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        ui.horizontal(|ui| (ui.button("確定"), ui.button("取消")))
            .inner
    }

    fn dispatch(&mut self, confirm: bool, cancel: bool) -> PanelAction {
        if !self.open {
            return PanelAction::Idle;
        }
        if cancel {
            self.cancel();
            return PanelAction::Cancelled;
        }
        if !confirm {
            return PanelAction::Idle;
        }
        match self.command() {
            Ok(command) => {
                self.cancel();
                PanelAction::Confirmed(TransformRequest {
                    stamp: self.stamp,
                    count: self.count,
                    command,
                })
            }
            Err(error) => {
                self.error = Some(error);
                PanelAction::Idle
            }
        }
    }

    /// Paint only while the originating selection is still current. A host
    /// must increment its stamp even for same-count selection replacement.
    /// A numeric edit is local; only clicking Confirm emits a typed request.
    pub fn show(&mut self, ui: &mut egui::Ui, current: Stamp, count: usize) -> PanelAction {
        self.show_frame(ui, current, count, |_, _| {})
    }

    fn show_frame(
        &mut self,
        ui: &mut egui::Ui,
        current: Stamp,
        count: usize,
        observe: impl FnOnce(egui::Rect, egui::Rect),
    ) -> PanelAction {
        if !self.open {
            return PanelAction::Idle;
        }
        if current != self.stamp || count != self.count {
            self.cancel();
            return PanelAction::Stale;
        }
        let (confirm, cancel) = self.draw(ui);
        observe(confirm.rect, cancel.rect);
        self.dispatch(confirm.clicked(), cancel.clicked())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAMP: Stamp = Stamp {
        session: 7,
        revision: 12,
    };
    const STALE: Stamp = Stamp {
        session: 7,
        revision: 13,
    };

    fn never() -> bool {
        false
    }

    fn request(panel: &mut NumericTransformPanel) -> TransformRequest {
        let PanelAction::Confirmed(request) = panel.dispatch(true, false) else {
            panic!("expected one confirmation");
        };
        assert!(!panel.is_open());
        assert!(matches!(panel.dispatch(true, false), PanelAction::Idle));
        request
    }

    fn points_near(actual: &[Value], expected: &[[f64; 3]]) {
        assert_eq!(actual.len(), expected.len());
        for (value, point) in actual.iter().zip(expected) {
            let Value::Point(actual) = value else {
                panic!("expected point");
            };
            for (a, b) in actual.iter().zip(point) {
                assert!((a - b).abs() < 1e-9, "{a} != {b}");
            }
        }
    }

    #[test]
    fn relative_move_is_ordered_and_only_returns_a_replacement() {
        let original = vec![Value::Point([2., 1., 0.]), Value::Point([-3., 4., 5.])];
        let mut panel = NumericTransformPanel::begin(STAMP, original.len()).unwrap();
        panel.delta = text_values(["-1.5", " 2 ", "3e0"]);
        assert!(matches!(panel.dispatch(false, false), PanelAction::Idle));
        let result = request(&mut panel)
            .prepare(STAMP, &original, &never)
            .unwrap()
            .accept(STAMP, &never)
            .unwrap();
        assert_eq!(result.before, original);
        points_near(&result.after, &[[0.5, 3., 3.], [-4.5, 6., 8.]]);
        points_near(&original, &[[2., 1., 0.], [-3., 4., 5.]]);
    }

    #[test]
    fn pivoted_rotation_and_both_scale_modes_apply_to_every_selected_point() {
        let original = vec![Value::Point([2., 1., 0.]), Value::Point([1., 3., 0.])];
        let mut rotate = NumericTransformPanel::begin(STAMP, 2).unwrap();
        rotate.mode = Mode::Rotate;
        rotate.pivot = text_values(["1", "1", "0"]);
        rotate.axis = text_values(["0", "0", "2"]);
        rotate.angle = "-90".into();
        let rotated = request(&mut rotate)
            .prepare(STAMP, &original, &never)
            .unwrap()
            .accept(STAMP, &never)
            .unwrap();
        points_near(&rotated.after, &[[1., 0., 0.], [3., 1., 0.]]);

        for (uniform, expected) in [
            (true, [[3., 1., 0.], [1., 5., 0.]]),
            (false, [[3., 1., 0.], [1., 7., 0.]]),
        ] {
            let mut scale = NumericTransformPanel::begin(STAMP, 2).unwrap();
            scale.mode = Mode::Scale;
            scale.pivot = text_values(["1", "1", "0"]);
            scale.uniform = uniform;
            scale.factors = text_values(["2", "3", "0.5"]);
            let scaled = request(&mut scale)
                .prepare(STAMP, &original, &never)
                .unwrap()
                .accept(STAMP, &never)
                .unwrap();
            assert_eq!(scaled.before, original);
            points_near(&scaled.after, &expected);
        }
    }

    #[test]
    fn invalid_text_and_out_of_range_parameters_do_not_confirm() {
        let mut panel = NumericTransformPanel::begin(STAMP, 1).unwrap();
        for bad in ["", "NaN", "inf", "1e999", "1000001", "abc"] {
            panel.delta[0] = bad.into();
            assert!(matches!(panel.dispatch(true, false), PanelAction::Idle));
            assert!(panel.is_open());
            assert!(panel.error.is_some());
        }
        panel.mode = Mode::Rotate;
        panel.angle = "361".into();
        assert!(matches!(panel.dispatch(true, false), PanelAction::Idle));
        panel.angle = "90".into();
        panel.axis = text_values(["0", "0", "0"]);
        assert!(matches!(panel.dispatch(true, false), PanelAction::Idle));
        panel.mode = Mode::Scale;
        for bad in ["0", "-1", "0.0000001", "1000001"] {
            panel.factors[0] = bad.into();
            assert!(matches!(panel.dispatch(true, false), PanelAction::Idle));
        }
        panel.uniform = false;
        panel.factors = text_values(["1", "2", "NaN"]);
        assert!(matches!(panel.dispatch(true, false), PanelAction::Idle));
        assert!(panel.is_open());
        panel.uniform = true;
        // An inactive axis field must not poison uniform scaling.
        let _ = request(&mut panel);
    }

    #[test]
    fn selection_revision_and_cancel_boundaries_are_explicit() {
        assert!(NumericTransformPanel::begin(STAMP, 0).is_err());
        assert!(NumericTransformPanel::begin(STAMP, 65).is_err());
        let original = [Value::Point([1., 2., 3.])];
        let begin = || NumericTransformPanel::begin(STAMP, 1).unwrap();
        let mut cancelled = begin();
        assert!(matches!(
            cancelled.dispatch(true, true),
            PanelAction::Cancelled
        ));
        assert!(matches!(cancelled.dispatch(true, false), PanelAction::Idle));
        assert!(
            request(&mut begin())
                .prepare(STALE, &original, &never)
                .is_err()
        );
        assert!(request(&mut begin()).prepare(STAMP, &[], &never).is_err());
        assert!(
            request(&mut begin())
                .prepare(STAMP, &original, &|| true)
                .is_err()
        );
        let prepared = request(&mut begin())
            .prepare(STAMP, &original, &never)
            .unwrap();
        assert!(prepared.accept(STALE, &never).is_err());
        let prepared = request(&mut begin())
            .prepare(STAMP, &original, &never)
            .unwrap();
        assert!(prepared.accept(STAMP, &|| true).is_err());
        points_near(&original, &[[1., 2., 3.]]);
    }

    fn frame(
        ctx: &egui::Context,
        panel: &mut NumericTransformPanel,
        stamp: Stamp,
        events: Vec<egui::Event>,
    ) -> (PanelAction, Option<(egui::Rect, egui::Rect)>) {
        let mut action = PanelAction::Idle;
        let mut buttons = None;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400., 480.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    action = panel.show_frame(ui, stamp, 2, |confirm, cancel| {
                        buttons = Some((confirm, cancel));
                    });
                });
            },
        );
        (action, buttons)
    }

    fn click(
        ctx: &egui::Context,
        panel: &mut NumericTransformPanel,
        pos: egui::Pos2,
    ) -> PanelAction {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let (pressed, _) = frame(
            ctx,
            panel,
            STAMP,
            vec![egui::Event::PointerMoved(pos), button(true)],
        );
        assert!(matches!(pressed, PanelAction::Idle));
        frame(ctx, panel, STAMP, vec![button(false)]).0
    }

    #[test]
    fn headless_egui_confirm_cancel_and_stale_selection() {
        for confirm in [true, false] {
            let ctx = egui::Context::default();
            let mut panel = NumericTransformPanel::begin(STAMP, 2).unwrap();
            panel.delta = text_values(["1", "2", "3"]);
            let (idle, buttons) = frame(&ctx, &mut panel, STAMP, vec![]);
            assert!(matches!(idle, PanelAction::Idle));
            let (ok, cancel) = buttons.unwrap();
            let action = click(&ctx, &mut panel, if confirm { ok } else { cancel }.center());
            if confirm {
                let PanelAction::Confirmed(request) = action else {
                    panic!("confirm click did not emit request");
                };
                let values = [Value::Point([0.; 3]), Value::Point([1.; 3])];
                let result = request
                    .prepare(STAMP, &values, &never)
                    .unwrap()
                    .accept(STAMP, &never)
                    .unwrap();
                points_near(&result.after, &[[1., 2., 3.], [2., 3., 4.]]);
            } else {
                assert!(matches!(action, PanelAction::Cancelled));
            }
            assert!(!panel.is_open());
        }
        let ctx = egui::Context::default();
        let mut panel = NumericTransformPanel::begin(STAMP, 2).unwrap();
        let (action, buttons) = frame(&ctx, &mut panel, STALE, vec![]);
        assert!(matches!(action, PanelAction::Stale));
        assert!(buttons.is_none());
        assert!(!panel.is_open());
    }
}
