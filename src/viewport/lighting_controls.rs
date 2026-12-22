//! The lighting panel owns session-local settings; .morph is unchanged.
use crate::app::ime_input;
use eframe::egui;
use nodes::lighting::{LightMode, LightingSettings, MAX_LIGHTING_JSON_BYTES};

const HDRI_FIELD: &str = "lighting_hdri_reference";
const EXCHANGE_FIELD: &str = "lighting_exchange_json";

#[derive(Default)]
pub(super) struct LightingPanel {
    pub(super) settings: LightingSettings,
    pub(super) revision: u64,
    exchange: String,
    error: Option<String>,
}

const MODES: [LightMode; 6] = [
    LightMode::Camera,
    LightMode::Directional,
    LightMode::Point,
    LightMode::Spot,
    LightMode::Area,
    LightMode::Sun,
];

fn label(mode: LightMode) -> &'static str {
    match mode {
        LightMode::Camera => "標準（カメラ連動）",
        LightMode::Directional => "方向光",
        LightMode::Point => "点光源（簡易）",
        LightMode::Spot => "スポット（簡易）",
        LightMode::Area => "面光源（設定のみ）",
        LightMode::Sun => "太陽方向",
    }
}

fn number(ui: &mut egui::Ui, label: &str, value: &mut f64, min: f64, max: f64, speed: f64) {
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        ui.add(egui::DragValue::new(value).range(min..=max).speed(speed));
    });
}

impl LightingPanel {
    pub(super) fn apply(&mut self, next: LightingSettings) -> Result<(), String> {
        next.validate()?;
        if self.settings != next {
            self.settings = next;
            self.revision = self.revision.wrapping_add(1);
        }
        Ok(())
    }

