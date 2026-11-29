//! Read-only local data exchange using existing numeric/point Data Trees.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//! No file writes, network access or new dependencies.
use crate::engine::cancelled;
use crate::model::{DataType, MAX_ITEMS, Node, NodeKind as K, NodeSpec, Tree, Value, i, n};
use image::{DynamicImage, ImageDecoder, RgbaImage, codecs::png::PngDecoder};
use serde_json::Value as Json;
use std::fs::File;
use std::io::{Cursor, Read};
use std::path::Path;

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_PIXELS: u64 = 4_194_304;

pub fn is_kind(kind: K) -> bool {
    matches!(
        kind,
        K::DataCsvRead | K::DataJsonRead | K::DataXyzRead | K::DataPngChannel | K::DataPngHeight
    )
}

macro_rules! spec {
    ($label:literal, $desc:literal, $keywords:literal, $out:expr, [$($input:expr),* $(,)?]) => {{
        static SPEC: NodeSpec = NodeSpec {
            label: $label,
            category: "データ",
            description: $desc,
            keywords: $keywords,
            inputs: &[$($input),*],
            output: $out,
        };
        Some(&SPEC)
    }};
}

pub fn spec(kind: K) -> Option<&'static NodeSpec> {
    match kind {
        K::DataCsvRead => spec!(
            "CSV 数値読み込み",
            "ローカル CSV の数値を行ごとの枝にします。欠損や非数値はエラー。",
            "csv file read numeric table import 表 数値 ファイル",
            DataType::Number,
            [i("header", "先頭行を除く", 0., 0., 1.)]
        ),
        K::DataJsonRead => spec!(
            "JSON 数値読み込み",
            "JSON の数値配列または数値行列を枝にします。null はエラー。",
            "json file read numeric array import 数値 配列 ファイル",
            DataType::Number,
            []
        ),
        K::DataXyzRead => spec!(
            "XYZ 点群読み込み",
            "空白区切りの X Y Z 座標を点として読み込みます。",
            "xyz points point cloud file import 点群",
            DataType::Point,
            []
        ),
        K::DataPngChannel => spec!(
            "PNG 色・輝度読み込み",
            "PNG を間引き、各行を枝にします。0=輝度、1=R、2=G、3=B、4=A、5=二値。",
            "image png pixel grayscale threshold color channel sampler 画像 色 輝度 二値",
            DataType::Number,
            [
                i("stride", "間引き間隔", 8., 1., 4096.),
                i("channel", "チャンネル", 0., 0., 5.),
                n("threshold", "二値しきい値", 0.5, 0., 1., 0.01)
            ]
        ),
        K::DataPngHeight => spec!(
            "PNG 高さ点群",
            "画像の輝度を高さに変換し、行ごとの点を作ります。Y は上から下へ増加。",
            "image png heightmap point cloud luminance 画像 高さ 点群",
            DataType::Point,
            [
                i("stride", "間引き間隔", 8., 1., 4096.),
                n("pixel_size", "画素の間隔 mm", 1., 0.000001, 100000., 0.1),
                n("height", "最大高さ mm", 10., -1000000., 1000000., 0.1)
            ]
        ),
        _ => None,
    }
}

/// Bounded regular-file reads. Paths are local, as in the existing mesh importer.
fn read_bytes(path: &str, extension: &str, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, String> {
    cancelled(stop)?;
    let path = Path::new(path);
    if !path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case(extension))
    {
        return Err(format!(".{extension} ファイルのパスを指定してください。"));
    }
    let meta = std::fs::metadata(path).map_err(|_| "ファイルが見つかりません。")?;
    if !meta.is_file() || meta.len() > MAX_BYTES as u64 {
        return Err("通常のファイルを指定してください（上限 8 MiB）。".into());
    }
    let file = File::open(path).map_err(|_| "ファイルを開けません。")?;
    let opened = file.metadata().map_err(|_| "ファイル情報を取得できません。")?;
    if !opened.is_file() || opened.len() > MAX_BYTES as u64 {
        return Err("通常のファイルを指定してください（上限 8 MiB）。".into());
    }
    let mut reader = file.take(MAX_BYTES as u64 + 1);
    let mut bytes = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        cancelled(stop)?;
        let count = reader.read(&mut buf).map_err(|_| "ファイルを読めません。")?;
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&buf[..count]);
        if bytes.len() > MAX_BYTES {
            return Err("ファイルが 8 MiB を超えています。".into());
        }
    }
    Ok(bytes)
}

