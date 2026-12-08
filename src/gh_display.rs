//! Display-only adapters using existing numeric and curve values.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//! ARGB is an explicit numeric interchange format, not a new shared value type.
use crate::engine::{cancelled, finite_point, num};
use crate::model::{Curve, DataType, MAX_ITEMS, NodeKind as K, NodeSpec, Value, g, i, n};
use crate::visual_color;
use std::sync::Arc;

const COLOR_MAX: f64 = u32::MAX as f64;
const COORD_MAX: f64 = 1e9;
const DEFAULT_BLUE: f64 = 0xff2457c5u32 as f64;
const DEFAULT_WHITE: f64 = 0xfff5f5f5u32 as f64;
const DEFAULT_RED: f64 = 0xffc52d3du32 as f64;

pub fn is_color_output(kind: K) -> bool {
    matches!(
        kind,
        K::DisplayColorSwatch
            | K::DisplayColorRgb
            | K::DisplayColorHsv
            | K::DisplayColorHsl
            | K::DisplayColorGradient
            | K::DisplayColorMix
    )
}

/// Only these explicit numeric ports are eligible for a color picker.
pub fn is_argb_input(kind: K, key: &str) -> bool {
    match kind {
        K::DisplayColorSwatch | K::DisplayColorChannel => key == "argb",
        K::DisplayColorGradient => matches!(key, "start" | "middle" | "end"),
        K::DisplayColorMix => matches!(key, "a" | "b"),
        _ => false,
    }
}

pub fn is_item_kind(kind: K) -> bool {
    is_color_output(kind) || matches!(kind, K::DisplayColorChannel | K::DisplayNumericTag)
}

pub fn is_list_kind(kind: K) -> bool {
    kind == K::DisplayPointIndices
}

macro_rules! spec {
    ($label:literal, $description:literal, $keywords:literal, $out:expr, [$($input:expr),* $(,)?]) => {{
        static SPEC: NodeSpec = NodeSpec {
            label: $label,
            category: "表示",
            description: $description,
            keywords: $keywords,
            inputs: &[$($input),*],
            output: $out,
        };
        Some(&SPEC)
    }};
}

