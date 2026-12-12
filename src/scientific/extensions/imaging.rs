//! Raster-to-geometry adapters for bounded row-major samples; no inferred depth.
//! SPDX-License-Identifier: MIT OR Apache-2.0
use super::{finite, list, output, scalar, setting};
use crate::engine::{as_curve, as_mesh, cancelled};
use crate::model::{DataType, Mesh, NodeKind as K, NodeSpec, Value, g, i, n};
use std::collections::BTreeMap;

pub(super) fn spec(kind: K) -> Option<&'static NodeSpec> {
    match kind {
        K::ScientificImageLuminance => ext_spec!(
            "sRGB 線形輝度",
            "数値",
            "0〜1 の sRGB 三つ組を線形化し Rec.709 輝度に変換。各画素1数値。",
            "image srgb linear luminance grayscale 画像 色空間",
            Number,
            [g("rgb", "sRGB R,G,B (0〜1)", DataType::Number)]
        ),
        K::ScientificImageContours => ext_spec!(
            "画像マスク輪郭",
            "曲線",
            "行優先の0〜1画素を二値化し、画素の境界と穴を閉じたXY折線にする。行0は下側。対角接触はエラー。",
            "image mask contours vectorization holes 画像 輪郭",
            Curve,
            [
                g("pixels", "画素 (0〜1)", DataType::Number),
                i("width", "幅", 32., 1., 128.),
                i("height", "高さ", 32., 1., 128.),
                n("threshold", "しきい値", 0.5, 0., 1., 0.01),
                n("spacing", "画素幅 (モデル単位)", 1., 0.001, 1e6, 0.1)
            ]
        ),
        K::ScientificImageResample => ext_spec!(
            "画像・双線形リサンプリング",
            "数値",
            "0〜1の行優先標本を画素中心対応・境界クランプで双線形補間。色空間変換は別ノード。縮小時のアンチエイリアスなし。",
            "image bilinear resample raster 画像 リサンプリング",
            Number,
            [
                g("pixels", "標本 (0〜1)", DataType::Number),
                i("width", "元の幅", 32., 1., 128.),
                i("height", "元の高さ", 32., 1., 128.),
                i("out_width", "出力幅", 16., 1., 128.),
                i("out_height", "出力高さ", 16., 1., 128.)
            ]
        ),
        K::ScientificImageHeightMesh => ext_spec!(
            "画像高さ場・閉じたメッシュ",
            "メッシュ",
            "0〜1の行優先標本を高さへ変換。一定底厚の閉じたメッシュ。画像から実物の奥行きを推定しない。",
            "image height field relief mesh stl 画像 高さ場 レリーフ",
            Mesh,
            [
                g("pixels", "高さ標本 (0〜1)", DataType::Number),
                i("width", "幅", 32., 2., 128.),
                i("height", "高さ", 32., 2., 128.),
                n("spacing", "標本間隔 (モデル単位)", 1., 0.001, 1e6, 0.1),
                n("amplitude", "高さ倍率 (モデル単位)", 5., 0., 1e6, 0.1),
                n("base", "底厚 (モデル単位)", 1., 0.001, 1e6, 0.1)
            ]
        ),
        _ => None,
    }
}

fn valid_pixels(pixels: &[f64], w: usize, h: usize) -> Result<(), String> {
    if !(1..=128).contains(&w)
        || !(1..=128).contains(&h)
        || w * h > 4096
        || pixels.len() != w * h
        || pixels.iter().any(|v| !(0. ..=1.).contains(v))
    {
        return Err("画素値・寸法・総画素数（4096まで）が不正です。".into());
    }
    Ok(())
}
fn luminance(rgb: &[f64], stop: &dyn Fn() -> bool) -> Result<Vec<f64>, String> {
    if rgb.is_empty()
        || rgb.len() > 12288
        || !rgb.len().is_multiple_of(3)
        || rgb.iter().any(|v| !(0. ..=1.).contains(v))
    {
        return Err("sRGB は0〜1の三つ組、4096画素までです。".into());
    }
    let linear = |v: f64| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    rgb.as_chunks::<3>()
        .0
        .iter()
        .map(|p| {
            cancelled(stop)?;
            finite(0.2126 * linear(p[0]) + 0.7152 * linear(p[1]) + 0.0722 * linear(p[2]))
        })
        .collect()
}

