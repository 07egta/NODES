//! Named camera views. This module stores camera state only; it does not own
//! projection, rendering, input routing, or project-file serialization.

use std::collections::BTreeSet;
use std::f64::consts::FRAC_PI_2;

use eframe::egui;
use serde::{Deserialize, Serialize};

use super::{
    MAX_CAMERA_SPAN, MAX_COORDINATE, MIN_CAMERA_SPAN, PERSPECTIVE_DISTANCE_SPANS, Viewport,
};

const SETTINGS_KEY: &str = "viewport_named_views_v1";
const FORMAT_VERSION: u32 = 1;
const MAX_NAMED_VIEWS: usize = 32;
const MAX_NAME_CHARS: usize = 48;

/// Complete, renderer-independent camera state for one named view.
///
/// span is the existing viewport's world-space zoom span. Camera position is
/// derived from target, yaw, pitch, and the same distance rule used by the
/// viewport camera function; it is not stored twice.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraState {
    pub yaw: f64,
    pub pitch: f64,
    pub target: [f64; 3],
    pub orthographic: bool,
    pub span: f64,
}

impl CameraState {
    fn validate(self) -> Result<(), &'static str> {
        if !self.yaw.is_finite() {
            return Err("カメラの方位角が有限値ではありません。");
        }
        if !self.pitch.is_finite() || self.pitch.abs() > FRAC_PI_2 {
            return Err("カメラの仰角が許容範囲外です。");
        }
        if self
            .target
            .iter()
            .any(|value| !value.is_finite() || value.abs() > MAX_COORDINATE)
        {
            return Err("注視点が座標の許容範囲外です。");
        }
        if !self.span.is_finite()
            || !(MIN_CAMERA_SPAN..=MAX_CAMERA_SPAN).contains(&self.span)
        {
            return Err("ズーム範囲が許容範囲外です。");
        }
        Ok(())
    }

    /// Camera eye position implied by this state and the viewport's existing
    /// perspective-distance convention. Returns None for an invalid state.
    pub fn camera_position(self) -> Option<[f64; 3]> {
        self.validate().ok()?;
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let eye = [cp * cy, cp * sy, sp];
        let distance = self.span * PERSPECTIVE_DISTANCE_SPANS;
        Some(std::array::from_fn(|axis| {
            self.target[axis] + eye[axis] * distance
        }))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NamedView {
    name: String,
    state: CameraState,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredNamedViews {
    version: u32,
    views: Vec<NamedView>,
}

/// In-memory view catalog. Mutations are separate from persistence so a failed
/// settings write never replaces the currently working catalog.
#[derive(Clone, Debug, Default)]
pub(super) struct NamedViews {
    views: Vec<NamedView>,
    load_error: Option<String>,
}

impl NamedViews {
    pub(super) fn load() -> Self {
        let settings = crate::ui_polish::SettingsSnapshot::load();
        let Some(encoded) = settings.get(SETTINGS_KEY) else {
            return Self::default();
        };
        match Self::decode(&encoded) {
            Ok(views) => views,
            Err(error) => Self {
                views: Vec::new(),
                load_error: Some(format!(
                    "保存ビュー設定を読み込めません。既存設定は保護されています: {error}"
                )),
            },
        }
    }

    fn decode(encoded: &str) -> Result<Self, String> {
        let document: StoredNamedViews =
            serde_json::from_str(encoded).map_err(|error| format!("JSON形式: {error}"))?;
        if document.version != FORMAT_VERSION {
            return Err(format!(
                "未対応の保存形式です（version={}）。",
                document.version
            ));
        }
        if document.views.len() > MAX_NAMED_VIEWS {
            return Err(format!("保存できるビューは最大{MAX_NAMED_VIEWS}件です。"));
        }

        let mut names = BTreeSet::new();
        for view in &document.views {
            let key = name_key(&view.name).map_err(str::to_owned)?;
            if !names.insert(key) {
                return Err(format!("ビュー名「{}」が重複しています。", view.name));
            }
            view.state
                .validate()
                .map_err(|error| format!("ビュー「{}」: {error}", view.name))?;
        }
        Ok(Self {
            views: document.views,
            load_error: None,
        })
    }

    fn encode(&self) -> Result<String, String> {
        serde_json::to_string(&StoredNamedViews {
            version: FORMAT_VERSION,
            views: self.views.clone(),
        })
        .map_err(|error| format!("保存ビューをJSON化できません: {error}"))
    }

    pub(super) fn save(&self) -> Result<(), String> {
        if let Some(error) = &self.load_error {
            return Err(format!("設定を保護中のため保存できません: {error}"));
        }
        let encoded = self.encode()?;
        crate::ui_polish::save_setting_line(&format!("{SETTINGS_KEY}={encoded}"))
    }

    pub(super) fn can_edit(&self) -> bool {
        self.load_error.is_none()
    }

    pub(super) fn load_error(&self) -> Option<&str> {
        self.load_error.as_deref()
    }

    pub(super) fn entries(&self) -> impl Iterator<Item = (&str, CameraState)> + '_ {
        self.views
            .iter()
            .map(|view| (view.name.as_str(), view.state))
    }

    pub(super) fn get(&self, name: &str) -> Option<CameraState> {
        let key = name_key(name.trim()).ok()?;
        self.views
            .iter()
            .find(|view| name_key(&view.name).is_ok_and(|candidate| candidate == key))
            .map(|view| view.state)
    }

    pub(super) fn register(
        &mut self,
        name: &str,
        state: CameraState,
    ) -> Result<(String, bool), String> {
        if let Some(error) = &self.load_error {
            return Err(format!("設定を保護中のため変更できません: {error}"));
        }
        state.validate().map_err(str::to_owned)?;
        let name = name.trim();
        let key = name_key(name).map_err(str::to_owned)?;

        if let Some(existing) = self
            .views
            .iter_mut()
            .find(|view| name_key(&view.name).is_ok_and(|candidate| candidate == key))
        {
            existing.state = state;
            return Ok((existing.name.clone(), true));
        }
        if self.views.len() >= MAX_NAMED_VIEWS {
            return Err(format!("保存できるビューは最大{MAX_NAMED_VIEWS}件です。"));
        }
        self.views.push(NamedView {
            name: name.to_owned(),
            state,
        });
        Ok((name.to_owned(), false))
    }

    pub(super) fn remove(&mut self, name: &str) -> Result<String, String> {
        if let Some(error) = &self.load_error {
            return Err(format!("設定を保護中のため変更できません: {error}"));
        }
        let key = name_key(name.trim()).map_err(str::to_owned)?;
        let index = self
            .views
            .iter()
            .position(|view| name_key(&view.name).is_ok_and(|candidate| candidate == key))
            .ok_or_else(|| format!("保存ビュー「{}」が見つかりません。", name.trim()))?;
        Ok(self.views.remove(index).name)
    }
}

fn name_key(name: &str) -> Result<String, &'static str> {
    if name.is_empty() || name.trim() != name {
        return Err("ビュー名を入力してください（前後の空白は除去してください）。");
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err("ビュー名は48文字以内にしてください。");
    }
    if name.chars().any(char::is_control) {
        return Err("ビュー名に制御文字は使用できません。");
    }
    Ok(name.to_lowercase())
}