    pub(super) fn controls(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("照明環境")
            .default_open(false)
            .show(ui, |ui| {
                ui.label("簡易プレビュー・主光源1灯。影、実測照度、物理レンダリングは未対応です。");
                let mut s = self.settings.clone();
                egui::ComboBox::from_id_salt("lighting-mode")
                    .selected_text(label(s.mode))
                    .show_ui(ui, |ui| {
                        for mode in MODES {
                            ui.selectable_value(&mut s.mode, mode, label(mode));
                        }
                    });
                match s.mode {
                    LightMode::Area => {
                        ui.label("面光源は設定のみ。表示は標準照明で代替します。面光源の色・強度・寸法は描画に反映されません。");
                    }
                    LightMode::Point | LightMode::Spot => {
                        ui.label("距離・角度による簡易減衰のみ。遮蔽物による影は計算しません。");
                    }
                    LightMode::Sun => {
                        ui.label("手動の方位・仰角指定。地平線以下では直接光を消します。日時による自動追従はありません。");
                    }
                    _ => {}
                }
                if matches!(
                    s.mode,
                    LightMode::Directional | LightMode::Spot | LightMode::Area | LightMode::Sun
                ) {
                    ui.label(if matches!(s.mode, LightMode::Spot | LightMode::Area) {
                        "光が進む向き（+Y 北、+X 東、+Z 上）"
                    } else {
                        "光源がある向き（+Y 北、+X 東、+Z 上）"
                    });
                    number(ui, "方位 (°)", &mut s.azimuth_deg, 0.0, 360.0, 1.0);
                    number(ui, "仰角 (°)", &mut s.elevation_deg, -90.0, 90.0, 1.0);
                }
                if matches!(s.mode, LightMode::Point | LightMode::Spot | LightMode::Area) {
                    for (axis, value) in ["X (mm)", "Y (mm)", "Z (mm)"]
                        .into_iter()
                        .zip(s.position_mm.iter_mut())
                    {
                        number(ui, axis, value, -1.0e14, 1.0e14, 1.0);
                    }
                }
                if matches!(s.mode, LightMode::Point | LightMode::Spot) {
                    number(ui, "半減距離 (mm)", &mut s.falloff_mm, 1.0e-6, 1.0e14, 1.0);
                }
                if s.mode == LightMode::Spot {
                    number(
                        ui,
                        "内側半角 (°)",
                        &mut s.spot_inner_deg,
                        0.0,
                        s.spot_outer_deg,
                        0.5,
                    );
                    number(
                        ui,
                        "外側半角 (°)",
                        &mut s.spot_outer_deg,
                        s.spot_inner_deg.max(0.1),
                        89.9,
                        0.5,
                    );
                }
                if s.mode == LightMode::Area {
                    number(ui, "幅 (mm)", &mut s.area_width_mm, 1.0e-6, 1.0e14, 1.0);
                    number(ui, "高さ (mm)", &mut s.area_height_mm, 1.0e-6, 1.0e14, 1.0);
                }
                number(ui, "直接光の相対強度", &mut s.intensity, 0.0, 16.0, 0.05);
                ui.horizontal(|ui| {
                    ui.label("光の色 (sRGB)");
                    ui.color_edit_button_srgb(&mut s.color_srgb);
                });
                number(ui, "表示露出 (EV)", &mut s.exposure_ev, -8.0, 8.0, 0.1);
                ui.label("選択・張り出し・ワイヤーの診断色は維持します。");
                ui.separator();
                ui.label("HDRI 環境（設定のみ・読み込み／描画なし）");
                let hdri_id = egui::Id::new(HDRI_FIELD);
                let (_, committed) =
                    ime_input::singleline(ui, hdri_id, &s.hdri_reference, |ui, text, id| {
                        ui.add(
                            egui::TextEdit::singleline(text)
                                .id(id)
                                .hint_text("HDRI 参照名 / パス（任意）")
                                .char_limit(4096),
                        )
                    });
                if let Some(text) = committed {
                    s.hdri_reference = text;
                }
                number(ui, "HDRI 回転 (°)", &mut s.hdri_rotation_deg, 0.0, 360.0, 1.0);
                number(ui, "HDRI 相対強度", &mut s.hdri_intensity, 0.0, 16.0, 0.05);
                if ui.small_button("照明を初期値へ戻す").clicked() {
                    s = LightingSettings::default();
                }
                if s != self.settings {
                    self.error = self.apply(s).err();
                }
                egui::CollapsingHeader::new("照明設定の共有 (JSON)")
                    .default_open(false)
                    .show(ui, |ui| {
                        ui.label("照明はセッション内の設定です。.morph には保存されません。JSON をコピーして別の作品・起動時に貼り付けてください。");
                        let exchange_id = egui::Id::new(EXCHANGE_FIELD);
                        let composing = ime_input::field_guard(ui, exchange_id);
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("現在の設定をコピー").clicked() {
                                match self.settings.to_json() {
                                    Ok(json) => {
                                        ui.ctx().copy_text(json.clone());
                                        self.exchange = json;
                                        self.error = None;
                                    }
                                    Err(err) => self.error = Some(err),
                                }
                            }
                            if ui
                                .add_enabled(!composing, egui::Button::new("貼り付けた設定を適用"))
                                .clicked()
                            {
                                self.error = LightingSettings::from_json(&self.exchange)
                                    .and_then(|next| self.apply(next))
                                    .err();
                            }
                        });
                        let (_, committed) = ime_input::multiline(
                            ui,
                            exchange_id,
                            &self.exchange,
                            false,
                            |ui, text, id| {
                                ui.add(
                                    egui::TextEdit::multiline(text)
                                        .id(id)
                                        .desired_rows(5)
                                        .char_limit(MAX_LIGHTING_JSON_BYTES),
                                )
                            });
                        if let Some(text) = committed {
                            self.exchange = text;
                        }
                    });
                if let Some(error) = &self.error {
                    ui.label(format!("照明設定を適用できません: {error}"));
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_update_is_transactional_and_noop_does_not_change_revision() {
        let mut panel = LightingPanel::default();
        let old = panel.settings.clone();
        assert!(panel.apply(old.clone()).is_ok());
        assert_eq!(panel.revision, 0);
        let invalid = LightingSettings {
            exposure_ev: f64::NAN,
            ..old.clone()
        };
        assert!(panel.apply(invalid).is_err());
        assert_eq!(panel.settings, old);
        assert_eq!(panel.revision, 0);
        let next = LightingSettings {
            mode: LightMode::Sun,
            ..old
        };
        assert!(panel.apply(next).is_ok());
        assert_eq!(panel.revision, 1);
    }

    fn ime(event: egui::ImeEvent) -> egui::Event {
        egui::Event::Ime(event)
    }

    fn key(key: egui::Key, modifiers: egui::Modifiers, repeat: bool) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat,
            modifiers,
        }
    }