// Pixel-center mapping with clamped boundaries; a singleton output samples
// the source center. Interpolate the provided numeric channel, not encoded RGB.
fn resample(
    pixels: &[f64],
    width: usize,
    height: usize,
    out_width: usize,
    out_height: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    valid_pixels(pixels, width, height)?;
    if !(1..=128).contains(&out_width)
        || !(1..=128).contains(&out_height)
        || out_width * out_height > 4096
    {
        return Err("リサンプリング出力は4096画素までです。".into());
    }
    let source = |index: usize, input: usize, output: usize| {
        ((index as f64 + 0.5) * input as f64 / output as f64 - 0.5).clamp(0., (input - 1) as f64)
    };
    let lerp = |a: f64, b: f64, t: f64| (1. - t) * a + t * b;
    let mut result = Vec::with_capacity(out_width * out_height);
    for y in 0..out_height {
        cancelled(stop)?;
        let sy = source(y, height, out_height);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(height - 1);
        for x in 0..out_width {
            let sx = source(x, width, out_width);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(width - 1);
            let tx = sx - x0 as f64;
            let ty = sy - y0 as f64;
            let low = lerp(pixels[y0 * width + x0], pixels[y0 * width + x1], tx);
            let high = lerp(pixels[y1 * width + x0], pixels[y1 * width + x1], tx);
            result.push(finite(lerp(low, high, ty))?.clamp(0., 1.));
        }
    }
    Ok(result)
}

type PixelCorner = (usize, usize);
fn contours(
    pixels: &[f64],
    w: usize,
    h: usize,
    threshold: f64,
    spacing: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    valid_pixels(pixels, w, h)?;
    if !(0. ..=1.).contains(&threshold) || !(0.001..=1e6).contains(&spacing) {
        return Err("輪郭のしきい値・画素幅が不正です。".into());
    }
    let on = |x: usize, y: usize| pixels[y * w + x] >= threshold;
    let mut edges = BTreeMap::<PixelCorner, PixelCorner>::new();
    for y in 0..h {
        cancelled(stop)?;
        for x in 0..w {
            if !on(x, y) {
                continue;
            }
            let candidates = [
                (y == 0 || !on(x, y - 1), (x, y), (x + 1, y)),
                (x + 1 == w || !on(x + 1, y), (x + 1, y), (x + 1, y + 1)),
                (y + 1 == h || !on(x, y + 1), (x + 1, y + 1), (x, y + 1)),
                (x == 0 || !on(x - 1, y), (x, y + 1), (x, y)),
            ];
            for (exposed, a, b) in candidates {
                if exposed && edges.insert(a, b).is_some() {
                    return Err("対角接触のため輪郭が分岐します。マスクを修正してください。".into());
                }
            }
        }
    }
    let mut result = Vec::new();
    while let Some((&start, _)) = edges.first_key_value() {
        cancelled(stop)?;
        let mut p = start;
        let mut points = Vec::new();
        loop {
            cancelled(stop)?;
            points.push([p.0 as f64 * spacing, p.1 as f64 * spacing, 0.]);
            p = edges.remove(&p).ok_or("輪郭が閉じていません。")?;
            if p == start {
                break;
            }
            if points.len() >= 4096 {
                return Err("輪郭点数が上限を超えました。".into());
            }
        }
        if points.len() < 4 || result.len() >= 1024 {
            return Err("輪郭の形状・個数が上限外です。".into());
        }
        result.extend(as_curve(points, true)?);
    }
    Ok(result)
}

fn height_mesh(
    pixels: &[f64],
    w: usize,
    h: usize,
    spacing: f64,
    amplitude: f64,
    base: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    valid_pixels(pixels, w, h)?;
    if w < 2
        || h < 2
        || !(0.001..=1e6).contains(&spacing)
        || !(0. ..=1e6).contains(&amplitude)
        || !(0.001..=1e6).contains(&base)
    {
        return Err("高さ場の寸法・間隔・底厚が不正です。".into());
    }
    let count = w * h;
    let mut vertices = Vec::with_capacity(2 * count);
    for (j, &v) in pixels.iter().enumerate() {
        cancelled(stop)?;
        vertices.push([
            (j % w) as f64 * spacing,
            (j / w) as f64 * spacing,
            finite(base + amplitude * v)?,
        ]);
    }
    for j in 0..count {
        vertices.push([(j % w) as f64 * spacing, (j / w) as f64 * spacing, 0.]);
    }
    let offset = count as u32;
    let mut triangles = Vec::new();
    for y in 0..h - 1 {
        cancelled(stop)?;
        for x in 0..w - 1 {
            let a = (y * w + x) as u32;
            let b = a + 1;
            let d = a + w as u32;
            let c = d + 1;
            for [a, b, c] in [[a, b, c], [a, c, d]] {
                triangles.push([a, b, c]);
                triangles.push([a + offset, c + offset, b + offset]);
            }
        }
    }
    let mut rim = Vec::new();
    for x in 0..w - 1 {
        rim.push(x as u32);
    }
    for y in 0..h - 1 {
        rim.push((y * w + w - 1) as u32);
    }
    for x in (1..w).rev() {
        rim.push(((h - 1) * w + x) as u32);
    }
    for y in (1..h).rev() {
        rim.push((y * w) as u32);
    }
    for (j, &a) in rim.iter().enumerate() {
        let b = rim[(j + 1) % rim.len()];
        triangles.push([b, a, a + offset]);
        triangles.push([b, a + offset, b + offset]);
    }
    let mesh = Mesh {
        vertices,
        triangles,
    };
    crate::engine::validate_mesh(&mesh, stop)?;
    Ok(mesh)
}

