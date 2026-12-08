//! Validated named camera views stored beside (not inside) the .morph project.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::viewport::{
    MAX_CAMERA_SPAN, MAX_COORDINATE, MIN_CAMERA_SPAN, PERSPECTIVE_DISTANCE_SPANS,
};

const STORE_SCHEMA_VERSION: u32 = 1;
const MAX_NAMED_VIEWS: usize = 32;
const MAX_NAMED_VIEW_FILE_BYTES: usize = 128 * 1024;
const MAX_NAME_CHARS: usize = 64;
const MAX_NAME_BYTES: usize = 256;
const MAX_TARGET_COORDINATE: f64 = MAX_COORDINATE * 16.0;
const MAX_POSITION_COORDINATE: f64 =
    MAX_TARGET_COORDINATE + MAX_CAMERA_SPAN * PERSPECTIVE_DISTANCE_SPANS;
const MAX_YAW_MAGNITUDE: f64 = 1.0e9;
const POSITION_TOLERANCE_FACTOR: f64 = 1.0e-9;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraProjection {
    Orthographic,
    Perspective,
}

/// Complete viewport camera snapshot. zoom is the visible model-space span,
/// not a device-dependent percentage. yaw/pitch preserve orientation at very
/// large world coordinates where position - target may lose low bits.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraState {
    pub position: [f64; 3],
    pub target: [f64; 3],
    pub projection: CameraProjection,
    pub zoom: f64,
    pub yaw: f64,
    pub pitch: f64,
}