fn decode_text(bytes: &[u8]) -> Result<String, String> {
    if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let little = bytes[0] == 0xff;
        let data = &bytes[2..];
        if !data.len().is_multiple_of(2) {
            return Err("UTF-16 の末尾が欠けています。".into());
        }
        let words: Vec<u16> = data
            .chunks_exact(2)
            .map(|b| {
                if little {
                    u16::from_le_bytes([b[0], b[1]])
                } else {
                    u16::from_be_bytes([b[0], b[1]])
                }
            })
            .collect();
        return String::from_utf16(&words).map_err(|_| "UTF-16 が不正です。".into());
    }
    let data = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    std::str::from_utf8(data)
        .map(str::to_owned)
        .map_err(|_| "UTF-8 または BOM 付き UTF-16 で保存してください。".into())
}

fn number(field: &str) -> Result<Value, String> {
    field
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .map(Value::Number)
        .ok_or_else(|| "欠損または不正な数値です。".into())
}

fn add_row(tree: &mut Tree, total: &mut usize, row: Vec<Value>) -> Result<(), String> {
    if tree.branches.len() >= MAX_ITEMS || row.len() > MAX_ITEMS.saturating_sub(*total) {
        return Err("データツリーの上限を超えています。".into());
    }
    *total += row.len();
    tree.branches.insert(vec![tree.branches.len() as u32], row);
    Ok(())
}

/// Numeric CSV: one physical line per record, optional quoted numeric fields.
/// Multiline fields, nonnumeric values and missing cells are rejected.
fn csv(text: &str, skip_header: bool, stop: &dyn Fn() -> bool) -> Result<Tree, String> {
    let mut tree = Tree::default();
    let mut total = 0;
    for (index, line) in text.lines().enumerate() {
        cancelled(stop)?;
        if (skip_header && index == 0) || line.trim().is_empty() {
            continue;
        }
        let mut row = Vec::new();
        for (col, field) in line.split(',').enumerate() {
            cancelled(stop)?;
            if row.len() >= MAX_ITEMS.saturating_sub(total) {
                return Err("CSV の要素数が上限を超えています。".into());
            }
            let field = field.trim();
            let inner = field
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(field);
            row.push(number(inner).map_err(|e| {
                format!("CSV {} 行 {} 列: {e}", index + 1, col + 1)
            })?);
        }
        add_row(&mut tree, &mut total, row)?;
    }
    Ok(tree)
}

fn json_row(values: &[Json], limit: usize, stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    if values.len() > limit {
        return Err("JSON の要素数が上限を超えています。".into());
    }
    values
        .iter()
        .map(|value| {
            cancelled(stop)?;
            value
                .as_f64()
                .filter(|v| v.is_finite())
                .map(Value::Number)
                .ok_or_else(|| "JSON に数値以外または null があります。".into())
        })
        .collect()
}

fn json(text: &str, stop: &dyn Fn() -> bool) -> Result<Tree, String> {
    cancelled(stop)?;
    let value: Json = serde_json::from_str(text).map_err(|e| format!("JSON: {e}"))?;
    let values = value.as_array().ok_or("JSON の最上位は配列にしてください。")?;
    let mut tree = Tree::default();
    let mut total = 0;
    if values.first().is_some_and(Json::is_array) {
        for row in values {
            cancelled(stop)?;
            let row = row.as_array().ok_or("JSON の行と数値を混在させないでください。")?;
            let numbers = json_row(row, MAX_ITEMS - total, stop)?;
            add_row(&mut tree, &mut total, numbers)?;
        }
    } else {
        let numbers = json_row(values, MAX_ITEMS, stop)?;
        add_row(&mut tree, &mut total, numbers)?;
    }
    Ok(tree)
}

