//! Compact, offline first-use guidance. Detailed node help lives in `help`.

use crate::{theme, ui_polish};
use eframe::egui::{self, RichText};

pub enum Action {
    Examples,
    Dictionary,
    Shortcuts,
}

/// Returns the requested action and whether the display-scale edit was committed.
pub fn show(ctx: &egui::Context, open: &mut bool, scale: &mut f32) -> (Option<Action>, bool) {
    if !*open {
        return (None, false);
    }
    let mut action = None;
    let mut scale_committed = false;
    let available = ctx.content_rect().size();
    let window = egui::Window::new("NODES の使い方")
        .open(open)
        .collapsible(false)
        .resizable(false)
        .default_width(570.0)
        .max_width((available.x - 64.0).clamp(280.0, 570.0))
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("getting_started_body")
                .max_height((available.y - 110.0).max(180.0))
                .show(ui, |ui| {
                    ui.heading("つなぐ。変える。形になる。");
                    ui.label(theme::small("Rhino なしで使える、オフラインのノード式デザインスタジオ"));
                    ui.add_space(8.0);
                    for (title, body) in [
                        ("1  作品例を開く", "まずは「ねじれの花器」。ノードを選ぶと右下に設定が出ます。"),
                        ("2  数値を変える", "スライダーを動かすか、数値欄をクリックして直接入力します。Enter で入力を終え、Ctrl+Z で変更を戻せます。"),
                        ("3  処理を追加する", "左の検索欄や Tab で「円を作りたい」「点を並べたい」などを検索します。候補を選んで追加してください。"),
                        ("4  線をつなぐ", "右の出力の丸から左の入力の丸へドラッグします。出力→入力の順にクリックしてもつながります。入力の丸を右クリックすると切断できます。"),
                        ("5  保存して、つくる", ".morph でノードと数値を保存します。形状を「出力」ノードにつなぎ、「書き出し」でメッシュを確認して STL・OBJ・3MF（試験的）へ保存できます。"),
                    ] {
                        ui.label(RichText::new(title).strong().color(theme::teal()));
                        ui.label(body);
                        ui.add_space(8.0);
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("作品例を開く").clicked() {
                            action = Some(Action::Examples);
                        }
                        if ui.button("ノード辞典").clicked() {
                            action = Some(Action::Dictionary);
                        }
                        if ui.button("キーボード操作").clicked() {
                            action = Some(Action::Shortcuts);
                        }
                    });
                    ui.add_space(8.0);
                    ui.separator();
                    let mut reduce_motion = theme::reduce_motion(ctx);
                    let error_id = egui::Id::new("reduce_motion_error");
                    if ui.checkbox(&mut reduce_motion, "動きを減らす").changed() {
                        let error = match ui_polish::save_reduce_motion(reduce_motion) {
                            Ok(()) => {
                                theme::set_reduce_motion(ctx, reduce_motion);
                                String::new()
                            }
                            Err(error) => error,
                        };
                        ctx.data_mut(|data| data.insert_temp(error_id, error));
                    }
                    if let Some(error) = ctx
                        .data(|data| data.get_temp::<String>(error_id))
                        .filter(|error| !error.is_empty())
                    {
                        ui.label(RichText::new(error).color(theme::error()));
                    }
                    ui.label(theme::small("UIのアニメーションを抑えます。視点の切替は従来から即時です。"));
                    ui.add_space(8.0);
                    egui::CollapsingHeader::new("配線とポートの型（色以外の手がかり）")
                        .show(ui, |ui| {
                            use nodes::model::DataType;
                            ui.label("接続の型は色だけでなく、ポートの輪郭とツールチップの文字で確認できます。");
                            egui::Grid::new("port_type_legend").show(ui, |ui| {
                                for (kind, english) in [
                                    (DataType::Number, "Number"),
                                    (DataType::Point, "Point"),
                                    (DataType::Curve, "Curve"),
                                    (DataType::Surface, "Surface"),
                                    (DataType::Mesh, "Mesh"),
                                    (DataType::Solid, "Solid"),
                                    (DataType::Brep, "B-rep"),
                                    (DataType::Cage, "Cage"),
                                    (DataType::Geometry, "Geometry"),
                                    (DataType::DisplayGeometry, "Display geometry"),
                                    (DataType::Any, "Any"),
                                    (DataType::Gcode, "G-code"),
                                    (DataType::Plane, "Plane"),
                                    (DataType::Text, "Text"),
                                ] {
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::vec2(26.0, 22.0),
                                        egui::Sense::hover(),
                                    );
                                    crate::melt::port_marker(
                                        ui.painter(),
                                        rect.center(),
                                        7.0,
                                        kind,
                                        theme::card_bg(),
                                        theme::port_color(kind),
                                        1.6,
                                    );
                                    ui.label(format!("{} / {english}", kind.label()));
                                    ui.end_row();
                                }
                            });
                        });
                    ui.label(RichText::new("現在の対応範囲").strong());
                    ui.label("メッシュに加え、精密曲線・NURBS曲面の作成と評価に一部対応しています。STEP は精密曲面を入出力でき、3DM はメッシュと平面 B-rep を書き出せます。曲面の 3DM B-rep と IGES は未対応です。");
                    ui.label("Grasshopper互換は開発中です。GHX は CLI での検査・限定変換に対応しています。GH バイナリと外部Grasshopperプラグインの実行には対応していません。");
                    ui.label(theme::small("書き出し前の検査は、自己交差・最小肉厚・実機での造形成功を保証するものではありません。"));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label("表示サイズ");
                        let response =
                            ui.add(egui::Slider::new(scale, ui_polish::UI_SCALE_RANGE).step_by(0.05));
                        // Zooming mid-drag moves the rail under the stationary pointer.
                        // Commit on release; keyboard and typed edits still apply immediately.
                        scale_committed =
                            response.drag_stopped() || (response.changed() && !response.dragged());
                        if scale_committed {
                            ctx.set_zoom_factor(*scale);
                        }
                    });
                    ui.label(theme::small(concat!("NODES ", env!("CARGO_PKG_VERSION"))));
                });
        });
    if crate::ui_polish::escape_closes(ctx, window.as_ref().map(|w| &w.response)) {
        *open = false;
    }
    if action.is_some() {
        *open = false;
    }
    (action, scale_committed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{
        Event, FullOutput, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2,
    };

    struct Settings {
        ctx: egui::Context,
        open: bool,
        scale: f32,
        physical_size: egui::Vec2,
    }

    impl Settings {
        fn new() -> Self {
            let ctx = egui::Context::default();
            theme::configure(&ctx, theme::Mode::Melt);
            Self {
                ctx,
                open: true,
                scale: 1.,
                physical_size: vec2(1200., 1150.),
            }
        }
        fn frame(&mut self, events: Vec<Event>) -> (FullOutput, bool) {
            let mut committed = false;
            let output = self.ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        Pos2::ZERO,
                        self.physical_size / self.ctx.pixels_per_point(),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    committed = show(ctx, &mut self.open, &mut self.scale).1;
                },
            );
            (output, committed)
        }
        fn pointer(&mut self, physical_pos: Pos2) -> bool {
            let global = physical_pos.to_vec2() / self.ctx.pixels_per_point();
            self.frame(vec![Event::PointerMoved(global.to_pos2())]).1
        }
        fn button(&mut self, physical_pos: Pos2, pressed: bool) -> bool {
            let global = physical_pos.to_vec2() / self.ctx.pixels_per_point();
            self.frame(vec![Event::PointerButton {
                pos: global.to_pos2(),
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }])
            .1
        }
        fn ready(&mut self) -> FullOutput {
            for _ in 0..5 {
                self.frame(vec![]);
            }
            let frame = self.frame(vec![]).0;
            if text_pos(&frame, "表示サイズ").is_some() {
                return frame;
            }
            self.pointer((self.physical_size * 0.5).to_pos2());
            self.frame(vec![Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0., -1500.),
                modifiers: Modifiers::NONE,
            }]);
            for _ in 0..45 {
                self.frame(vec![]);
            }
            self.frame(vec![]).0
        }
    }

    fn find_shape<T>(frame: &FullOutput, f: impl Fn(&Shape) -> Option<T>) -> Option<T> {
        fn visit<T>(shape: &Shape, f: &impl Fn(&Shape) -> Option<T>) -> Option<T> {
            f(shape).or_else(|| match shape {
                Shape::Vec(s) => s.iter().find_map(|item| visit(item, f)),
                _ => None,
            })
        }
        frame.shapes.iter().find_map(|s| visit(&s.shape, &f))
    }

    fn text_pos(frame: &FullOutput, label: &str) -> Option<Pos2> {
        find_shape(frame, |shape| match shape {
            Shape::Text(t) if t.galley.text() == label => Some(t.visual_bounding_rect().center()),
            _ => None,
        })
    }

    fn scale_rail(frame: &FullOutput, width: f32) -> Rect {
        let label = text_pos(frame, "表示サイズ").unwrap();
        find_shape(frame, |shape| match shape {
            Shape::Rect(r)
                if (r.rect.width() - width).abs() < 2.
                    && r.rect.height() <= 8.
                    && (r.rect.center().y - label.y).abs() < 6.
                    && r.rect.center().x > label.x =>
            {
                Some(r.rect)
            }
            _ => None,
        })
        .expect("painted display-scale slider rail")
    }

    #[test]
    fn dragging_display_scale_holds_layout_until_release() {
        let mut fixture = Settings::new();
        let frame = fixture.ready();
        let rail = scale_rail(&frame, fixture.ctx.style().spacing.slider_width);
        let start = rail.left_center() + vec2(rail.width() * 0.30, 0.);
        let end = rail.left_center() + vec2(rail.width() * 0.64, 0.);
        fixture.pointer(start);
        fixture.button(start, true);
        assert!(!fixture.pointer(end), "do not persist during drag");
        let chosen = fixture.scale;
        assert!(
            chosen > 1.05 && chosen < 1.30,
            "the slider should reach an intermediate scale: {chosen}"
        );
        for _ in 0..5 {
            assert!(!fixture.frame(vec![]).1);
        }
        assert_eq!(
            fixture.scale, chosen,
            "stationary pointer changed the selected scale"
        );
        assert_eq!(
            fixture.ctx.zoom_factor(),
            1.,
            "dragging must not move its own rail"
        );
        assert!(
            fixture.button(end, false),
            "button-up commits the chosen display scale once"
        );
        assert!(!fixture.frame(vec![]).1);
        assert_eq!(fixture.ctx.zoom_factor(), chosen);
    }

    #[test]
    fn direct_scale_edit_still_commits_without_a_mouse_drag() {
        let mut fixture = Settings::new();
        let frame = fixture.ready();
        let pos = text_pos(&frame, "1.000")
            .or_else(|| text_pos(&frame, "1.00"))
            .or_else(|| text_pos(&frame, "1.0"))
            .or_else(|| text_pos(&frame, "1"))
            .expect("display-scale numerical readout");
        fixture.pointer(pos);
        fixture.button(pos, true);
        fixture.button(pos, false);
        assert!(fixture.ctx.wants_keyboard_input());
        let (_, paste) = fixture.frame(vec![
            Event::Key {
                key: Key::A,
                physical_key: Some(Key::A),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND | Modifiers::CTRL,
            },
            Event::Paste("1.2".into()),
        ]);
        let (_, committed) = fixture.frame(vec![Event::Key {
            key: Key::Enter,
            physical_key: Some(Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        let (_, next) = fixture.frame(vec![]);
        assert_eq!(fixture.scale, 1.2);
        assert_eq!(fixture.ctx.zoom_factor(), 1.2);
        assert_eq!(
            [paste, committed, next]
                .into_iter()
                .filter(|changed| *changed)
                .count(),
            1,
            "typing a value must persist it once"
        );
    }
}
