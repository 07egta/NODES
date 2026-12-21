//! Bounded, portable lighting settings for the existing CPU CAD preview.
//! No material, shader, HDRI decoding, ray tracing or physical photometry.
use serde::{Deserialize, Serialize};

pub const MAX_LIGHTING_JSON_BYTES: usize = 32 * 1024;
const MAX_COORDINATE: f64 = 1.0e14;
const MAX_HDRI_REFERENCE_BYTES: usize = 4096;
type V3 = [f64; 3];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LightMode {
    #[default]
    Camera,
    Directional,
    Point,
    Spot,
    Area,
    Sun,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightingSettings {
    pub version: u32,
    pub mode: LightMode,
    /// World ENU: azimuth clockwise from +Y, elevation above XY.
    /// Towards the source for Directional/Sun; emission direction for Spot/Area.
    pub azimuth_deg: f64,
    pub elevation_deg: f64,
    pub position_mm: V3,
    /// Distance at which the approximate point/spot contribution is halved.
    pub falloff_mm: f64,
    /// Half-angles, not full cone angles.
    pub spot_inner_deg: f64,
    pub spot_outer_deg: f64,
    pub area_width_mm: f64,
    pub area_height_mm: f64,
    /// Relative preview multiplier, not lumens, lux or watts.
    pub intensity: f64,
    pub color_srgb: [u8; 3],
    /// Display-only multiplier 2^EV, not calibrated photographic exposure.
    pub exposure_ev: f64,
    /// An opaque reference; never loaded or resolved by this module.
    pub hdri_reference: String,
    pub hdri_rotation_deg: f64,
    pub hdri_intensity: f64,
}

impl Default for LightingSettings {
    fn default() -> Self {
        Self {
            version: 1,
            mode: LightMode::Camera,
            azimuth_deg: 315.0,
            elevation_deg: 45.0,
            position_mm: [100.0, -100.0, 200.0],
            falloff_mm: 250.0,
            spot_inner_deg: 20.0,
            spot_outer_deg: 40.0,
            area_width_mm: 100.0,
            area_height_mm: 100.0,
            intensity: 1.0,
            color_srgb: [255; 3],
            exposure_ev: 0.0,
            hdri_reference: String::new(),
            hdri_rotation_deg: 0.0,
            hdri_intensity: 1.0,
        }
    }
}

fn bounded(name: &str, value: f64, min: f64, max: f64) -> Result<(), String> {
    if value.is_finite() && (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(format!("{name}: {min} ～ {max} の有限値が必要です"))
    }
}

impl LightingSettings {
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err("未対応の照明設定バージョンです".into());
        }
        bounded("方位", self.azimuth_deg, 0.0, 360.0)?;
        bounded("仰角", self.elevation_deg, -90.0, 90.0)?;
        for v in self.position_mm {
            bounded("光源位置", v, -MAX_COORDINATE, MAX_COORDINATE)?;
        }
        bounded("減衰距離", self.falloff_mm, 1.0e-6, MAX_COORDINATE)?;
        bounded("内側半角", self.spot_inner_deg, 0.0, 89.9)?;
        bounded("外側半角", self.spot_outer_deg, 0.1, 89.9)?;
        if self.spot_inner_deg > self.spot_outer_deg {
            return Err("内側半角は外側半角以下にしてください".into());
        }
        bounded("面光源幅", self.area_width_mm, 1.0e-6, MAX_COORDINATE)?;
        bounded("面光源高さ", self.area_height_mm, 1.0e-6, MAX_COORDINATE)?;
        bounded("光の強さ", self.intensity, 0.0, 16.0)?;
        bounded("露出", self.exposure_ev, -8.0, 8.0)?;
        bounded("HDRI 回転", self.hdri_rotation_deg, 0.0, 360.0)?;
        bounded("HDRI 強度", self.hdri_intensity, 0.0, 16.0)?;
        if self.hdri_reference.len() > MAX_HDRI_REFERENCE_BYTES
            || self.hdri_reference.chars().any(char::is_control)
        {
            return Err("HDRI 参照は制御文字のない 4096 バイト以内の文字列にしてください".into());
        }
        Ok(())
    }

    /// Versioned standalone settings, not a change to .morph.
    pub fn to_json(&self) -> Result<String, String> {
        self.validate()?;
        serde_json::to_string_pretty(self).map_err(|err| err.to_string())
    }

    /// No I/O. Reject malformed, oversized or unsupported data before use.
    pub fn from_json(json: &str) -> Result<Self, String> {
        if json.len() > MAX_LIGHTING_JSON_BYTES {
            return Err("照明設定 JSON が 32 KiB を超えています".into());
        }
        let settings: Self = serde_json::from_str(json).map_err(|err| err.to_string())?;
        settings.validate()?;
        Ok(settings)
    }

    /// Use the unmodified legacy branch whenever it gives the requested preview.
    /// The camera light is supplied by the existing viewport.
    pub fn compile(&self, camera_light: V3, eye: V3) -> Result<Option<PreviewLighting>, String> {
        self.validate()?;
        let standard_light =
            self.mode == LightMode::Camera && self.intensity == 1.0 && self.color_srgb == [255; 3];
        let area_fallback = self.mode == LightMode::Area;
        if (standard_light || area_fallback) && self.exposure_ev == 0.0 {
            return Ok(None);
        }
        let eye = unit(eye).ok_or("無効な視線方向です")?;
        let angles = direction(self.azimuth_deg, self.elevation_deg);
        let mut intensity = self.intensity;
        let mut color = self.color_srgb;
        let source = match self.mode {
            LightMode::Camera | LightMode::Area => {
                if area_fallback {
                    // A real area light is not approximated by a point light.
                    intensity = 1.0;
                    color = [255; 3];
                }
                let toward = unit(camera_light).ok_or("無効な標準光方向です")?;
                fixed(toward, eye)
            }
            LightMode::Directional => fixed(angles, eye),
            LightMode::Sun => {
                if self.elevation_deg <= 0.0 {
                    // At or below the horizon: ambient preview only.
                    intensity = 0.0;
                }
                fixed(angles, eye)
            }
            LightMode::Point | LightMode::Spot => Source::Local {
                position: self.position_mm,
                range: self.falloff_mm,
                cone: (self.mode == LightMode::Spot).then(|| Cone {
                    axis: angles,
                    inner: self.spot_inner_deg.to_radians().cos(),
                    outer: self.spot_outer_deg.to_radians().cos(),
                }),
            },
        };
        Ok(Some(PreviewLighting {
            source,
            eye,
            direct_rgb: color.map(|v| f64::from(v) / 255.0 * intensity),
            exposure: self.exposure_ev.exp2(),
        }))
    }
}

