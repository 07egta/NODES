//! Named camera views for the lifetime of the active document.
//! No project serialization, geometry or camera mathematics changes.

use super::{MAX_CAMERA_SPAN, MIN_CAMERA_SPAN, V3, Viewport};
use eframe::egui;

const MAX_VIEWS: usize = 64;
const MAX_NAME_CHARS: usize = 80;

#[derive(Clone, Copy, Debug, PartialEq)]
struct ViewState {
    yaw: f64,
    pitch: f64,
    target: V3,
    span: f64,
    orthographic: bool,
}

impl ViewState {
    fn valid(self) -> bool {
        self.yaw.is_finite()
            && self.pitch.is_finite()
            && self.target.iter().all(|value| value.is_finite())
            && (MIN_CAMERA_SPAN..=MAX_CAMERA_SPAN).contains(&self.span)
    }

    fn projection_label(self) -> &'static str {
        if self.orthographic {
            "正投影"
        } else {
            "透視投影"
        }
    }
}

struct NamedView {
    name: String,
    state: ViewState,
}

#[derive(Default)]
pub(super) struct NamedViews {
    entries: Vec<NamedView>,
    selected: Option<usize>,
    name: String,
    status: Option<&'static str>,
}

impl NamedViews {
    fn checked_name(&self, except: Option<usize>) -> Result<String, &'static str> {
        let name = self.name.trim();
        if name.is_empty()
            || name.chars().count() > MAX_NAME_CHARS
            || name.chars().any(char::is_control)
        {
            return Err("名前は1〜80文字で、制御文字は使えません。");
        }
        if self
            .entries
            .iter()
            .enumerate()
            .any(|(i, entry)| Some(i) != except && entry.name == name)
        {
            return Err("同じ名前が存在します。別の名前を指定してください。");
        }
        Ok(name.to_owned())
    }

    fn select(&mut self, index: usize) {
        if let Some(entry) = self.entries.get(index) {
            self.selected = Some(index);
            self.name.clone_from(&entry.name);
            self.status = None;
        }
    }

    fn add(&mut self, state: ViewState) -> Result<(), &'static str> {
        if self.entries.len() >= MAX_VIEWS {
            return Err("登録上限は64件です。");
        }
        if !state.valid() {
            return Err("現在のカメラ状態を登録できません。");
        }
        let name = self.checked_name(None)?;
        self.entries.push(NamedView { name, state });
        self.select(self.entries.len() - 1);
        Ok(())
    }

    fn rename(&mut self) -> Result<(), &'static str> {
        let index = self.selected.ok_or("ビューを選択してください。")?;
        let name = self.checked_name(Some(index))?;
        let entry = self.entries.get_mut(index).ok_or("ビューがありません。")?;
        entry.name = name;
        self.name.clone_from(&entry.name);
        Ok(())
    }

    fn update(&mut self, state: ViewState) -> Result<(), &'static str> {
        if !state.valid() {
            return Err("現在のカメラ状態を登録できません。");
        }
        let index = self.selected.ok_or("ビューを選択してください。")?;
        let entry = self.entries.get_mut(index).ok_or("ビューがありません。")?;
        entry.state = state;
        Ok(())
    }

    fn selected_state(&self) -> Option<ViewState> {
        self.entries.get(self.selected?).map(|entry| entry.state)
    }

    fn delete(&mut self) -> Result<(), &'static str> {
        let index = self.selected.ok_or("ビューを選択してください。")?;
        if index >= self.entries.len() {
            return Err("ビューがありません。");
        }
        self.entries.remove(index);
        self.selected = None;
        self.name.clear();
        Ok(())
    }

    fn show(&mut self, ui: &mut egui::Ui, current: ViewState) -> Option<ViewState> {
        let mut recalled = None;
        egui::CollapsingHeader::new("名前付きビュー")
            .default_open(false)
            .show(ui, |ui| {
                ui.label("一時保存：作品の切替・終了で消えます。");
                let mut selected = self.selected;
                let label = self
                    .selected
                    .and_then(|i| self.entries.get(i))
                    .map_or_else(
                        || "ビューを選択".to_owned(),
                        |entry| format!("{}（{}）", entry.name, entry.state.projection_label()),
                    );
                egui::ComboBox::from_id_salt("named-view-selection")
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        for (i, entry) in self.entries.iter().enumerate() {
                            let label =
                                format!("{}（{}）", entry.name, entry.state.projection_label());
                            ui.selectable_value(&mut selected, Some(i), label);
                        }
                    });
                if selected != self.selected
                    && let Some(index) = selected
                {
                    self.select(index);
                }
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.name)
                            .hint_text("ビュー名")
                            .char_limit(MAX_NAME_CHARS + 1)
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    self.status = None;
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.small_button("現在の視点を登録").clicked() {
                        self.status = Some(self.add(current).err().unwrap_or("登録しました。"));
                    }
                    let has_selection = self.selected_state().is_some();
                    if ui
                        .add_enabled(has_selection, egui::Button::new("呼び出し").small())
                        .clicked()
                    {
                        recalled = self.selected_state();
                        self.status = Some("呼び出しました。");
                    }
                    if ui
                        .add_enabled(has_selection, egui::Button::new("改名").small())
                        .on_hover_text("選択したビューの名前のみ変更")
                        .clicked()
                    {
                        self.status = Some(self.rename().err().unwrap_or("改名しました。"));
                    }
                    if ui
                        .add_enabled(
                            has_selection,
                            egui::Button::new("現在の視点で更新").small(),
                        )
                        .on_hover_text("選択したビューのカメラ状態を置き換える")
                        .clicked()
                    {
                        self.status = Some(self.update(current).err().unwrap_or("更新しました。"));
                    }
                    if ui
                        .add_enabled(has_selection, egui::Button::new("削除").small())
                        .on_hover_text("選択したビューのみ削除")
                        .clicked()
                    {
                        self.status = Some(self.delete().err().unwrap_or("削除しました。"));
                    }
                });
                if let Some(status) = self.status {
                    ui.label(status);
                }
            });
        recalled
    }
}