    fn pointer(position: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn find_label(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find_label(shape, label)),
            _ => None,
        }
    }

    fn position(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        output
            .shapes
            .iter()
            .rev()
            .find_map(|shape| find_label(&shape.shape, label))
    }

    fn draw(
        ctx: &egui::Context,
        panel: &mut LightingPanel,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200., 1600.),
                )),
                focused: true,
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    panel.controls(ui);
                });
            },
        )
    }

    fn click(ctx: &egui::Context, panel: &mut LightingPanel, label: &str) -> egui::Pos2 {
        let output = draw(ctx, panel, vec![]);
        let spot = position(&output, label).unwrap_or_else(|| panic!("missing label: {label}"));
        let _ = draw(
            ctx,
            panel,
            vec![egui::Event::PointerMoved(spot), pointer(spot, true)],
        );
        let _ = draw(ctx, panel, vec![pointer(spot, false)]);
        spot
    }

    #[test]
    fn ime_preedit_cancel_commit_and_enter_stay_out_of_lighting_exchange() {
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        ctx.style_mut(|style| style.animation_time = 0.);
        let mut panel = LightingPanel::default();
        panel.settings.hdri_reference = "旧HDRI".into();
        panel.exchange = "seed".into();
        let _ = draw(&ctx, &mut panel, vec![]);
        click(&ctx, &mut panel, "照明環境");
        let _ = draw(&ctx, &mut panel, vec![]);
        click(&ctx, &mut panel, "照明設定の共有 (JSON)");
        let output = draw(&ctx, &mut panel, vec![]);
        assert!(position(&output, "旧HDRI").is_some());
        assert!(position(&output, "seed").is_some());

        // HDRI reference: preedit stays in egui's draft, commit applies once,
        // and Escape cancels the composition without changing the setting.
        let hdri_id = egui::Id::new(HDRI_FIELD);
        click(&ctx, &mut panel, "旧HDRI");
        let _ = draw(&ctx, &mut panel, vec![]);
        assert!(ctx.memory(|memory| memory.has_focus(hdri_id)));
        let revision = panel.revision;
        let _ = draw(
            &ctx,
            &mut panel,
            vec![key(egui::Key::A, egui::Modifiers::COMMAND, false)],
        );
        let _ = draw(
            &ctx,
            &mut panel,
            vec![
                ime(egui::ImeEvent::Enabled),
                ime(egui::ImeEvent::Preedit("あたらしい".into())),
            ],
        );
        assert_eq!(panel.settings.hdri_reference, "旧HDRI");
        assert_eq!(panel.revision, revision);
        assert!(ctx.memory(|memory| memory.has_focus(hdri_id)));
        let _ = draw(
            &ctx,
            &mut panel,
            vec![
                ime(egui::ImeEvent::Commit("新HDRI".into())),
                ime(egui::ImeEvent::Disabled),
                key(egui::Key::Enter, egui::Modifiers::NONE, false),
            ],
        );
        assert_eq!(panel.settings.hdri_reference, "新HDRI");
        assert_eq!(panel.revision, revision + 1);
        assert!(ctx.memory(|memory| memory.has_focus(hdri_id)));
        let _ = draw(
            &ctx,
            &mut panel,
            vec![key(egui::Key::A, egui::Modifiers::COMMAND, false)],
        );
        let _ = draw(
            &ctx,
            &mut panel,
            vec![
                ime(egui::ImeEvent::Enabled),
                ime(egui::ImeEvent::Preedit("べつ".into())),
            ],
        );
        assert_eq!(panel.settings.hdri_reference, "新HDRI");
        assert_eq!(panel.revision, revision + 1);
        let _ = draw(
            &ctx,
            &mut panel,
            vec![
                key(egui::Key::Escape, egui::Modifiers::NONE, false),
                ime(egui::ImeEvent::Preedit(String::new())),
                ime(egui::ImeEvent::Disabled),
            ],
        );
        assert_eq!(panel.settings.hdri_reference, "新HDRI");
        assert_eq!(panel.revision, revision + 1);
        assert!(ctx.memory(|memory| memory.has_focus(hdri_id)));
        let _ = draw(&ctx, &mut panel, vec![]);

        // Exchange JSON is a multiline field: preedit must not leak, Enter
        // during IME must not insert a newline, and Apply only uses committed
        // text. Start from a valid compact exchange so applying stale text
        // while composing can only be a harmless no-op.
        let exchange_id = egui::Id::new(EXCHANGE_FIELD);
        let before = panel.settings.clone();
        let committed_before = serde_json::to_string(&before).unwrap();
        panel.exchange = committed_before.clone();
        let _ = draw(&ctx, &mut panel, vec![]);
        ctx.memory_mut(|memory| memory.request_focus(exchange_id));
        let _ = draw(&ctx, &mut panel, vec![]);
        assert!(ctx.memory(|memory| memory.has_focus(exchange_id)));
        let revision = panel.revision;
        let preedit = draw(
            &ctx,
            &mut panel,
            vec![
                ime(egui::ImeEvent::Enabled),
                ime(egui::ImeEvent::Preedit("へんしゅう".into())),
            ],
        );
        assert_eq!(panel.exchange, committed_before);
        assert_eq!(panel.settings, before);
        assert_eq!(panel.revision, revision);
        assert!(panel.error.is_none());
        assert!(ctx.memory(|memory| memory.has_focus(exchange_id)));

        // Clicking Apply during composition may blur and cancel the preedit,
        // but it must never apply the preedit or an invalid intermediate.
        let apply = position(&preedit, "貼り付けた設定を適用").expect("apply button");
        let _ = draw(
            &ctx,
            &mut panel,
            vec![egui::Event::PointerMoved(apply), pointer(apply, true)],
        );
        let _ = draw(&ctx, &mut panel, vec![pointer(apply, false)]);
        assert_eq!(panel.exchange, committed_before);
        assert_eq!(panel.settings, before);
        assert_eq!(panel.revision, revision);
        assert!(panel.error.is_none());
        let _ = draw(&ctx, &mut panel, vec![]);

        // Refocus and verify Escape cancels only the preedit: the committed
        // exchange, settings, revision and text focus all remain.
        ctx.memory_mut(|memory| memory.request_focus(exchange_id));
        let _ = draw(&ctx, &mut panel, vec![]);
        assert!(ctx.memory(|memory| memory.has_focus(exchange_id)));
        let _ = draw(
            &ctx,
            &mut panel,
            vec![
                ime(egui::ImeEvent::Enabled),
                ime(egui::ImeEvent::Preedit("へんしゅう".into())),
            ],
        );
        assert_eq!(panel.exchange, committed_before);
        let _ = draw(
            &ctx,
            &mut panel,
            vec![
                key(egui::Key::Escape, egui::Modifiers::NONE, false),
                ime(egui::ImeEvent::Preedit(String::new())),
                ime(egui::ImeEvent::Disabled),
            ],
        );
        assert_eq!(panel.exchange, committed_before);
        assert_eq!(panel.settings, before);
        assert_eq!(panel.revision, revision);
        assert!(panel.error.is_none());
        assert!(ctx.memory(|memory| memory.has_focus(exchange_id)));
        let _ = draw(&ctx, &mut panel, vec![]);
        assert!(ctx.memory(|memory| memory.has_focus(exchange_id)));

        let mut next = panel.settings.clone();
        next.mode = LightMode::Sun;
        let json = next.to_json().unwrap();
        let _ = draw(
            &ctx,
            &mut panel,
            vec![key(egui::Key::A, egui::Modifiers::COMMAND, false)],
        );
        let _ = draw(
            &ctx,
            &mut panel,
            vec![
                ime(egui::ImeEvent::Enabled),
                ime(egui::ImeEvent::Preedit("せってい".into())),
            ],
        );
        assert_eq!(panel.exchange, committed_before);
        let _ = draw(
            &ctx,
            &mut panel,
            vec![
                ime(egui::ImeEvent::Commit(json.clone())),
                ime(egui::ImeEvent::Disabled),
                key(egui::Key::Enter, egui::Modifiers::NONE, false),
            ],
        );
        // Exact equality with pretty-printed JSON proves that Enter did not
        // append a newline to the multiline buffer. Apply was not clicked yet.
        assert_eq!(panel.exchange, json);
        assert_eq!(panel.settings, before);
        assert_eq!(panel.revision, revision);
        assert!(panel.error.is_none());
        assert!(ctx.memory(|memory| memory.has_focus(exchange_id)));
        let _ = draw(&ctx, &mut panel, vec![]);

        // The explicit Apply button now applies only the committed JSON.
        click(&ctx, &mut panel, "貼り付けた設定を適用");
        let _ = draw(&ctx, &mut panel, vec![]);
        assert_eq!(panel.exchange, json);
        assert_eq!(panel.settings, next);
        assert_eq!(panel.revision, revision + 1);
        assert!(panel.error.is_none());
    }
}