/// Compatible with the existing SolarDirection node's ENU convention.
fn direction(azimuth: f64, elevation: f64) -> V3 {
    let (a_sin, a_cos) = azimuth.to_radians().sin_cos();
    let (e_sin, e_cos) = elevation.to_radians().sin_cos();
    [a_sin * e_cos, a_cos * e_cos, e_sin]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(v: V3) -> Option<V3> {
    let length = dot(v, v).sqrt();
    (length.is_finite() && length > 1.0e-20).then(|| v.map(|x| x / length))
}

fn half_vector(toward: V3, eye: V3) -> Option<V3> {
    unit(std::array::from_fn(|i| toward[i] + eye[i]))
}

#[derive(Clone, Copy, Debug)]
struct Cone {
    axis: V3,
    inner: f64,
    outer: f64,
}

#[derive(Clone, Copy, Debug)]
enum Source {
    Fixed {
        toward: V3,
        half: Option<V3>,
    },
    Local {
        position: V3,
        range: f64,
        cone: Option<Cone>,
    },
}

fn fixed(toward: V3, eye: V3) -> Source {
    Source::Fixed {
        toward,
        half: half_vector(toward, eye),
    }
}

/// Immutable, once-per-projection preview state. Neither a shader nor a
/// physically calibrated lighting calculation.
#[derive(Clone, Copy, Debug)]
pub struct PreviewLighting {
    source: Source,
    eye: V3,
    direct_rgb: V3,
    exposure: f64,
}

impl PreviewLighting {
    fn sample(&self, point: V3) -> Option<(V3, Option<V3>, f64)> {
        match self.source {
            Source::Fixed { toward, half } => Some((toward, half, 1.0)),
            Source::Local {
                position,
                range,
                cone,
            } => {
                let delta = std::array::from_fn(|i| position[i] - point[i]);
                let toward = unit(delta)?;
                let scaled = dot(delta, delta).sqrt() / range;
                let mut weight = 1.0 / (1.0 + scaled * scaled);
                if let Some(cone) = cone {
                    let cosine = -dot(toward, cone.axis);
                    let t = if cosine >= cone.inner {
                        1.0
                    } else if cosine <= cone.outer {
                        0.0
                    } else {
                        (cosine - cone.outer) / (cone.inner - cone.outer)
                    };
                    weight *= t * t * (3.0 - 2.0 * t);
                }
                Some((toward, half_vector(toward, self.eye), weight))
            }
        }
    }

    /// Apply the legacy ambient/rim/diffuse/specular terms with relative
    /// colored direct light and EV. The caller keeps selection/overhang colors.
    pub fn brightness(&self, normal: V3, point: V3) -> V3 {
        let facing = dot(normal, self.eye).abs().clamp(0.0, 1.0);
        let ambient = 0.42 + (1.0 - facing) * 0.08;
        let direct = self.sample(point).map_or(0.0, |(toward, half, weight)| {
            let diffuse = dot(normal, toward).max(0.0) * 0.62;
            let specular = half.map_or(0.0, |h| dot(normal, h).max(0.0).powf(28.0) * 0.12);
            (diffuse + specular) * weight
        });
        self.direct_rgb
            .map(|v| (ambient + direct * v).clamp(0.28, 1.15) * self.exposure)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1.0e-10, "{a} != {b}");
    }

    fn prepared(s: &LightingSettings) -> PreviewLighting {
        s.compile([0.0, 0.0, 1.0], [0.0, 0.0, 1.0])
            .unwrap()
            .unwrap()
    }

    fn legacy(s: &LightingSettings) -> bool {
        s.compile([0.0, 0.0, 1.0], [0.0, 0.0, 1.0])
            .unwrap()
            .is_none()
    }

    #[test]
    fn default_and_area_preserve_legacy_and_hdri_is_metadata_only() {
        let mut s = LightingSettings::default();
        assert!(legacy(&s));
        s.hdri_reference = "../studio.exr".into();
        s.hdri_intensity = 5.0;
        assert!(legacy(&s));
        s.mode = LightMode::Area;
        s.intensity = 10.0;
        s.color_srgb = [255, 0, 0];
        assert!(legacy(&s));
    }

    #[test]
    fn enu_and_sun_below_horizon() {
        let east = direction(90.0, 0.0);
        close(east[0], 1.0);
        close(east[1], 0.0);
        close(east[2], 0.0);
        let north = direction(0.0, 0.0);
        close(north[1], 1.0);
        let s = LightingSettings {
            mode: LightMode::Sun,
            elevation_deg: -10.0,
            ..Default::default()
        };
        let b = prepared(&s).brightness([0.0, 0.0, 1.0], [0.0; 3]);
        close(b[0], 0.42);
    }

    #[test]
    fn directional_color_and_exposure_are_reproducible() {
        let mut s = LightingSettings {
            mode: LightMode::Directional,
            elevation_deg: 90.0,
            color_srgb: [255, 0, 0],
            intensity: 0.5,
            ..Default::default()
        };
        let n = [0.0, 0.0, 1.0];
        let b = prepared(&s).brightness(n, [0.0; 3]);
        close(b[0], 0.79);
        close(b[1], 0.42);
        close(b[2], 0.42);
        s.exposure_ev = 1.0;
        let b2 = prepared(&s).brightness(n, [100.0, 0.0, 0.0]);
        close(b2[0], 2.0 * b[0]);
        close(b2[1], 2.0 * b[1]);
        let roundtrip = LightingSettings::from_json(&s.to_json().unwrap()).unwrap();
        assert_eq!(roundtrip, s);
        assert_eq!(prepared(&roundtrip).brightness(n, [0.0; 3]), b2);
    }

    #[test]
    fn local_falloff_cone_and_coincident_point() {
        let mut s = LightingSettings {
            mode: LightMode::Point,
            position_mm: [0.0, 0.0, 10.0],
            falloff_mm: 10.0,
            elevation_deg: -90.0,
            ..Default::default()
        };
        let light = prepared(&s);
        close(light.sample([0.0; 3]).unwrap().2, 0.5);
        assert!(light.sample(s.position_mm).is_none());
        let at_source = light.brightness([0.0, 0.0, 1.0], s.position_mm);
        assert!(at_source.iter().all(|v| v.is_finite()));
        close(at_source[0], 0.42);
        s.mode = LightMode::Spot;
        let light = prepared(&s);
        close(light.sample([0.0; 3]).unwrap().2, 0.5);
        close(light.sample([10.0, 0.0, 10.0]).unwrap().2, 0.0);
        close(light.sample([0.0, 0.0, 20.0]).unwrap().2, 0.0);
    }

    #[test]
    fn validation_rejects_invalid_hidden_fields_and_untrusted_json() {
        let invalid = [
            LightingSettings {
                intensity: f64::NAN,
                ..Default::default()
            },
            LightingSettings {
                exposure_ev: f64::INFINITY,
                ..Default::default()
            },
            LightingSettings {
                falloff_mm: 0.0,
                ..Default::default()
            },
            LightingSettings {
                spot_inner_deg: 60.0,
                ..Default::default()
            },
            LightingSettings {
                area_height_mm: -1.0,
                ..Default::default()
            },
            LightingSettings {
                hdri_reference: "x\ny".into(),
                ..Default::default()
            },
            LightingSettings {
                hdri_reference: "a".repeat(MAX_HDRI_REFERENCE_BYTES + 1),
                ..Default::default()
            },
            LightingSettings {
                version: 2,
                ..Default::default()
            },
        ];
        for settings in invalid {
            assert!(settings.validate().is_err());
            assert!(settings.to_json().is_err());
        }
        assert!(LightingSettings::from_json("{}").is_err());
        assert!(LightingSettings::from_json(&" ".repeat(MAX_LIGHTING_JSON_BYTES + 1)).is_err());
        let json = LightingSettings::default().to_json().unwrap();
        let unknown_version = json.replace("\"version\": 1", "\"version\": 2");
        assert!(LightingSettings::from_json(&unknown_version).is_err());
        let unknown_field = json.replace("\"version\": 1", "\"extra\": 3, \"version\": 1");
        assert!(LightingSettings::from_json(&unknown_field).is_err());
        let invalid_number = json.replace("\"intensity\": 1.0", "\"intensity\": null");
        assert!(LightingSettings::from_json(&invalid_number).is_err());
    }

    #[test]
    fn far_origin_and_hard_spot_boundary_remain_finite() {
        let mut s = LightingSettings {
            mode: LightMode::Spot,
            position_mm: [1.0e14, 1.0e14, 10.0],
            falloff_mm: 10.0,
            elevation_deg: -90.0,
            spot_inner_deg: 30.0,
            spot_outer_deg: 30.0,
            ..Default::default()
        };
        let light = prepared(&s);
        close(light.sample([1.0e14, 1.0e14, 0.0]).unwrap().2, 0.5);
        close(light.sample([1.0e14 - 100.0, 1.0e14, 0.0]).unwrap().2, 0.0);
        s.exposure_ev = 8.0;
        s.intensity = 16.0;
        let b = prepared(&s).brightness([0.0, 0.0, 1.0], [1.0e14, 1.0e14, 0.0]);
        assert!(b.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn all_modes_preserve_exact_settings_across_json() {
        for mode in [
            LightMode::Camera,
            LightMode::Directional,
            LightMode::Point,
            LightMode::Spot,
            LightMode::Area,
            LightMode::Sun,
        ] {
            let s = LightingSettings {
                mode,
                position_mm: [1.234_567_890_123_45, -1.0e14, 1.0e-8],
                hdri_reference: "環境/スタジオ.exr".into(),
                hdri_rotation_deg: 45.123_456_789,
                hdri_intensity: 1.25,
                ..Default::default()
            };
            assert_eq!(
                LightingSettings::from_json(&s.to_json().unwrap()).unwrap(),
                s
            );
        }
    }
}
