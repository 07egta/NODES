//! Dedicated CPU mesh image export. Never consumes the interactive preview's
//! LOD, picking buffers, textures, camera state or GPU compute budget.
use crate::model::Mesh;
use crate::raster::{Frame, Vertex};
use std::io::{self, Write};
use std::path::Path;

const MAX_DIMENSION: usize = 16_384;
const MAX_PIXELS: usize = 134_217_728;
const MAX_TRIANGLES: usize = 2_000_000;
const MIN_TILE: usize = 16;
const MAX_TILE: usize = 512;
// Includes PNG bookkeeping, the existing atomic writer's buffer and stack
// scratch. Caller-owned geometry and process/allocator overhead are excluded.
const OVERHEAD: usize = 256 * 1024;
type Triangle = [Vertex; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Isometric,
    Top,
    Front,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Background {
    Transparent,
    Solid([u8; 3]),
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub width: usize,
    pub height: usize,
    /// Samples per axis: 1, 2 or 4 (1, 4 or 16 subpixels).
    pub samples: usize,
    pub background: Background,
    pub view: View,
    /// Upper bound for exporter-owned payload allocations, not process RSS.
    pub memory_bytes: usize,
    /// Maximum tile side in output pixels; automatically reduced if necessary.
    pub tile_side: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
            samples: 2,
            background: Background::Solid([255; 3]),
            view: View::Isometric,
            memory_bytes: 64 * 1024 * 1024,
            tile_side: 256,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    pub width: usize,
    pub height: usize,
    pub triangles: usize,
    pub tile_side: usize,
    pub tile_count: usize,
    pub estimated_peak_bytes: usize,
}

fn plan(options: Options, triangles: usize) -> Result<Report, String> {
    let Options {
        width,
        height,
        samples,
        memory_bytes,
        tile_side,
        ..
    } = options;
    if !(1..=MAX_DIMENSION).contains(&width)
        || !(1..=MAX_DIMENSION).contains(&height)
        || width.checked_mul(height).is_none_or(|n| n > MAX_PIXELS)
    {
        return Err("Image dimensions exceed the export limit.".into());
    }
    if !matches!(samples, 1 | 2 | 4) || !(MIN_TILE..=MAX_TILE).contains(&tile_side) {
        return Err("Use 1, 2 or 4 samples per axis and a tile side of 16..=512.".into());
    }
    if !(1..=MAX_TRIANGLES).contains(&triangles) {
        return Err("Export requires 1..=2000000 mesh triangles.".into());
    }
    if !(OVERHEAD..=512 * 1024 * 1024).contains(&memory_bytes) {
        return Err("Memory budget must be between 256 KiB and 512 MiB.".into());
    }
    let scene_bytes = triangles
        .checked_mul(std::mem::size_of::<Triangle>())
        .ok_or("Projected scene size overflow.")?;
    let mut side = tile_side;
    loop {
        let tile_width = width.min(side);
        let tile_height = height.min(side);
        // Frame::new has four colour bytes and four depth bytes per subpixel.
        // A single row band stores four bytes per output pixel plus filter bytes.
        let band = (width * 4 + 1) * tile_height;
        let frame = tile_width * tile_height * samples * samples * 8;
        let estimated = scene_bytes
            .checked_add(band)
            .and_then(|n| n.checked_add(frame))
            .and_then(|n| n.checked_add(OVERHEAD))
            .ok_or("Export allocation estimate overflow.")?;
        if estimated <= memory_bytes {
            return Ok(Report {
                width,
                height,
                triangles,
                tile_side: side,
                tile_count: width.div_ceil(side) * height.div_ceil(side),
                estimated_peak_bytes: estimated,
            });
        }
        if side == MIN_TILE {
            return Err("Memory budget cannot hold the projected scene and minimum tile.".into());
        }
        side = (side / 2).max(MIN_TILE);
    }
}

fn check_cancel(cancel: &impl Fn() -> bool) -> io::Result<()> {
    if cancel() {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Image export cancelled",
        ))
    } else {
        Ok(())
    }
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let max = v.iter().map(|x| x.abs()).fold(0.0, f64::max);
    if max == 0.0 || !max.is_finite() {
        return None;
    }
    let v = v.map(|x| x / max);
    let length = dot(v, v).sqrt();
    Some(v.map(|x| x / length))
}