impl Viewport {
    /// Capture the current camera state without including display or rendering settings.
    pub fn camera_state(&self) -> CameraState {
        CameraState {
            yaw: self.yaw,
            pitch: self.pitch,
            target: self.target,
            orthographic: self.orthographic,
            span: self.span,
        }
    }

    /// Restore a validated camera state through the existing viewport fields.
    /// Invalid input is rejected transactionally and leaves the current view intact.
    pub fn restore_camera_state(&mut self, state: CameraState) -> Result<(), &'static str> {
        state.validate()?;
        self.yaw = state.yaw;
        self.pitch = state.pitch;
        self.target = state.target;
        self.orthographic = state.orthographic;
        self.span = state.span;
        self.auto_rotate = false;
        // A named view can be applied before the first scene is ready. Do not
        // let the first-scene auto-fit overwrite the explicitly restored camera.
        self.first_fit = false;
        self.projected = None;
        Ok(())
    }

    pub(super) fn named_view_controls(&mut self, ui: &mut egui::Ui) {
        let entries: Vec<(String, CameraState)> = self
            .named_views
            .entries()
            .map(|(name, state)| (name.to_owned(), state))
            .collect();
        let selected = self.selected_named_view.clone();
        let mut chosen: Option<(String, CameraState)> = None;

        ui.horizontal_wrapped(|ui| {
            ui.label("保存ビュー");
            egui::ComboBox::from_id_salt("viewport-named-views")
                .selected_text(selected.as_deref().unwrap_or("選択してください"))
                .show_ui(ui, |ui| {
                    if entries.is_empty() {
                        ui.label("登録済みビューはありません");
                    }
                    for (name, state) in &entries {
                        if ui
                            .selectable_label(selected.as_deref() == Some(name.as_str()), name)
                            .clicked()
                        {
                            chosen = Some((name.clone(), *state));
                        }
                    }
                });

            ui.add(
                egui::TextEdit::singleline(&mut self.named_view_name)
                    .desired_width(112.0)
                    .hint_text("ビュー名"),
            );
            let can_edit = self.named_views.can_edit();
            let can_register = can_edit && !self.named_view_name.trim().is_empty();
            if ui
                .add_enabled(can_register, egui::Button::new("登録/更新"))
                .on_hover_text("現在のカメラ位置・注視点・投影方式・ズームを保存します。同名なら更新します")
                .clicked()
            {
                let mut next = self.named_views.clone();
                match next.register(&self.named_view_name, self.camera_state()) {
                    Ok((name, updated)) => match next.save() {
                        Ok(()) => {
                            self.named_views = next;
                            self.selected_named_view = Some(name.clone());
                            self.named_view_status = Some(if updated {
                                format!("「{name}」を更新しました。")
                            } else {
                                format!("「{name}」を登録しました。")
                            });
                        }
                        Err(error) => {
                            self.named_view_status = Some(format!("保存できませんでした: {error}"));
                        }
                    },
                    Err(error) => self.named_view_status = Some(error),
                }
            }

            let can_delete = can_edit
                && selected
                    .as_deref()
                    .is_some_and(|name| self.named_views.get(name).is_some());
            if ui
                .add_enabled(can_delete, egui::Button::new("削除"))
                .on_hover_text("選択中の保存ビューを削除します")
                .clicked()
                && let Some(name) = selected.as_deref()
            {
                let mut next = self.named_views.clone();
                match next.remove(name) {
                    Ok(removed) => match next.save() {
                        Ok(()) => {
                            self.named_views = next;
                            self.selected_named_view = None;
                            self.named_view_status = Some(format!("「{removed}」を削除しました。"));
                        }
                        Err(error) => {
                            self.named_view_status = Some(format!("保存できませんでした: {error}"));
                        }
                    },
                    Err(error) => self.named_view_status = Some(error),
                }
            }
        });

        if let Some((name, state)) = chosen {
            self.selected_named_view = Some(name.clone());
            self.named_view_status = match self.restore_camera_state(state) {
                Ok(()) => Some(format!("「{name}」を呼び出しました。")),
                Err(error) => Some(error.to_owned()),
            };
        }
        if let Some(error) = self.named_views.load_error() {
            ui.colored_label(egui::Color32::RED, error);
        }
        if let Some(status) = &self.named_view_status {
            ui.label(status);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

    fn state(yaw: f64, pitch: f64, target: [f64; 3], orthographic: bool, span: f64) -> CameraState {
        CameraState {
            yaw,
            pitch,
            target,
            orthographic,
            span,
        }
    }

    #[test]
    fn independent_fixture_decodes_and_round_trips() {
        let fixture = include_str!("../../tests/fixtures/named_views-v1.json");
        let decoded = NamedViews::decode(fixture).unwrap();
        assert_eq!(decoded.views.len(), 2);
        assert_eq!(
            decoded.get("正面詳細"),
            Some(state(-FRAC_PI_2, 0.0, [12.0, -4.0, 8.0], true, 120.0))
        );
        let encoded = decoded.encode().unwrap();
        let round_trip = NamedViews::decode(&encoded).unwrap();
        assert_eq!(round_trip.views, decoded.views);
    }

    #[test]
    fn camera_state_round_trips_position_projection_target_and_zoom() {
        let mut source = Viewport::default();
        source.yaw = -FRAC_PI_2;
        source.pitch = 0.0;
        source.target = [10.0, 20.0, 30.0];
        source.orthographic = false;
        source.span = 5.0;
        let saved = source.camera_state();
        let position = saved.camera_position().unwrap();
        assert!(position
            .iter()
            .zip([10.0, 10.0, 30.0])
            .all(|(actual, expected)| (actual - expected).abs() < 1.0e-10));

        let mut restored = Viewport::default();
        restored.auto_rotate = true;
        restored.restore_camera_state(saved).unwrap();
        assert_eq!(restored.camera_state(), saved);
        assert!(!restored.auto_rotate);
        assert!(!restored.first_fit);
        assert!(restored.projected.is_none());
    }

    #[test]
    fn invalid_restore_is_transactional() {
        let mut viewport = Viewport::default();
        viewport.yaw = 0.73;
        viewport.target = [4.0, 5.0, 6.0];
        viewport.span = 73.0;
        let before = viewport.camera_state();

        let mut invalid = before;
        invalid.target[1] = f64::NAN;
        assert!(viewport.restore_camera_state(invalid).is_err());
        assert_eq!(viewport.camera_state(), before);

        invalid = before;
        invalid.pitch = FRAC_PI_2 + 0.001;
        assert!(viewport.restore_camera_state(invalid).is_err());
        assert_eq!(viewport.camera_state(), before);

        invalid = before;
        invalid.span = 0.0;
        assert!(viewport.restore_camera_state(invalid).is_err());
        assert_eq!(viewport.camera_state(), before);
    }

    #[test]
    fn registration_updates_case_insensitively_and_deletion_is_exact() {
        let mut views = NamedViews::default();
        let first = state(-FRAC_PI_2, 0.0, [0.0; 3], true, 140.0);
        let second = state(-FRAC_PI_4, 0.3, [2.0, 3.0, 4.0], false, 80.0);

        assert_eq!(views.register("  Desk  ", first).unwrap(), ("Desk".into(), false));
        assert_eq!(views.register("desk", second).unwrap(), ("Desk".into(), true));
        assert_eq!(views.views.len(), 1);
        assert_eq!(views.get("DESK"), Some(second));
        assert_eq!(views.remove("dEsK").unwrap(), "Desk");
        assert!(views.views.is_empty());
        assert!(views.remove("missing").is_err());
    }

    #[test]
    fn invalid_names_duplicate_fixture_entries_and_future_versions_are_rejected() {
        let mut views = NamedViews::default();
        let valid = state(0.0, 0.0, [0.0; 3], true, 140.0);
        let too_long = "x".repeat(MAX_NAME_CHARS + 1);
        for name in ["", "   ", "two\nlines", too_long.as_str()] {
            assert!(views.register(name, valid).is_err(), "{name:?}");
        }
        let duplicate = r#"{"version":1,"views":[{"name":"Desk","state":{"yaw":0.0,"pitch":0.0,"target":[0.0,0.0,0.0],"orthographic":true,"span":140.0}},{"name":"desk","state":{"yaw":0.0,"pitch":0.0,"target":[0.0,0.0,0.0],"orthographic":true,"span":140.0}}]}"#;
        assert!(NamedViews::decode(duplicate).is_err());
        assert!(NamedViews::decode(r#"{"version":2,"views":[]}"#).is_err());
        assert!(NamedViews::decode(r#"{"version":1,"views":[],"unknown":true}"#).is_err());
    }

    #[test]
    fn view_limit_is_enforced_without_discarding_existing_entries() {
        let mut views = NamedViews::default();
        let valid = state(0.0, 0.0, [0.0; 3], true, 140.0);
        for index in 0..MAX_NAMED_VIEWS {
            views.register(&format!("View {index}"), valid).unwrap();
        }
        assert!(views.register("Overflow", valid).is_err());
        assert_eq!(views.views.len(), MAX_NAMED_VIEWS);
    }

    #[test]
    fn built_in_views_and_saved_views_are_independent() {
        let mut viewport = Viewport::default();
        viewport.target = [12.0, -4.0, 8.0];
        viewport.span = 120.0;
        viewport.orthographic = true;
        viewport.set_view("top");
        let top = viewport.camera_state();

        let mut views = NamedViews::default();
        views.register("top", top).unwrap();
        viewport.set_view("front");
        assert_ne!(viewport.camera_state(), top);
        viewport.restore_camera_state(views.get("TOP").unwrap()).unwrap();
        assert_eq!(viewport.camera_state(), top);
    }

    #[test]
    fn malformed_camera_values_are_rejected_when_loading() {
        let invalid = r#"{"version":1,"views":[{"name":"Bad","state":{"yaw":0.0,"pitch":2.0,"target":[0.0,0.0,0.0],"orthographic":true,"span":140.0}}]}"#;
        assert!(NamedViews::decode(invalid).is_err());
    }
}