pub fn spec(kind: K) -> Option<&'static NodeSpec> {
    match kind {
        K::DisplayColorSwatch => spec!(
            "色見本（ARGB）",
            "色ピッカーと不透明度で32ビットARGB色を指定します。値を見るパネルに色見本を表示します。出力は数値です。",
            "colour color swatch palette argb 色 色見本",
            DataType::Number,
            [i("argb", "ARGB 色番号", DEFAULT_BLUE, 0., COLOR_MAX)]
        ),
        K::DisplayColorRgb => spec!(
            "RGB 色（整数）",
            "0〜255 の透明度・赤・緑・青から ARGB 色番号を作ります。A=255 は不透明。範囲外や小数はエラーになります。",
            "colour RGB ARGB alpha 赤 緑 青 透明度 色",
            DataType::Number,
            [
                i("alpha", "不透明度 A", 255., 0., 255.),
                i("red", "赤 R", 36., 0., 255.),
                i("green", "緑 G", 87., 0., 255.),
                i("blue", "青 B", 197., 0., 255.)
            ]
        ),
        K::DisplayColorHsv => spec!(
            "HSV 色",
            "0〜1 の不透明度・色相・彩度・明度から ARGB 色番号を作ります。色相0と1は同じ色です。範囲外はエラーになります。",
            "colour HSV hue saturation value alpha 色相 彩度 明度 色",
            DataType::Number,
            [
                n("alpha", "不透明度 A", 1., 0., 1., 0.01),
                n("hue", "色相 H", 0., 0., 1., 0.01),
                n("saturation", "彩度 S", 1., 0., 1., 0.01),
                n("value", "明度 V", 1., 0., 1., 0.01)
            ]
        ),
        K::DisplayColorHsl => spec!(
            "HSL 色",
            "0〜1 の不透明度・色相・彩度・輝度から ARGB 色番号を作ります。色相0と1は同じ色です。範囲外はエラーになります。",
            "colour HSL hue saturation luminance alpha 色相 彩度 輝度 色",
            DataType::Number,
            [
                n("alpha", "不透明度 A", 1., 0., 1., 0.01),
                n("hue", "色相 H", 0., 0., 1., 0.01),
                n("saturation", "彩度 S", 1., 0., 1., 0.01),
                n("luminance", "輝度 L", 0.5, 0., 1., 0.01)
            ]
        ),
        K::DisplayColorGradient => spec!(
            "色グラデーション",
            "数値範囲を3色へ写します。中間色は範囲の中央。逆区間も可。色空間 0=sRGB、1=線形RGB、2=OKLab、3=HSV最短色相、4=HSL最短色相。色番号を出力します。",
            "gradient colour color scalar heatmap curvature ramp グラデーション 色分け 曲率",
            DataType::Number,
            [
                n("lower", "下限", 0., -COORD_MAX, COORD_MAX, 0.01),
                n("upper", "上限", 1., -COORD_MAX, COORD_MAX, 0.01),
                n("parameter", "評価値", 0.5, -COORD_MAX, COORD_MAX, 0.01),
                i("start", "始点色 ARGB", DEFAULT_BLUE, 0., COLOR_MAX),
                i("middle", "中間色 ARGB", DEFAULT_WHITE, 0., COLOR_MAX),
                i("end", "終点色 ARGB", DEFAULT_RED, 0., COLOR_MAX),
                i("space", "色空間", 0., 0., 2.)
            ]
        ),
        K::DisplayColorMix => spec!(
            "色の補間",
            "2色を混ぜます。割合は0〜1。色空間 0=sRGB、1=線形RGB、2=OKLab、3=HSV最短色相、4=HSL最短色相。不透明度はRGBと独立して線形補間します。",
            "colour color mix interpolate linear rgb oklab 補間 混色",
            DataType::Number,
            [
                i("a", "始点色 ARGB", DEFAULT_BLUE, 0., COLOR_MAX),
                i("b", "終点色 ARGB", DEFAULT_RED, 0., COLOR_MAX),
                n("t", "割合", 0.5, 0., 1., 0.01),
                i("space", "色空間", 0., 0., 2.)
            ]
        ),
        K::DisplayColorChannel => spec!(
            "色チャンネル",
            "ARGB 色番号から指定のチャンネルを0〜255で返します。0=A、1=R、2=G、3=B。",
            "colour color split ARGB channel 成分 分解 不透明度 色",
            DataType::Number,
            [
                i("argb", "ARGB 色番号", DEFAULT_BLUE, 0., COLOR_MAX),
                i("channel", "成分", 0., 0., 3.)
            ]
        ),
        K::DisplayNumericTag => spec!(
            "数値タグ（曲線）",
            "点の位置に数値をXY平面の線で描きます。小数桁0〜6。画面固定の文字ではありません。製造用の出力に接続しないでください。",
            "numeric text tag label annotation number 数値 注釈 ラベル 表示",
            DataType::Curve,
            [
                g("point", "位置", DataType::Point),
                n("value", "数値", 0., -COORD_MAX, COORD_MAX, 0.01),
                n("size", "文字の高さ", 2., 0.001, COORD_MAX, 0.1),
                i("decimals", "小数桁", 2., 0., 6.)
            ]
        ),
        K::DisplayPointIndices => spec!(
            "点番号の表示（曲線）",
            "枝ごとに0から点番号を付けてXY平面の線で描きます。高さは枝の先頭の設定を使用。文字ではなく曲線です。",
            "point list index label order display 点 番号 添字 表示",
            DataType::Curve,
            [
                g("points", "点リスト", DataType::Point),
                n("size", "文字の高さ", 2., 0.001, COORD_MAX, 0.1)
            ]
        ),
        _ => None,
    }
}

/// Decode only exact unsigned 32-bit integers. Other numbers are not colors.
pub fn decode_argb(value: f64) -> Result<[u8; 4], String> {
    if !value.is_finite() || !(0.0..=COLOR_MAX).contains(&value) || value.fract() != 0.0 {
        return Err("ARGB 色番号は 0〜4294967295 の整数にしてください。".into());
    }
    Ok((value as u32).to_be_bytes())
}