fn normal(p: [[f64; 3]; 3]) -> Option<[f64; 3]> {
    let [a, b, c] = p;
    let u = unit(sub(b, a))?;
    let v = unit(sub(c, a))?;
    unit([
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ])
}

fn basis(view: View) -> [[f64; 3]; 3] {
    let a = 1.0 / 2.0_f64.sqrt();
    let b = 1.0 / 6.0_f64.sqrt();
    let c = 1.0 / 3.0_f64.sqrt();
    match view {
        View::Isometric => [[-a, a, 0.0], [-b, -b, 2.0 * b], [c, c, c]],
        View::Top => [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        View::Front => [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]],
        View::Right => [[0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]],
    }
}

fn points(mesh: &Mesh, indices: [u32; 3]) -> Result<[[f64; 3]; 3], String> {
    let mut result = [[0.0; 3]; 3];
    for (point, index) in result.iter_mut().zip(indices) {
        *point = *mesh
            .vertices
            .get(index as usize)
            .ok_or("Invalid mesh index.")?;
        if !point.iter().all(|x| x.is_finite() && x.abs() <= 1.0e14) {
            return Err("Mesh coordinate is non-finite or outside the supported range.".into());
        }
    }
    Ok(result)
}

fn prepare(
    meshes: &[&Mesh],
    options: Options,
    cancel: &impl Fn() -> bool,
) -> Result<(Report, Vec<Triangle>), String> {
    check_cancel(cancel).map_err(|e| e.to_string())?;
    let count = meshes.iter().try_fold(0usize, |n, mesh| {
        if mesh.triangles.is_empty() || mesh.vertices.is_empty() {
            return Err("Empty mesh in the requested scene.");
        }
        n.checked_add(mesh.triangles.len())
            .ok_or("Triangle count overflow.")
    })?;
    let report = plan(options, count)?;
    let axes = basis(options.view);
    // Rebase before projection to preserve detail in translated models.
    let first = meshes.first().ok_or("No meshes.")?;
    let origin = points(first, first.triangles[0])?[0];
    let project = |p| axes.map(|axis| dot(sub(p, origin), axis));
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for mesh in meshes {
        for indices in &mesh.triangles {
            check_cancel(cancel).map_err(|e| e.to_string())?;
            let p = points(mesh, *indices)?;
            if normal(p).is_none() {
                return Err("Degenerate triangle in the requested scene.".into());
            }
            for q in p.map(project) {
                for i in 0..3 {
                    min[i] = min[i].min(q[i]);
                    max[i] = max[i].max(q[i]);
                }
            }
        }
    }
    let span = sub(max, min);
    let size = span[0].max(span[1]);
    if size <= 0.0 || !size.is_finite() {
        return Err("Scene has no extent in this view.".into());
    }
    let [w, h] = [options.width as f64, options.height as f64];
    let fit = 0.9 * (w / (span[0] / size)).min(h / (span[1] / size));
    let center = std::array::from_fn::<_, 3, _>(|i| min[i] + span[i] * 0.5);
    let depth = if span[2] == 0.0 { 1.0 } else { span[2] };
    let ss = options.samples as f64;
    let mut projected = Vec::new();
    projected
        .try_reserve_exact(count)
        .map_err(|_| "Could not reserve the projected scene.")?;
    for mesh in meshes {
        for indices in &mesh.triangles {
            check_cancel(cancel).map_err(|e| e.to_string())?;
            let p = points(mesh, *indices)?;
            // Neutral, fixed face shading for geometry illustration only.
            // Not a material/lighting renderer and not the viewport's shader.
            let n = normal(p).ok_or("Degenerate triangle.")?;
            let shade = (115.0 + 120.0 * dot(n, axes[2]).abs()) as f32;
            projected.push(p.map(|p| {
                let q = project(p);
                Vertex {
                    x: ((w * 0.5 + (q[0] - center[0]) / size * fit) * ss) as f32,
                    y: ((h * 0.5 - (q[1] - center[1]) / size * fit) * ss) as f32,
                    key: ((q[2] - min[2]) / depth) as f32,
                    rgb: [shade, shade, shade],
                }
            }));
        }
    }
    Ok((report, projected))
}