impl CameraState {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.position.iter().any(|v| !v.is_finite() || v.abs() > MAX_POSITION_COORDINATE)
            || self.target.iter().any(|v| !v.is_finite() || v.abs() > MAX_TARGET_COORDINATE)
        {
            return Err("カメラ位置または注視点が許容範囲外です。".into());
        }
        if !self.zoom.is_finite()
            || !(MIN_CAMERA_SPAN..=MAX_CAMERA_SPAN).contains(&self.zoom)
        {
            return Err("カメラのズーム範囲が正しくありません。".into());
        }
        if !self.yaw.is_finite()
            || self.yaw.abs() > MAX_YAW_MAGNITUDE
            || !self.pitch.is_finite()
            || self.pitch.abs() > std::f64::consts::FRAC_PI_2 + 1.0e-12
        {
            return Err("カメラの向きが正しくありません。".into());
        }

        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let eye = [cp * cy, cp * sy, sp];
        let distance = self.zoom * PERSPECTIVE_DISTANCE_SPANS;
        let tolerance = (self.zoom * POSITION_TOLERANCE_FACTOR).max(1.0e-12);
        for axis in 0..3 {
            let expected = self.target[axis] + eye[axis] * distance;
            if !expected.is_finite() || (expected - self.position[axis]).abs() > tolerance {
                return Err("カメラ位置と注視点・ズーム・向きが一致しません。".into());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamedView {
    pub name: String,
    pub camera: CameraState,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamedViews {
    schema_version: u32,
    views: Vec<NamedView>,
}

impl Default for NamedViews {
    fn default() -> Self {
        Self {
            schema_version: STORE_SCHEMA_VERSION,
            views: Vec::new(),
        }
    }
}

impl NamedViews {
    pub fn views(&self) -> &[NamedView] {
        &self.views
    }

    pub fn is_empty(&self) -> bool {
        self.views.is_empty()
    }

    pub fn find(&self, name: &str) -> Option<&NamedView> {
        let key = normalized_name(name).ok()?;
        self.views
            .iter()
            .find(|view| normalized_name(&view.name).as_deref() == Ok(key.as_str()))
    }

    /// Register a new view or replace an existing case-insensitive name.
    pub fn upsert(&mut self, name: &str, camera: CameraState) -> Result<String, String> {
        self.validate()?;
        let canonical = canonical_name(name)?;
        camera.validate()?;
        let key = canonical.to_lowercase();
        if let Some(existing) = self
            .views
            .iter_mut()
            .find(|view| view.name.to_lowercase() == key)
        {
            existing.name = canonical.clone();
            existing.camera = camera;
        } else {
            if self.views.len() >= MAX_NAMED_VIEWS {
                return Err(format!("名前付きビューは {MAX_NAMED_VIEWS} 件まで登録できます。"));
            }
            self.views.push(NamedView {
                name: canonical.clone(),
                camera,
            });
        }
        self.validate()?;
        Ok(canonical)
    }

    /// Delete by case-insensitive name. Returns false if no such view exists.
    pub fn remove(&mut self, name: &str) -> bool {
        let Ok(key) = normalized_name(name) else {
            return false;
        };
        let before = self.views.len();
        self.views
            .retain(|view| view.name.to_lowercase() != key);
        self.views.len() != before
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != STORE_SCHEMA_VERSION {
            return Err(format!(
                "名前付きビューの保存形式 v{} は、このアプリでは読み込めません。",
                self.schema_version
            ));
        }
        if self.views.len() > MAX_NAMED_VIEWS {
            return Err(format!("名前付きビューは {MAX_NAMED_VIEWS} 件を超えています。"));
        }
        let mut names = BTreeSet::new();
        for view in &self.views {
            let canonical = canonical_name(&view.name)?;
            if canonical != view.name {
                return Err("名前付きビュー名の前後に空白があります。".into());
            }
            if !names.insert(canonical.to_lowercase()) {
                return Err("名前付きビュー名が重複しています。".into());
            }
            view.camera.validate()?;
        }
        Ok(())
    }

    /// Missing sidecars are normal for older projects. Malformed sidecars are
    /// reported and never silently replaced with an empty store.
    pub fn load_for_project(project_path: &Path) -> Result<Self, String> {
        let path = sidecar_path(project_path)?;
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => return Err(format!("名前付きビューを開けません: {error}")),
        };
        if !file
            .metadata()
            .map_err(|error| format!("名前付きビューを確認できません: {error}"))?
            .is_file()
        {
            return Err("名前付きビューの保存先が通常のファイルではありません。".into());
        }
        let mut bytes = Vec::new();
        file.take((MAX_NAMED_VIEW_FILE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|error| format!("名前付きビューを読み込めません: {error}"))?;
        if bytes.len() > MAX_NAMED_VIEW_FILE_BYTES {
            return Err("名前付きビューのファイルが大きすぎます。".into());
        }
        let views: Self = serde_json::from_slice(&bytes)
            .map_err(|error| format!("名前付きビューの形式が正しくありません: {error}"))?;
        views.validate()?;
        Ok(views)
    }

    pub fn load_for_optional_project(path: Option<&Path>) -> (Self, Option<String>) {
        match path {
            Some(path) => match Self::load_for_project(path) {
                Ok(views) => (views, None),
                Err(error) => (Self::default(), Some(error)),
            },
            None => (Self::default(), None),
        }
    }

    /// Save atomically to <project filename>.views.json. The .morph bytes and
    /// schema are never modified by named-view registration or deletion.
    pub fn save_for_project(&self, project_path: &Path) -> Result<(), String> {
        self.validate()?;
        let path = sidecar_path(project_path)?;
        if self.views.is_empty() && !path.exists() {
            return Ok(());
        }
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("名前付きビューの保存フォルダーを作れません: {error}"))?;
        let mut bytes = serde_json::to_vec_pretty(self)
            .map_err(|error| format!("名前付きビューを変換できません: {error}"))?;
        bytes.push(b'\n');
        if bytes.len() > MAX_NAMED_VIEW_FILE_BYTES {
            return Err("名前付きビューの保存データが大きすぎます。".into());
        }
        nodes::persistence::save_bytes_atomic(&path, &bytes)
    }
}

fn canonical_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    let chars = name.chars().count();
    if name.is_empty()
        || chars > MAX_NAME_CHARS
        || name.len() > MAX_NAME_BYTES
        || name.chars().any(char::is_control)
    {
        return Err(format!(
            "ビュー名は空欄・制御文字なし、{MAX_NAME_CHARS} 文字以内で入力してください。"
        ));
    }
    Ok(name.to_owned())
}

fn normalized_name(name: &str) -> Result<String, String> {
    Ok(canonical_name(name)?.to_lowercase())
}

fn sidecar_path(project_path: &Path) -> Result<PathBuf, String> {
    let file_name = project_path
        .file_name()
        .ok_or_else(|| "作品のファイル名がありません。".to_string())?;
    let parent = project_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut sidecar_name = file_name.to_os_string();
    sidecar_name.push(".views.json");
    Ok(parent.join(sidecar_name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Graph;
    use crate::persistence::{self, Project};
    use crate::viewport::Viewport;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "nodes-named-views-{}-{nonce}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn registration_updates_case_insensitively_and_deletion_is_safe() {
        let camera = Viewport::default().camera_state();
        let mut views = NamedViews::default();
        assert_eq!(views.upsert("Front", camera).unwrap(), "Front");
        assert_eq!(views.upsert("front", camera).unwrap(), "front");
        assert_eq!(views.views().len(), 1);
        assert_eq!(views.find("FRONT").unwrap().name, "front");
        assert!(views.remove("Front"));
        assert!(views.is_empty());
        assert!(!views.remove("Front"));
    }

    #[test]
    fn invalid_names_and_inconsistent_camera_states_are_rejected() {
        let mut views = NamedViews::default();
        let camera = Viewport::default().camera_state();
        for name in ["", "   ", "bad\nname", "x".repeat(MAX_NAME_CHARS + 1).as_str()] {
            assert!(views.upsert(name, camera).is_err());
        }
        let mut invalid = camera;
        invalid.position[0] += 1.0;
        assert!(views.upsert("invalid", invalid).is_err());
        assert!(views.is_empty());
    }

    #[test]
    fn sidecar_round_trip_does_not_change_legacy_morph_bytes() {
        let scratch = Scratch::new();
        let project_path = scratch.0.join("legacy.morph");
        let project = Project::new("legacy", Graph::default());
        persistence::save(&project_path, &project).unwrap();
        let original = fs::read(&project_path).unwrap();

        let mut views = NamedViews::default();
        views
            .upsert("正面", Viewport::default().camera_state())
            .unwrap();
        views.save_for_project(&project_path).unwrap();

        assert_eq!(fs::read(&project_path).unwrap(), original);
        assert_eq!(persistence::load(&project_path).unwrap().name, "legacy");
        let loaded = NamedViews::load_for_project(&project_path).unwrap();
        assert_eq!(loaded, views);
        assert!(sidecar_path(&project_path)
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .ends_with(".morph.views.json"));
    }

    #[test]
    fn missing_sidecar_is_empty_and_corrupt_sidecar_is_not_discarded() {
        let scratch = Scratch::new();
        let project_path = scratch.0.join("project.morph");
        assert!(NamedViews::load_for_project(&project_path)
            .unwrap()
            .is_empty());
        let sidecar = sidecar_path(&project_path).unwrap();
        fs::write(&sidecar, b"{ malformed").unwrap();
        let before = fs::read(&sidecar).unwrap();
        assert!(NamedViews::load_for_project(&project_path).is_err());
        assert_eq!(fs::read(&sidecar).unwrap(), before);
    }

    #[test]
    fn registration_limit_is_enforced() {
        let camera = Viewport::default().camera_state();
        let mut views = NamedViews::default();
        for index in 0..MAX_NAMED_VIEWS {
            views.upsert(&format!("view-{index}"), camera).unwrap();
        }
        assert!(views.upsert("overflow", camera).is_err());
        assert_eq!(views.views().len(), MAX_NAMED_VIEWS);
    }
}