impl Viewport {
    fn named_view_state(&self) -> ViewState {
        ViewState {
            yaw: self.yaw,
            pitch: self.pitch,
            target: self.target,
            span: self.span,
            orthographic: self.orthographic,
        }
    }

    fn restore_named_view(&mut self, state: ViewState) {
        self.yaw = state.yaw;
        self.pitch = state.pitch;
        self.target = state.target;
        self.span = state.span;
        self.orthographic = state.orthographic;
        // Explicit recall wins over auto-rotation and any pending fit.
        self.auto_rotate = false;
        self.first_fit = false;
        self.fit_requested = false;
        // The old projection and projection-bound gestures cannot be reused.
        self.projected = None;
        self.hover = Default::default();
        self.empty_box_press = None;
        self.box_drag = None;
        self.pending_box_selection = None;
    }

    pub(super) fn named_view_controls(&mut self, ui: &mut egui::Ui) {
        let current = self.named_view_state();
        if let Some(state) = self.named_views.show(ui, current) {
            self.restore_named_view(state);
            // The parent paints the viewport before these controls.
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::PreviewItem;
    use nodes::model::{Tree, Value};

    fn example(orthographic: bool) -> ViewState {
        ViewState {
            yaw: -0.7,
            pitch: 0.35,
            target: [20., -10., 5.],
            span: 240.,
            orthographic,
        }
    }

    #[test]
    fn named_views_crud_keeps_names_and_camera_states_independent() {
        let mut views = NamedViews::default();
        let a = example(true);
        let b = ViewState {
            yaw: 1.2,
            span: 80.,
            ..example(false)
        };
        views.name = "  正面  ".into();
        views.add(a).unwrap();
        assert_eq!(views.entries[0].name, "正面");
        views.name = "斜め透視".into();
        views.add(b).unwrap();
        assert_eq!(views.selected_state(), Some(b));
        views.select(0);
        assert_eq!(views.selected_state(), Some(a));
        views.name = "斜め透視".into();
        assert!(views.rename().is_err());
        assert!(views.add(b).is_err());
        assert_eq!(views.entries.len(), 2);
        views.name = "正面・詳細".into();
        views.rename().unwrap();
        assert_eq!(views.selected_state(), Some(a));
        let updated = ViewState {
            target: [1., 2., 3.],
            ..a
        };
        views.update(updated).unwrap();
        assert_eq!(views.entries[0].name, "正面・詳細");
        assert_eq!(views.entries[1].state, b);
        views.delete().unwrap();
        assert_eq!(views.selected_state(), None);
        assert!(views.update(a).is_err());
        views.select(0);
        assert_eq!(views.selected_state(), Some(b));
        assert_eq!(views.name, "斜め透視");
    }

    #[test]
    fn named_views_reject_invalid_names_states_and_capacity_without_mutation() {
        let mut views = NamedViews::default();
        let a = example(true);
        for name in ["".to_owned(), " \t ".into(), "A\0B".into(), "界".repeat(81)] {
            views.name = name;
            assert!(views.add(a).is_err());
            assert!(views.entries.is_empty());
        }
        views.name = "有効".into();
        views.add(a).unwrap();
        for bad in [
            ViewState {
                span: f64::NAN,
                ..a
            },
            ViewState { span: 0., ..a },
            ViewState {
                target: [f64::INFINITY, 0., 0.],
                ..a
            },
            ViewState {
                yaw: f64::NAN,
                ..a
            },
        ] {
            assert!(views.update(bad).is_err());
            assert_eq!(views.selected_state(), Some(a));
            views.name = "未登録".into();
            assert!(views.add(bad).is_err());
        }
        for i in 1..MAX_VIEWS {
            views.name = format!("ビュー{i}");
            views.add(a).unwrap();
        }
        views.name = "上限超過".into();
        assert!(views.add(a).is_err());
        assert_eq!(views.entries.len(), MAX_VIEWS);
    }

    #[test]
    fn named_views_recall_restores_existing_camera_in_both_projections() {
        let mut view = Viewport::default();
        let samples = [[20., -10., 5.], [60., 25., 37.], [-35., 18., -12.]];
        let a = example(true);
        let b = ViewState {
            yaw: 1.4,
            pitch: -0.6,
            target: [-25., 16., 40.],
            span: 95.,
            ..example(false)
        };
        let rects = [
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 600.)),
            egui::Rect::from_min_size(egui::pos2(10., 20.), egui::vec2(300., 700.)),
        ];
        let mut expected = Vec::new();
        for (name, state) in [("平行", a), ("透視", b)] {
            view.restore_named_view(state);
            let snapshot = view.named_view_state();
            view.named_views.name = name.into();
            view.named_views.add(snapshot).unwrap();
            expected.push(rects.map(|rect| samples.map(|point| view.camera(rect).project(point))));
        }
        assert_ne!(expected[0], expected[1]);
        for index in [0, 1, 0, 1] {
            view.set_view("top");
            view.span = 500.;
            view.target = [0.; 3];
            view.orthographic = index != 0;
            view.auto_rotate = true;
            view.first_fit = true;
            view.fit_requested = true;
            view.named_views.select(index);
            let saved = view.named_views.selected_state().unwrap();
            view.restore_named_view(saved);
            assert_eq!(view.named_view_state(), [a, b][index]);
            assert!(!view.auto_rotate && !view.first_fit && !view.fit_requested);
            for (i, rect) in rects.into_iter().enumerate() {
                let camera = view.camera(rect);
                assert_eq!(camera.perspective, index == 1);
                assert_eq!(
                    samples.map(|point| camera.project(point)),
                    expected[index][i]
                );
            }
        }
    }

    #[test]
    fn named_views_recall_survives_render_and_first_scene_adoption() {
        let mut view = Viewport::default();
        let state = example(false);
        view.restore_named_view(state);
        view.named_views.name = "初期ビュー".into();
        view.named_views.add(state).unwrap();
        view.set_view("front");
        view.first_fit = true;
        view.fit_requested = true;
        view.restore_named_view(view.named_views.selected_state().unwrap());
        let ctx = egui::Context::default();
        let items = [PreviewItem {
            node_id: 1,
            tree: Tree::single(Value::Point([1000., 2000., 3000.])),
            selected: false,
        }];
        for scene in [&[][..], &items[..]] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800., 600.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        view.show(ui, scene);
                    });
                },
            );
            assert_eq!(view.named_view_state(), state);
        }
        assert!(view.projected.is_some());
        assert!(view.scene.bounds.is_some());
        // The existing successful document replacement creates a new Viewport.
        let next_document = Viewport::default();
        assert!(next_document.named_views.entries.is_empty());
        assert_eq!(next_document.named_views.selected_state(), None);
    }
}