pub fn encode_argb(channels: [u8; 4]) -> f64 {
    f64::from(u32::from_be_bytes(channels))
}

fn channel(value: f64) -> u8 {
    value.clamp(0.0, 255.0).round() as u8
}

fn unit_channel(value: f64) -> u8 {
    channel(value * 255.0)
}

fn checked_index(value: f64, max: usize) -> Result<usize, String> {
    if !value.is_finite() || !(0.0..=max as f64).contains(&value) || value.fract() != 0.0 {
        return Err(format!("設定は 0〜{max} の整数にしてください。"));
    }
    Ok(value as usize)
}

fn checked_unit(value: f64) -> Result<f64, String> {
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return Err("色の成分・補間割合は 0〜1 にしてください。".into());
    }
    Ok(value)
}

/// Normalize without overflowing on opposite-sign finite extrema.
/// The early comparisons also handle a reversed interval.
fn gradient_parameter(value: f64, lower: f64, upper: f64) -> Result<f64, String> {
    if !value.is_finite() || !lower.is_finite() || !upper.is_finite() {
        return Err("グラデーションには有限の数値を入力してください。".into());
    }
    if lower == upper {
        return Err("グラデーションの上限と下限を異なる値にしてください。".into());
    }
    if (lower < upper && value <= lower) || (lower > upper && value >= lower) {
        return Ok(0.);
    }
    if (lower < upper && value >= upper) || (lower > upper && value <= upper) {
        return Ok(1.);
    }
    let span = upper - lower;
    let t = if span.is_finite() {
        (value - lower) / span
    } else {
        let scale = lower.abs().max(upper.abs());
        (value / scale - lower / scale) / (upper / scale - lower / scale)
    };
    Ok(t.clamp(0., 1.))
}

fn rgb_hue_delta(rgb: [f64; 3]) -> (f64, f64, f64, f64) {
    let max = rgb[0].max(rgb[1]).max(rgb[2]);
    let min = rgb[0].min(rgb[1]).min(rgb[2]);
    let delta = max - min;
    let hue = if delta == 0.0 {
        0.0
    } else if max == rgb[0] {
        ((rgb[1] - rgb[2]) / delta).rem_euclid(6.0) / 6.0
    } else if max == rgb[1] {
        ((rgb[2] - rgb[0]) / delta + 2.0) / 6.0
    } else {
        ((rgb[0] - rgb[1]) / delta + 4.0) / 6.0
    };
    (hue, delta, max, min)
}

fn rgb_to_hsv(rgb: [f64; 3]) -> [f64; 3] {
    let (hue, delta, max, _) = rgb_hue_delta(rgb);
    let saturation = if max == 0.0 { 0.0 } else { delta / max };
    [hue, saturation, max]
}

fn rgb_to_hsl(rgb: [f64; 3]) -> [f64; 3] {
    let (hue, delta, max, min) = rgb_hue_delta(rgb);
    let lightness = (max + min) * 0.5;
    let denominator = 1.0 - (2.0 * lightness - 1.0).abs();
    let saturation = if delta == 0.0 || denominator <= 0.0 {
        0.0
    } else {
        delta / denominator
    };
    [hue, saturation, lightness]
}

/// Interpolate hue on the unit circle. A 180-degree tie takes the negative
/// direction; achromatic endpoints borrow the chromatic endpoint's hue.
fn mix_hue(a: [u8; 4], b: [u8; 4], t: f64, hsl: bool) -> [u8; 4] {
    let rgb = |color: [u8; 4]| {
        [color[1], color[2], color[3]].map(|value| f64::from(value) / 255.0)
    };
    let mut left = if hsl {
        rgb_to_hsl(rgb(a))
    } else {
        rgb_to_hsv(rgb(a))
    };
    let mut right = if hsl {
        rgb_to_hsl(rgb(b))
    } else {
        rgb_to_hsv(rgb(b))
    };
    let left_achromatic = left[1] <= f64::EPSILON;
    let right_achromatic = right[1] <= f64::EPSILON;
    match (left_achromatic, right_achromatic) {
        (true, true) => {
            left[0] = 0.0;
            right[0] = 0.0;
        }
        (true, false) => left[0] = right[0],
        (false, true) => right[0] = left[0],
        (false, false) => {}
    }
    let hue_delta = (right[0] - left[0] + 0.5).rem_euclid(1.0) - 0.5;
    let hue = (left[0] + hue_delta * t).rem_euclid(1.0);
    let lerp = |x: f64, y: f64| x * (1.0 - t) + y * t;
    let saturation = lerp(left[1], right[1]);
    let third = lerp(left[2], right[2]);
    let result = if hsl {
        visual_color::hsl(hue, saturation, third)
    } else {
        visual_color::hsv(hue, saturation, third)
    };
    [
        channel(lerp(f64::from(a[0]), f64::from(b[0]))),
        unit_channel(result[0]),
        unit_channel(result[1]),
        unit_channel(result[2]),
    ]
}