fn decode_png(bytes: &[u8], stop: &dyn Fn() -> bool) -> Result<RgbaImage, String> {
    cancelled(stop)?;
    let decoder = PngDecoder::new(Cursor::new(bytes)).map_err(|e| format!("PNG: {e}"))?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err("PNG の画素数が 4,194,304 を超えています。".into());
    }
    let decoded = DynamicImage::from_decoder(decoder).map_err(|e| format!("PNG: {e}"))?;
    cancelled(stop)?;
    Ok(decoded.into_rgba8())
}

fn luminance(pixel: [u8; 4]) -> f64 {
    (0.2126 * f64::from(pixel[0]) + 0.7152 * f64::from(pixel[1])
        + 0.0722 * f64::from(pixel[2]))
        / 255.
}

#[derive(Clone, Copy)]
enum Pixels {
    Channel { channel: usize, threshold: f64 },
    Height { pixel_size: f64, height: f64 },
}

fn sample(image: &RgbaImage, stride: usize, mode: Pixels, stop: &dyn Fn() -> bool) -> Result<Tree, String> {
    if stride == 0 {
        return Err("間引き間隔は1以上です。".into());
    }
    let width = image.width() as usize;
    let height = image.height() as usize;
    if width.div_ceil(stride).saturating_mul(height.div_ceil(stride)) > MAX_ITEMS {
        return Err("画像サンプルが上限を超えています。間引き間隔を増やしてください。".into());
    }
    let mut tree = Tree::default();
    let mut total = 0;
    for y in (0..height).step_by(stride) {
        cancelled(stop)?;
        let mut row = Vec::new();
        for x in (0..width).step_by(stride) {
            cancelled(stop)?;
            let pixel = image.get_pixel(x as u32, y as u32).0;
            let luma = luminance(pixel);
            let value = match mode {
                Pixels::Height { pixel_size, height } => {
                    let p = [x as f64 * pixel_size, y as f64 * pixel_size, luma * height];
                    if !crate::engine::finite_point(p) {
                        return Err("高さ点群の座標が範囲外です。".into());
                    }
                    Value::Point(p)
                }
                Pixels::Channel { channel, threshold } => Value::Number(match channel {
                    0 => luma,
                    1..=4 => f64::from(pixel[channel - 1]) / 255.,
                    5 => if luma >= threshold { 1. } else { 0. },
                    _ => return Err("チャンネルが不正です。".into()),
                }),
            };
            row.push(value);
        }
        add_row(&mut tree, &mut total, row)?;
    }
    Ok(tree)
}

fn setting(inputs: &[Tree], index: usize) -> Result<f64, String> {
    inputs
        .get(index)
        .and_then(|t| t.branches.values().flatten().next())
        .ok_or_else(|| "設定値がありません。".to_string())?
        .number()
}