pub(super) fn run(
    kind: K,
    lists: &[&[Value]],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    let p = list(
        lists,
        0,
        if kind == K::ScientificImageLuminance {
            12288
        } else {
            4096
        },
    )?;
    match kind {
        K::ScientificImageLuminance => output(luminance(&p, stop)?),
        K::ScientificImageResample => output(resample(
            &p,
            setting(lists, 1, 128)?,
            setting(lists, 2, 128)?,
            setting(lists, 3, 128)?,
            setting(lists, 4, 128)?,
            stop,
        )?),
        K::ScientificImageContours => contours(
            &p,
            setting(lists, 1, 128)?,
            setting(lists, 2, 128)?,
            scalar(lists, 3)?,
            scalar(lists, 4)?,
            stop,
        ),
        K::ScientificImageHeightMesh => as_mesh(
            height_mesh(
                &p,
                setting(lists, 1, 128)?,
                setting(lists, 2, 128)?,
                scalar(lists, 3)?,
                scalar(lists, 4)?,
                scalar(lists, 5)?,
                stop,
            )?,
            stop,
        ),
        _ => Err("未知の画像ノードです。".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn area(v: &Value) -> f64 {
        let Value::Curve(c) = v else {
            panic!("expected curve")
        };
        c.points
            .iter()
            .zip(c.points.iter().cycle().skip(1))
            .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
            .sum::<f64>()
            / 2.
    }
    #[test]
    fn synthetic_mask_hole_and_srgb() {
        let out = contours(
            &[1., 1., 1., 1., 0., 1., 1., 1., 1.],
            3,
            3,
            0.5,
            1.,
            &|| false,
        )
        .unwrap();
        assert_eq!(out.len(), 2);
        let mut areas: Vec<_> = out.iter().map(area).collect();
        areas.sort_by(f64::total_cmp);
        assert_eq!(areas, vec![-1., 9.]);
        assert!(contours(&[1., 0., 0., 1.], 2, 2, 0.5, 1., &|| false).is_err());
        let y = luminance(&[1., 0., 0., 0.5, 0.5, 0.5], &|| false).unwrap();
        assert!((y[0] - 0.2126).abs() < 1e-12);
        assert!((y[1] - 0.21404114048223255).abs() < 1e-12);
    }
    #[test]
    fn resampling_uses_pixel_centers_and_clamps_edges() {
        let source = [0., 1., 1., 0.];
        assert_eq!(
            resample(&source, 2, 2, 3, 3, &|| false).unwrap(),
            vec![0., 0.5, 1., 0.5, 0.5, 0.5, 1., 0.5, 0.]
        );
        assert_eq!(resample(&source, 2, 2, 1, 1, &|| false).unwrap(), vec![0.5]);
        assert_eq!(
            resample(&source, 2, 2, 2, 2, &|| false).unwrap(),
            source.to_vec()
        );
        assert_eq!(
            resample(&[0.25], 1, 1, 3, 2, &|| false).unwrap(),
            vec![0.25; 6]
        );
        assert!(resample(&source, 2, 3, 3, 3, &|| false).is_err());
        assert!(resample(&source, 2, 2, 65, 65, &|| false).is_err());
        assert!(resample(&source, 2, 2, 3, 3, &|| true).is_err());
    }

    #[test]
    fn heightfield_is_closed_and_correct() {
        let m = height_mesh(&[0., 1., 0., 1.], 2, 2, 2., 3., 1., &|| false).unwrap();
        assert_eq!(m.vertices.len(), 8);
        assert_eq!(m.triangles.len(), 12);
        assert_eq!(m.vertices[1], [2., 0., 4.]);
        assert!(
            crate::mesh_fabrication::audit(&m, &|| false)
                .unwrap()
                .closed_oriented()
        );
        assert!(
            (crate::mesh_fabrication::signed_volume(&m, &|| false).unwrap() - 10.).abs() < 1e-10
        );
        assert!(height_mesh(&[0., 1., 0., 1.], 2, 2, 2., 3., 1., &|| true).is_err());
    }
}