fn mix(a: [u8; 4], b: [u8; 4], t: f64, space: usize) -> [u8; 4] {
    let t = t.clamp(0.0, 1.0);
    // Preserve exact endpoint bytes, including hidden RGB under zero alpha.
    if t == 0.0 {
        return a;
    }
    if t == 1.0 {
        return b;
    }
    if space == 3 {
        return mix_hue(a, b, t, false);
    }
    if space == 4 {
        return mix_hue(a, b, t, true);
    }
    let lerp = |x: f64, y: f64| x * (1.0 - t) + y * t;
    let rgb = |color: [u8; 4]| [color[1], color[2], color[3]].map(|value| f64::from(value) / 255.0);
    let (ar, br) = (rgb(a), rgb(b));
    let result = match space {
        1 => visual_color::mix_linear(ar, br, t),
        2 => visual_color::mix_oklab(ar, br, t),
        _ => std::array::from_fn(|i| lerp(ar[i], br[i])),
    };
    [
        channel(lerp(f64::from(a[0]), f64::from(b[0]))),
        unit_channel(result[0]),
        unit_channel(result[1]),
        unit_channel(result[2]),
    ]
}

fn point(value: &Value) -> Result<[f64; 3], String> {
    match value {
        Value::Point(p) if finite_point(*p) => Ok(*p),
        _ => Err("有限の点を接続してください。".into()),
    }
}

fn label_size(value: f64) -> Result<f64, String> {
    if !value.is_finite() || !(0.001..=COORD_MAX).contains(&value) {
        return Err("文字の高さは 0.001〜1e9 にしてください。".into());
    }
    Ok(value)
}

// Seven-segment strokes in the XY plane. Top, upper right, lower right,
// bottom, lower left, upper left, middle. Digits are original geometry.
const SEGMENTS: [[[f64; 2]; 2]; 7] = [
    [[0., 1.], [0.5, 1.]],
    [[0.5, 1.], [0.5, 0.5]],
    [[0.5, 0.5], [0.5, 0.]],
    [[0., 0.], [0.5, 0.]],
    [[0., 0.5], [0., 0.]],
    [[0., 1.], [0., 0.5]],
    [[0., 0.5], [0.5, 0.5]],
];
const DIGITS: [u8; 10] = [
    0b0111111, 0b0000110, 0b1011011, 0b1001111, 0b1100110, 0b1101101, 0b1111101, 0b0000111,
    0b1111111, 0b1101111,
];

fn label(
    out: &mut Vec<Value>,
    origin: [f64; 3],
    size: f64,
    text: &str,
    stop: &dyn Fn() -> bool,
) -> Result<(), String> {
    let mut offset = 0.;
    for ch in text.bytes() {
        cancelled(stop)?;
        let mut stroke = |segment: [[f64; 2]; 2]| -> Result<(), String> {
            if out.len() >= MAX_ITEMS {
                return Err("点番号・数値タグの線の個数が上限を超えました。".into());
            }
            let points = segment.map(|[x, y]| {
                [
                    origin[0] + (offset + x) * size,
                    origin[1] + y * size,
                    origin[2],
                ]
            });
            if points.iter().any(|p| !finite_point(*p)) || points[0] == points[1] {
                return Err("数値タグの座標が表示可能な範囲を超えました。".into());
            }
            out.push(Value::Curve(Arc::new(Curve {
                points: points.to_vec(),
                closed: false,
                geometry: None,
            })));
            Ok(())
        };
        match ch {
            b'0'..=b'9' => {
                let bits = DIGITS[usize::from(ch - b'0')];
                for (i, segment) in SEGMENTS.iter().enumerate() {
                    if bits & (1 << i) != 0 {
                        stroke(*segment)?;
                    }
                }
            }
            b'-' => stroke(SEGMENTS[6])?,
            b'.' => stroke([[0.1, 0.], [0.2, 0.]])?,
            _ => return Err("数値タグで描けない文字です。".into()),
        }
        offset += if ch == b'.' { 0.35 } else { 0.75 };
    }
    Ok(())
}