/// Whole-node adapter. The engine validates input ranges and output budgets.
pub fn run(node: &Node, inputs: &[Tree], stop: &dyn Fn() -> bool) -> Result<Tree, String> {
    match node.kind {
        K::DataCsvRead => {
            let text = decode_text(&read_bytes(&node.script, "csv", stop)?)?;
            csv(&text, setting(inputs, 0)? != 0., stop)
        }
        K::DataJsonRead => {
            let text = decode_text(&read_bytes(&node.script, "json", stop)?)?;
            json(&text, stop)
        }
        K::DataXyzRead => {
            let text = decode_text(&read_bytes(&node.script, "xyz", stop)?)?;
            let points = crate::point_cloud::parse_xyz(text.as_bytes(), stop)?;
            if points.len() > MAX_ITEMS {
                return Err("点群の点数が上限を超えています。".into());
            }
            let mut tree = Tree::default();
            let mut total = 0;
            add_row(&mut tree, &mut total, points.into_iter().map(Value::Point).collect())?;
            Ok(tree)
        }
        K::DataPngChannel | K::DataPngHeight => {
            let image = decode_png(&read_bytes(&node.script, "png", stop)?, stop)?;
            let stride = setting(inputs, 0)? as usize;
            let mode = if node.kind == K::DataPngChannel {
                Pixels::Channel {
                    channel: setting(inputs, 1)? as usize,
                    threshold: setting(inputs, 2)?,
                }
            } else {
                Pixels::Height {
                    pixel_size: setting(inputs, 1)?,
                    height: setting(inputs, 2)?,
                }
            };
            sample(&image, stride, mode, stop)
        }
        _ => Err("データ読み込みノードではありません。".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Graph;

    #[test]
    fn japanese_header_and_numeric_rows() {
        let tree = csv("高さ,幅\r\n1,2\r\n\"3.5\",4\r\n", true, &|| false).unwrap();
        assert_eq!(tree.branches[&vec![0]], vec![Value::Number(1.), Value::Number(2.)]);
        assert_eq!(tree.branches[&vec![1]][0], Value::Number(3.5));
        assert!(csv("1,,2", false, &|| false).is_err());
        assert!(csv("NaN", false, &|| false).is_err());
        assert!(csv("1", false, &|| true).is_err());
    }

    #[test]
    fn utf8_and_utf16_bom_are_strict() {
        let source = "日本語😀,1\n";
        let mut bytes = vec![0xff, 0xfe];
        for c in source.encode_utf16() {
            bytes.extend(c.to_le_bytes());
        }
        assert_eq!(decode_text(&bytes).unwrap(), source);
        let mut big = vec![0xfe, 0xff];
        for c in source.encode_utf16() {
            big.extend(c.to_be_bytes());
        }
        assert_eq!(decode_text(&big).unwrap(), source);
        assert_eq!(decode_text(&[0xef, 0xbb, 0xbf, b'1']).unwrap(), "1");
        assert!(decode_text(&[0xff, 0xfe, 1]).is_err());
        assert!(decode_text(&[0xff]).is_err());
    }

    #[test]
    fn json_preserves_empty_rows_and_rejects_missing() {
        let tree = json("[[1,2],[],[3]]", &|| false).unwrap();
        assert_eq!(tree.branches.len(), 3);
        assert!(tree.branches[&vec![1]].is_empty());
        assert_eq!(tree.item_count(), 3);
        assert!(json("[1,null]", &|| false).is_err());
        assert!(json("[[1],2]", &|| false).is_err());
        assert!(json(&format!("[{}]", "0,".repeat(MAX_ITEMS) + "0"), &|| false).is_err());
    }

    #[test]
    fn pixels_height_channels_mask_and_budget() {
        let image = RgbaImage::from_raw(2, 1, vec![0, 0, 0, 255, 255, 255, 255, 128]).unwrap();
        let tree = sample(&image, 1, Pixels::Height { pixel_size: 2., height: 10. }, &|| false).unwrap();
        assert_eq!(tree.branches[&vec![0]], vec![Value::Point([0., 0., 0.]), Value::Point([2., 0., 10.])]);
        let tree = sample(&image, 1, Pixels::Channel { channel: 4, threshold: 0. }, &|| false).unwrap();
        assert_eq!(tree.branches[&vec![0]][1], Value::Number(128. / 255.));
        let tree = sample(&image, 1, Pixels::Channel { channel: 5, threshold: 0.5 }, &|| false).unwrap();
        assert_eq!(tree.branches[&vec![0]], vec![Value::Number(0.), Value::Number(1.)]);
        let oversized = RgbaImage::new(129, 129);
        assert!(sample(&oversized, 1, Pixels::Channel { channel: 0, threshold: 0. }, &|| false).is_err());
        assert!(sample(&image, 0, Pixels::Channel { channel: 0, threshold: 0. }, &|| false).is_err());
    }

    #[test]
    fn graph_reads_fixture_and_rejects_wrong_extension() {
        let mut graph = Graph::default();
        let id = graph.add(K::DataCsvRead, [0., 0.]).unwrap();
        let node = graph.node_mut(id).unwrap();
        node.script = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/data-exchange/numbers.csv").into();
        node.params.insert("header".into(), 1.);
        let mut evaluator = crate::engine::Evaluator::default();
        let output = evaluator.evaluate(&graph, &|| false);
        assert_eq!(output.outputs[&id].as_ref().unwrap().item_count(), 4);
        graph.node_mut(id).unwrap().script = "invalid.json".into();
        let output = evaluator.evaluate(&graph, &|| false);
        assert!(output.outputs[&id].is_err());
        let roundtrip: Graph = serde_json::from_str(&serde_json::to_string(&graph).unwrap()).unwrap();
        assert_eq!(roundtrip, graph);
    }
}