fn to_linear(x: u8) -> f64 {
    let s = f64::from(x) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(x: f64) -> u8 {
    let s = if x <= 0.0031308 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

struct Resolve {
    samples: usize,
    background: Background,
    linear: [f64; 256],
}

impl Resolve {
    fn pixel(&self, rgba: &[u8], stride: usize, x: usize, y: usize) -> [u8; 4] {
        let s = self.samples;
        if s == 1 {
            let i = (y * stride + x) * 4;
            return if rgba[i + 3] != 0 {
                [rgba[i], rgba[i + 1], rgba[i + 2], 255]
            } else {
                match self.background {
                    Background::Transparent => [0; 4],
                    Background::Solid([r, g, b]) => [r, g, b, 255],
                }
            };
        }
        let mut sum = [0.0; 3];
        let mut covered = 0usize;
        for dy in 0..s {
            for dx in 0..s {
                let i = ((y * s + dy) * stride + x * s + dx) * 4;
                let color = if rgba[i + 3] != 0 {
                    Some([rgba[i], rgba[i + 1], rgba[i + 2]])
                } else {
                    match self.background {
                        Background::Transparent => None,
                        Background::Solid(rgb) => Some(rgb),
                    }
                };
                if let Some(rgb) = color {
                    covered += 1;
                    for (total, channel) in sum.iter_mut().zip(rgb) {
                        *total += self.linear[channel as usize];
                    }
                }
            }
        }
        if covered == 0 {
            return [0; 4];
        }
        let [r, g, b] = sum.map(|v| to_srgb(v / covered as f64));
        let alpha = ((covered * 255 + s * s / 2) / (s * s)) as u8;
        [r, g, b, alpha]
    }
}

fn render_png(
    writer: &mut impl Write,
    projected: &[Triangle],
    options: Options,
    report: Report,
    cancel: &impl Fn() -> bool,
) -> io::Result<()> {
    check_cancel(cancel)?;
    let [width, height] = [options.width, options.height];
    let side = report.tile_side;
    let samples = options.samples;
    let stride = width * 4 + 1;
    let mut band = Vec::new();
    band.try_reserve_exact(stride * height.min(side))
        .map_err(io::Error::other)?;
    band.resize(stride * height.min(side), 0);
    let resolve = Resolve {
        samples,
        background: options.background,
        linear: std::array::from_fn(|i| to_linear(i as u8)),
    };
    let mut png = Png::new(writer, width, height)?;
    for y in (0..height).step_by(side) {
        let th = (height - y).min(side);
        for x in (0..width).step_by(side) {
            check_cancel(cancel)?;
            let tw = (width - x).min(side);
            let sw = tw * samples;
            let sh = th * samples;
            let ox = (x * samples) as f32;
            let oy = (y * samples) as f32;
            let mut frame = Frame::new(sw, sh);
            for (i, triangle) in projected.iter().enumerate() {
                if i % 128 == 0 {
                    check_cancel(cancel)?;
                }
                let [a, b, c] = *triangle;
                if a.x.max(b.x).max(c.x) < ox
                    || a.y.max(b.y).max(c.y) < oy
                    || a.x.min(b.x).min(c.x) > ox + sw as f32
                    || a.y.min(b.y).min(c.y) > oy + sh as f32
                {
                    continue;
                }
                // Every tile uses the same global supersampling grid and
                // triangle order; integer offsets align subpixel centres.
                frame.triangle(triangle.map(|mut v| {
                    v.x -= ox;
                    v.y -= oy;
                    v
                }));
            }
            let rgba = frame.into_rgba();
            for dy in 0..th {
                check_cancel(cancel)?;
                for dx in 0..tw {
                    let offset = dy * stride + 1 + (x + dx) * 4;
                    band[offset..offset + 4].copy_from_slice(&resolve.pixel(&rgba, sw, dx, dy));
                }
            }
        }
        // Filter byte zero stays intact. Every output pixel has been replaced.
        png.rows(&band[..th * stride], cancel)?;
    }
    check_cancel(cancel)?;
    png.finish()?;
    check_cancel(cancel)
}

/// Write a PNG from explicitly tessellated mesh data. No interactive preview
/// cap, implicit tessellation, material effects or GPU work are performed.
/// Cancellation is cooperative; a failed or cancelled export leaves any
/// existing destination unchanged. The destination must have a .png extension.
pub fn save_meshes_png(
    destination: &Path,
    meshes: &[&Mesh],
    options: Options,
    cancel: impl Fn() -> bool,
) -> Result<Report, String> {
    if !destination
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
    {
        return Err("Image destination must use a .png extension.".into());
    }
    let (report, projected) = prepare(meshes, options, &cancel)?;
    crate::persistence::atomic_write(destination, |file| {
        render_png(file, &projected, options, report, &cancel)
    })?;
    Ok(report)
}

// Streaming lossless PNG with stored DEFLATE blocks (RFC 1950/1951).
// No image-sized allocation, encoder worker pool, new crate or compression
// scratch. Files are intentionally larger than compressed PNGs.
const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut bit = 0;
        while bit < 8 {
            c = if c & 1 == 0 {
                c >> 1
            } else {
                0xedb8_8320 ^ (c >> 1)
            };
            bit += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

const CRC: [u32; 256] = crc_table();

fn chunk(w: &mut impl Write, kind: &[u8; 4], parts: &[&[u8]]) -> io::Result<()> {
    let length: usize = parts.iter().map(|p| p.len()).sum();
    w.write_all(&(length as u32).to_be_bytes())?;
    w.write_all(kind)?;
    let mut crc = u32::MAX;
    for bytes in std::iter::once(kind.as_slice()).chain(parts.iter().copied()) {
        for &byte in bytes {
            crc = CRC[((crc ^ u32::from(byte)) & 255) as usize] ^ (crc >> 8);
        }
    }
    for part in parts {
        w.write_all(part)?;
    }
    w.write_all(&(!crc).to_be_bytes())
}

struct Png<W> {
    writer: W,
    a: u32,
    b: u32,
}

impl<W: Write> Png<W> {
    fn new(mut writer: W, width: usize, height: usize) -> io::Result<Self> {
        writer.write_all(b"\x89PNG\r\n\x1a\n")?;
        let mut ihdr = [0u8; 13];
        ihdr[..4].copy_from_slice(&(width as u32).to_be_bytes());
        ihdr[4..8].copy_from_slice(&(height as u32).to_be_bytes());
        ihdr[8] = 8;
        ihdr[9] = 6; // RGBA, straight alpha
        chunk(&mut writer, b"IHDR", &[&ihdr])?;
        chunk(&mut writer, b"sRGB", &[&[0]])?;
        chunk(&mut writer, b"IDAT", &[&[0x78, 0x01]])?;
        Ok(Self { writer, a: 1, b: 0 })
    }

    fn rows(&mut self, rows: &[u8], cancel: &impl Fn() -> bool) -> io::Result<()> {
        for data in rows.chunks(65_535) {
            check_cancel(cancel)?;
            let len = data.len() as u16;
            let [lo, hi] = len.to_le_bytes();
            let [nlo, nhi] = (!len).to_le_bytes();
            // Byte-aligned non-final stored block, LEN and one's complement.
            chunk(&mut self.writer, b"IDAT", &[&[0, lo, hi, nlo, nhi], data])?;
            // Adler-32: bounded batches avoid overflow before the modulus.
            for batch in data.chunks(5552) {
                for &byte in batch {
                    self.a += u32::from(byte);
                    self.b += self.a;
                }
                self.a %= 65_521;
                self.b %= 65_521;
            }
        }
        Ok(())
    }

    fn finish(mut self) -> io::Result<()> {
        let checksum = ((self.b << 16) | self.a).to_be_bytes();
        chunk(
            &mut self.writer,
            b"IDAT",
            &[&[1, 0, 0, 255, 255], &checksum],
        )?;
        chunk(&mut self.writer, b"IEND", &[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn triangle() -> Mesh {
        Mesh {
            vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            triangles: vec![[0, 1, 2]],
        }
    }

    fn settings() -> Options {
        Options {
            width: 80,
            height: 80,
            samples: 2,
            background: Background::Transparent,
            view: View::Front,
            ..Options::default()
        }
    }

    fn render(mesh: &Mesh, options: Options) -> image::RgbaImage {
        let (report, scene) = prepare(&[mesh], options, &|| false).unwrap();
        let mut bytes = Vec::new();
        render_png(&mut bytes, &scene, options, report, &|| false).unwrap();
        image::load_from_memory(&bytes).unwrap().to_rgba8()
    }

    #[test]
    fn dimensions_transparency_and_antialiasing_round_trip() {
        let mesh = triangle();
        let options = settings();
        let image = render(&mesh, options);
        assert_eq!(image.dimensions(), (80, 80));
        assert_eq!(image.get_pixel(0, 0).0, [0; 4]);
        assert!(image.pixels().any(|p| p[3] == 255));
        assert!(image.pixels().any(|p| p[3] > 0 && p[3] < 255));
        // Transparent edges store straight colour, not premultiplied black.
        assert!(image.pixels().filter(|p| p[3] > 0).all(|p| p[0] >= 233));
        let opaque = render(
            &mesh,
            Options {
                background: Background::Solid([255, 0, 0]),
                ..options
            },
        );
        assert_eq!(opaque.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert!(opaque.pixels().all(|p| p[3] == 255));
        let single = render(
            &mesh,
            Options {
                samples: 1,
                ..options
            },
        );
        assert!(single.pixels().all(|p| matches!(p[3], 0 | 255)));
    }

    #[test]
    fn tile_boundaries_match_single_frame_for_aligned_scene() {
        let mesh = triangle();
        let options = settings();
        let whole = render(
            &mesh,
            Options {
                tile_side: 128,
                ..options
            },
        );
        let tiled = render(
            &mesh,
            Options {
                tile_side: 16,
                ..options
            },
        );
        for (a, b) in whole.pixels().zip(tiled.pixels()) {
            assert_eq!(a[3], b[3]);
            assert!(
                a.0[..3]
                    .iter()
                    .zip(&b.0[..3])
                    .all(|(a, b)| a.abs_diff(*b) <= 1)
            );
        }
    }

    #[test]
    fn large_image_plan_bounds_working_memory_without_full_frame() {
        let opts = Options {
            width: 16_384,
            height: 8_192,
            samples: 4,
            memory_bytes: 8 * 1024 * 1024,
            ..Options::default()
        };
        let report = plan(opts, 100).unwrap();
        assert!(report.tile_side < opts.tile_side);
        assert!(report.estimated_peak_bytes <= opts.memory_bytes);
        assert!(report.estimated_peak_bytes < opts.width * opts.height * 4);
        assert!(report.tile_count > 1);
        assert!(
            plan(
                Options {
                    memory_bytes: OVERHEAD,
                    ..opts
                },
                100
            )
            .is_err()
        );
        assert!(
            plan(
                Options {
                    width: usize::MAX,
                    ..opts
                },
                100
            )
            .is_err()
        );
        assert!(plan(Options { samples: 3, ..opts }, 100).is_err());
        assert!(plan(opts, MAX_TRIANGLES + 1).is_err());
    }

    #[test]
    fn cancellation_during_stream_keeps_previous_destination() {
        let directory =
            std::env::temp_dir().join(format!("nodes-image-export-cancel-{}", std::process::id()));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("design.png");
        std::fs::write(&path, b"previous complete output").unwrap();
        let calls = Cell::new(0);
        let result = save_meshes_png(&path, &[&triangle()], settings(), || {
            calls.set(calls.get() + 1);
            calls.get() > 20
        });
        assert!(result.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"previous complete output");
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
        let report = save_meshes_png(&path, &[&triangle()], settings(), || false).unwrap();
        assert_eq!(report.triangles, 1);
        assert_eq!(image::open(&path).unwrap().width(), 80);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn invalid_geometry_fails_before_file_write() {
        let mut mesh = triangle();
        mesh.triangles[0][2] = 100;
        assert!(prepare(&[&mesh], settings(), &|| false).is_err());
        mesh.triangles[0][2] = 2;
        mesh.vertices[2][0] = f64::NAN;
        assert!(prepare(&[&mesh], settings(), &|| false).is_err());
        mesh.vertices[2] = mesh.vertices[0];
        assert!(prepare(&[&mesh], settings(), &|| false).is_err());
    }

    #[test]
    fn translated_scene_preserves_pixels() {
        let mesh = triangle();
        let mut translated = triangle();
        for p in &mut translated.vertices {
            for x in p {
                *x += 1.0e12;
            }
        }
        assert_eq!(render(&mesh, settings()), render(&translated, settings()));
    }
}