pub fn run_item(kind: K, a: &[&Value], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    let argb = |index| decode_argb(num(a, index)?);
    let color = match kind {
        K::DisplayColorSwatch => argb(0)?,
        K::DisplayColorRgb => [
            checked_index(num(a, 0)?, 255)? as u8,
            checked_index(num(a, 1)?, 255)? as u8,
            checked_index(num(a, 2)?, 255)? as u8,
            checked_index(num(a, 3)?, 255)? as u8,
        ],
        K::DisplayColorHsv => {
            let alpha = checked_unit(num(a, 0)?)?;
            let [r, g, b] = visual_color::hsv(
                checked_unit(num(a, 1)?)?,
                checked_unit(num(a, 2)?)?,
                checked_unit(num(a, 3)?)?,
            );
            [
                unit_channel(alpha),
                unit_channel(r),
                unit_channel(g),
                unit_channel(b),
            ]
        }
        K::DisplayColorHsl => {
            let alpha = checked_unit(num(a, 0)?)?;
            let [r, g, b] = visual_color::hsl(
                checked_unit(num(a, 1)?)?,
                checked_unit(num(a, 2)?)?,
                checked_unit(num(a, 3)?)?,
            );
            [
                unit_channel(alpha),
                unit_channel(r),
                unit_channel(g),
                unit_channel(b),
            ]
        }
        K::DisplayColorGradient => {
            let t = gradient_parameter(num(a, 2)?, num(a, 0)?, num(a, 1)?)?;
            let (start, middle, end) = (argb(3)?, argb(4)?, argb(5)?);
            let space = checked_index(num(a, 6)?, 4)?;
            if t <= 0.5 {
                mix(start, middle, t * 2., space)
            } else {
                mix(middle, end, (t - 0.5) * 2., space)
            }
        }
        K::DisplayColorMix => mix(
            argb(0)?,
            argb(1)?,
            checked_unit(num(a, 2)?)?,
            checked_index(num(a, 3)?, 4)?,
        ),
        K::DisplayColorChannel => {
            let c = argb(0)?[checked_index(num(a, 1)?, 3)?];
            return Ok(vec![Value::Number(f64::from(c))]);
        }
        K::DisplayNumericTag => {
            let p = point(a.first().copied().ok_or("位置を接続してください。")?)?;
            let value = num(a, 1)?;
            if value.abs() > COORD_MAX {
                return Err("数値タグは絶対値 1e9 以下にしてください。".into());
            }
            let size = label_size(num(a, 2)?)?;
            let precision = checked_index(num(a, 3)?, 6)?;
            let value = if value == 0. { 0. } else { value };
            let mut out = Vec::new();
            label(&mut out, p, size, &format!("{value:.precision$}"), stop)?;
            return Ok(out);
        }
        _ => return Err("未対応の表示ノードです。".into()),
    };
    Ok(vec![Value::Number(encode_argb(color))])
}

pub fn run_list(
    kind: K,
    lists: &[&[Value]],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    if kind != K::DisplayPointIndices {
        return Err("未対応の表示リストノードです。".into());
    }
    let points = lists.first().ok_or("点リストを接続してください。")?;
    let size = label_size(
        lists
            .get(1)
            .and_then(|values| values.first())
            .ok_or("文字の高さを入力してください。")?
            .number()?,
    )?;
    let mut out = Vec::new();
    for (index, value) in points.iter().enumerate() {
        cancelled(stop)?;
        label(&mut out, point(value)?, size, &index.to_string(), stop)?;
    }
    Ok(out)
}
