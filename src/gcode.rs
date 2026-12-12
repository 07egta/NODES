//! Direct G-code for spiral vase mode (花瓶モード).
//!
//! One closed mesh is sliced with horizontal planes. Each layer requires a single exterior
//! contour (nested boundaries are allowed), resampled at about 1 mm and started at the point nearest to the
//! previous layer's start. The bottom layers are flat and filled with zigzag
//! infill. Above them each layer is one continuous spiral wall: Z rises linearly
//! along the loop and no retraction is used in the body.
//!
//! Status: not verified on any printer. The start and end G-code is a generic
//! example. Bambu Lab machines should use Bambu Studio's own .gcode.3mf export,
//! which is the official path. Check the start and end sequence against the
//! printer manual, and watch the first print.

use crate::model::{Mesh, Tree, Value};
use crate::persistence;
use std::collections::HashMap;
use std::f64::consts::PI;
use std::io::Write;
use std::path::Path;

/// Upper bound on layers, so a tiny layer height cannot produce an unbounded file.
pub const MAX_LAYERS: usize = 3_000;
/// Upper bound on the generated text.
pub const MAX_OUTPUT_BYTES: usize = 64 * 1024 * 1024;
/// Free margin kept on each side of the bed for the purge line and the nozzle.
pub const EDGE_MARGIN_MM: f64 = 10.0;
const SAMPLE_SPACING_MM: f64 = 1.0;
const MIN_RING_POINTS: usize = 8;
const MIN_LOOP_AREA_MM2: f64 = 1.0;
pub(crate) const MAX_VASE_NESTING_CHECKS: usize = 8_000_000;
const PURGE_Y_MM: f64 = 4.0;
const PURGE_LENGTH_MM: f64 = 120.0;
const RETRACT_MM: f64 = 0.8;
const PLA_DENSITY_G_PER_CM3: f64 = 1.24;

/// 機種のプリセット。ベッドの大きさと注意書きを決める。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Preset {
    #[default]
    BambuA1Mini,
    BambuA1,
    FlashForge,
    Marlin,
}

impl Preset {
    pub const ALL: [Preset; 4] = [
        Preset::BambuA1Mini,
        Preset::BambuA1,
        Preset::FlashForge,
        Preset::Marlin,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Preset::BambuA1Mini => "Bambu Lab A1 mini",
            Preset::BambuA1 => "Bambu Lab A1",
            Preset::FlashForge => "FlashForge 汎用（Adventurer / Creator）",
            Preset::Marlin => "Marlin 汎用（ベッドは手入力）",
        }
    }

    /// Build volume in mm. Check against the printer's own specification.
    /// FlashForge and Marlin generic values are examples, not machine limits.
    pub fn bed_mm(self) -> [f64; 3] {
        match self {
            Preset::BambuA1Mini => [180.0, 180.0, 180.0],
            Preset::BambuA1 => [256.0, 256.0, 256.0],
            Preset::FlashForge => [220.0, 220.0, 220.0],
            Preset::Marlin => [220.0, 220.0, 250.0],
        }
    }

    pub fn is_bambu(self) -> bool {
        matches!(self, Preset::BambuA1Mini | Preset::BambuA1)
    }
}

/// 花瓶モードの設定（書き出し前に画面で決める値）。
#[derive(Clone, Debug, PartialEq)]
pub struct GcodeSettings {
    /// 機種（プリセット）
    pub preset: Preset,
    /// ベッドの大きさ X・Y・Z（mm）。プリセットを選ぶと自動で入ります。
    pub bed_mm: [f64; 3],
    /// ノズル温度（℃）
    pub nozzle_c: f64,
    /// ベッド温度（℃）
    pub bed_c: f64,
    /// 層の高さ（mm）。螺旋の1周で上がる高さ。
    pub layer_height_mm: f64,
    /// 線幅（mm）
    pub line_width_mm: f64,
    /// 押し出しの速さ（mm/s）
    pub speed_mm_s: f64,
    /// 移動の速さ（mm/s）
    pub travel_mm_s: f64,
    /// ファン（0〜100 %）。最初の螺旋層から回します。
    pub fan_percent: f64,
    /// 底の塗りつぶし層数（最低1）
    pub bottom_layers: u32,
    /// フィラメントの直径（mm）
    pub filament_mm: f64,
}

impl GcodeSettings {
    pub fn for_preset(preset: Preset) -> Self {
        Self {
            preset,
            bed_mm: preset.bed_mm(),
            nozzle_c: 220.0,
            bed_c: 60.0,
            layer_height_mm: 0.2,
            line_width_mm: 0.42,
            speed_mm_s: 40.0,
            travel_mm_s: 150.0,
            fan_percent: 100.0,
            bottom_layers: 3,
            filament_mm: 1.75,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.bed_mm.iter().all(|v| in_range(*v, 20.0, 500.0)) {
            return Err("ベッドの大きさは 20〜500 mm の範囲で指定してください。".into());
        }
        if self.preset.is_bambu()
            && self
                .bed_mm
                .iter()
                .zip(self.preset.bed_mm())
                .any(|(size, rated)| *size > rated)
        {
            return Err("指定のベッドが機種の公表造形範囲を超えています。".into());
        }
        if !in_range(self.nozzle_c, 150.0, 300.0) {
            return Err("ノズル温度は 150〜300 ℃ の範囲で指定してください。".into());
        }
        // The Japanese A1 guide lists 80 C; use the conservative value
        // for both Bambu presets rather than claiming firmware compatibility.
        let max_bed_c = if self.preset.is_bambu() { 80.0 } else { 120.0 };
        if !in_range(self.bed_c, 0.0, max_bed_c) {
            return Err(format!(
                "ベッド温度は 0〜{max_bed_c:.0} ℃ の範囲で指定してください。"
            ));
        }
        if !in_range(self.layer_height_mm, 0.05, 0.6) {
            return Err("層の高さは 0.05〜0.6 mm の範囲で指定してください。".into());
        }
        if !in_range(self.line_width_mm, 0.2, 1.2) {
            return Err("線幅は 0.2〜1.2 mm の範囲で指定してください。".into());
        }
        if self.layer_height_mm > self.line_width_mm {
            return Err("層の高さは線幅以下にしてください。".into());
        }
        if !in_range(self.speed_mm_s, 5.0, 300.0) {
            return Err("押し出し速度は 5〜300 mm/s の範囲で指定してください。".into());
        }
        if !in_range(self.travel_mm_s, 10.0, 500.0) {
            return Err("移動速度は 10〜500 mm/s の範囲で指定してください。".into());
        }
        if !in_range(self.fan_percent, 0.0, 100.0) {
            return Err("ファンは 0〜100 % の範囲で指定してください。".into());
        }
        if self.bottom_layers > 50 {
            return Err("底の塗りつぶし層数は 50 層までです。".into());
        }
        if !in_range(self.filament_mm, 1.0, 3.5) {
            return Err("フィラメントの直径は 1.0〜3.5 mm の範囲で指定してください。".into());
        }
        Ok(())
    }
}

impl Default for GcodeSettings {
    fn default() -> Self {
        Self::for_preset(Preset::default())
    }
}

fn in_range(value: f64, low: f64, high: f64) -> bool {
    value.is_finite() && (low..=high).contains(&value)
}

/// Estimates from the generated moves. Acceleration, heating waits and pauses
/// are not included.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GcodeReport {
    /// All layers: flat bottom layers plus spiral layers.
    pub layers: usize,
    pub flat_layers: usize,
    pub spiral_layers: usize,
    pub print_seconds: f64,
    /// Filament length, mm.
    pub filament_mm: f64,
    /// Filament mass for PLA at 1.24 g/cm³.
    pub filament_grams: f64,
    pub output_bytes: usize,
    /// Model size after placement, mm.
    pub size_mm: [f64; 3],
}

/// Generate the G-code text and its estimates. Nothing is written to disk.
pub fn generate(trees: &[Tree], settings: &GcodeSettings) -> Result<(String, GcodeReport), String> {
    settings.validate()?;
    let mesh = single_mesh(trees)?;
    let stats = persistence::mesh_stats(trees)?;
    if !stats.is_closed() {
        return Err(
            "閉じた形状ではないため、花瓶モードでは書き出せません。「出力」の形状を確認してください。"
                .into(),
        );
    }
    let (low, high) = bounds(&mesh.vertices)?;
    let size = [high[0] - low[0], high[1] - low[1], high[2] - low[2]];
    let bed = settings.bed_mm;
    let usable_x = bed[0] - 2.0 * EDGE_MARGIN_MM;
    let usable_y = bed[1] - 2.0 * EDGE_MARGIN_MM;
    if size[0] > usable_x || size[1] > usable_y || size[2] > bed[2] {
        return Err(format!(
            "形状（{:.1} × {:.1} × {:.1} mm）がベッドに入りません。使える範囲は X {:.0} × Y {:.0} mm（外周 {:.0} mm を除く）、高さ {:.0} mm です。",
            size[0], size[1], size[2], usable_x, usable_y, EDGE_MARGIN_MM, bed[2]
        ));
    }

    // Centre the footprint on the bed and put the bottom on Z = 0.
    let offset = [
        bed[0] / 2.0 - (low[0] + high[0]) / 2.0,
        bed[1] / 2.0 - (low[1] + high[1]) / 2.0,
        -low[2],
    ];
    let verts: Vec<[f64; 3]> = mesh
        .vertices
        .iter()
        .map(|p| [p[0] + offset[0], p[1] + offset[1], p[2] + offset[2]])
        .collect();

    let h = settings.layer_height_mm;
    let layer_count = planned_layers(size[2], h)?;
    let flat = (settings.bottom_layers.max(1) as usize).min(layer_count);
    let filament_area = PI * (settings.filament_mm / 2.0).powi(2);
    let fan_value = (settings.fan_percent * 2.55).round();

    let mut writer = Writer::new(settings, filament_area);
    write_start(&mut writer, settings)?;

    let mut prev_start: Option<[f64; 2]> = None;
    let mut nesting_budget = MAX_VASE_NESTING_CHECKS;
    let mut fan_started = false;
    for k in 0..layer_count {
        let plane = (k as f64 + 0.5) * h;
        let loops: Vec<Vec<[f64; 2]>> = slice_plane(&verts, &mesh.triangles, plane)
            .into_iter()
            .filter(|l| signed_area(l.as_slice()).abs() >= MIN_LOOP_AREA_MM2)
            .collect();
        let Some(outer) = vase_outer(&loops, &mut nesting_budget, &|| false)
            .map_err(|e| format!("層 {}: {e}", k + 1))?
        else {
            return Err(format!(
                "高さ {plane:.2} mm で断面が得られません。形状が閉じているか確認してください。"
            ));
        };
        let Some(mut ring) = resample_ring(outer, SAMPLE_SPACING_MM)? else {
            return Err("断面の輪郭が小さすぎるため、書き出せません。".into());
        };
        if let Some(target) = prev_start {
            rotate_to_nearest(&mut ring, target);
        }

        let base = k as f64 * h;
        let top = base + h;
        if k < flat {
            // Flat bottom layer: outer wall, then zigzag infill clipped by every loop
            // of the slice (even-odd), so a cavity that starts low is not filled.
            writer.line(&format!("; 層 {} 底（塗りつぶし）", k + 1))?;
            let start = emit_ring(&mut writer, &ring, top, top)?;
            for (a, b) in infill(&loops, settings.line_width_mm) {
                writer.travel([a[0], a[1], top])?;
                writer.print([b[0], b[1], top])?;
            }
            prev_start = Some(start);
        } else {
            if !fan_started {
                writer.line(&format!("M106 S{fan_value:.0} ; ファン開始"))?;
                fan_started = true;
            }
            writer.line(&format!("; 層 {} 螺旋", k + 1))?;
            // Z rises from the layer bottom to its top along the loop.
            let start = emit_ring(&mut writer, &ring, base, top)?;
            prev_start = Some(start);
        }
    }

    let top_mm = layer_count as f64 * h;
    write_end(&mut writer, settings, top_mm)?;
    let text = writer.out;
    let report = GcodeReport {
        layers: layer_count,
        flat_layers: flat,
        spiral_layers: layer_count - flat,
        print_seconds: writer.seconds,
        filament_mm: writer.e_total,
        filament_grams: writer.e_total * filament_area * PLA_DENSITY_G_PER_CM3 / 1000.0,
        output_bytes: text.len(),
        size_mm: size,
    };
    crate::gcode_verify::verify_vase(settings, &text, &report)?;
    Ok((text, report))
}

/// Generate and write atomically. The old file is kept if anything fails.
pub fn export(
    path: &Path,
    trees: &[Tree],
    settings: &GcodeSettings,
) -> Result<GcodeReport, String> {
    let (text, report) = generate(trees, settings)?;
    persistence::atomic_write(path, |file| file.write_all(text.as_bytes()))?;
    Ok(report)
}

fn single_mesh(trees: &[Tree]) -> Result<&Mesh, String> {
    let mut found: Vec<&Mesh> = Vec::new();
    for value in trees.iter().flat_map(|t| t.branches.values()).flatten() {
        if let Value::Mesh(mesh) = value {
            found.push(mesh.as_ref());
        }
    }
    match found.as_slice() {
        [mesh] => Ok(*mesh),
        [] => {
            Err("書き出せる立体がありません。「出力」ノードに閉じた立体をつないでください。".into())
        }
        _ => Err(
            "花瓶モードで書き出せるのは形状1つだけです。複数の形状は別々に書き出してください。"
                .into(),
        ),
    }
}

pub(crate) fn bounds(points: &[[f64; 3]]) -> Result<([f64; 3], [f64; 3]), String> {
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for p in points {
        if p.iter().any(|v| !v.is_finite()) {
            return Err("形状の座標を確認できません。".into());
        }
        for axis in 0..3 {
            low[axis] = low[axis].min(p[axis]);
            high[axis] = high[axis].max(p[axis]);
        }
    }
    if low.iter().chain(high.iter()).all(|v| v.is_finite()) {
        Ok((low, high))
    } else {
        Err("形状の座標を確認できません。".into())
    }
}

pub(crate) fn planned_layers(height: f64, layer: f64) -> Result<usize, String> {
    if !height.is_finite() || !layer.is_finite() || layer <= 0.0 {
        return Err(
            "形状の高さと層の高さに有限の数値を指定してください。層の高さは正の値が必要です。"
                .into(),
        );
    }
    let mut count = 0usize;
    while (count as f64 + 0.5) * layer < height {
        count += 1;
        if count > MAX_LAYERS {
            return Err(format!(
                "層数が上限の {MAX_LAYERS} 層を超えます。層の高さを大きくしてください。"
            ));
        }
    }
    if count == 0 {
        Err("形状の高さが層の高さより小さすぎます。".into())
    } else {
        Ok(count)
    }
}

// ---------------------------------------------------------------------------
// Slicing
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Segment {
    a_key: (u32, u32),
    a: [f64; 2],
    b_key: (u32, u32),
    b: [f64; 2],
}

fn corner(verts: &[[f64; 3]], index: u32) -> Option<[f64; 3]> {
    verts.get(index as usize).copied()
}

/// Cross-section of the mesh at height `z`, as closed loops in XY.
/// A crossing point is keyed by its mesh edge, so neighbouring triangles agree
/// exactly and the loops chain without a tolerance.
pub(crate) fn slice_plane(
    verts: &[[f64; 3]],
    triangles: &[[u32; 3]],
    z: f64,
) -> Vec<Vec<[f64; 2]>> {
    slice_plane_impl(verts, triangles, z, false, &|| false).unwrap_or_default()
}

/// The planar node must never print only the closed subset of an invalid section.
/// Keep the legacy vase exporter on its existing permissive policy.
pub(crate) fn slice_plane_checked(
    verts: &[[f64; 3]],
    triangles: &[[u32; 3]],
    z: f64,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Vec<[f64; 2]>>, String> {
    slice_plane_impl(verts, triangles, z, true, cancel)
}

fn slice_plane_impl(
    verts: &[[f64; 3]],
    triangles: &[[u32; 3]],
    z: f64,
    strict: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Vec<[f64; 2]>>, String> {
    if cancel() {
        return Err("計算を停止しました。".into());
    }
    if strict && !z.is_finite() {
        return Err("断面の高さが無効です。".into());
    }
    let mut segments: Vec<Segment> = Vec::new();
    'triangles: for (index, tri) in triangles.iter().enumerate() {
        if index.is_multiple_of(4096) && cancel() {
            return Err("計算を停止しました。".into());
        }
        let (Some(p0), Some(p1), Some(p2)) = (
            corner(verts, tri[0]),
            corner(verts, tri[1]),
            corner(verts, tri[2]),
        ) else {
            if strict {
                return Err("断面の三角形に無効な頂点参照があります。".into());
            }
            continue 'triangles;
        };
        let points = [p0, p1, p2];
        if strict && points.iter().flatten().any(|v| !v.is_finite()) {
            return Err("断面の三角形に無効な座標があります。".into());
        }
        let dist = points.map(|p| p[2] - z);
        let above = dist.map(|d| d >= 0.0);
        if above[0] == above[1] && above[1] == above[2] {
            continue;
        }
        let mut crossings: Vec<((u32, u32), [f64; 2])> = Vec::with_capacity(2);
        for (a, b) in [(0usize, 1usize), (1, 2), (2, 0)] {
            if above[a] == above[b] {
                continue;
            }
            let (lo, hi) = if tri[a] < tri[b] { (a, b) } else { (b, a) };
            let t = dist[lo] / (dist[lo] - dist[hi]);
            let point = [
                points[lo][0] + (points[hi][0] - points[lo][0]) * t,
                points[lo][1] + (points[hi][1] - points[lo][1]) * t,
            ];
            if strict && point.iter().any(|v| !v.is_finite()) {
                return Err("断面の交点が有限値ではありません。".into());
            }
            crossings.push(((tri[lo], tri[hi]), point));
        }
        if let [first, second] = crossings.as_slice() {
            segments.push(Segment {
                a_key: first.0,
                a: first.1,
                b_key: second.0,
                b: second.1,
            });
        }
    }
    chain_loops(&segments, strict, cancel)
}

fn chain_loops(
    segments: &[Segment],
    strict: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Vec<[f64; 2]>>, String> {
    let mut by_key: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (index, seg) in segments.iter().enumerate() {
        if index.is_multiple_of(4096) && cancel() {
            return Err("計算を停止しました。".into());
        }
        if strict && seg.a_key == seg.b_key {
            return Err("断面に退化した辺があります。".into());
        }
        by_key.entry(seg.a_key).or_default().push(index);
        by_key.entry(seg.b_key).or_default().push(index);
    }
    if strict {
        for (index, incident) in by_key.values().enumerate() {
            if index.is_multiple_of(4096) && cancel() {
                return Err("計算を停止しました。".into());
            }
            if incident.len() != 2 {
                return Err("断面の輪郭が開いているか分岐しています。".into());
            }
        }
    }
    let mut used = vec![false; segments.len()];
    let mut loops = Vec::new();
    let mut walked = 0usize;
    for first in 0..segments.len() {
        if first.is_multiple_of(4096) && cancel() {
            return Err("計算を停止しました。".into());
        }
        if used[first] {
            continue;
        }
        used[first] = true;
        let Some(seed) = segments.get(first) else {
            continue;
        };
        let origin = seed.a_key;
        let mut points = vec![seed.a, seed.b];
        let mut current = seed.b_key;
        let mut closed = false;
        loop {
            if current == origin {
                closed = true;
                break;
            }
            let next = by_key
                .get(&current)
                .and_then(|list| list.iter().copied().find(|&j| !used[j]));
            let Some(j) = next else {
                break;
            };
            walked += 1;
            if walked.is_multiple_of(4096) && cancel() {
                return Err("計算を停止しました。".into());
            }
            used[j] = true;
            let Some(seg) = segments.get(j) else {
                break;
            };
            if seg.a_key == current {
                points.push(seg.b);
                current = seg.b_key;
            } else {
                points.push(seg.a);
                current = seg.a_key;
            }
        }
        // The last point repeats the first. Only the legacy policy drops open chains.
        if closed {
            points.pop();
            if strict && points.len() < 3 {
                return Err("断面の輪郭に重複した三角形または退化した鎖があります。".into());
            }
            loops.push(points);
        } else if strict {
            return Err("断面の輪郭を閉じられません。".into());
        }
    }
    Ok(loops)
}

pub(crate) fn signed_area(points: &[[f64; 2]]) -> f64 {
    let twice: f64 = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum();
    twice * 0.5
}

/// A single vase spiral may enclose holes, but must not omit other exteriors
/// or material islands inside those holes. Tests one point per nonintersecting
/// simple ring; this is not an intersection or general contour-validity test.
pub(crate) fn vase_outer<'a>(
    loops: &'a [Vec<[f64; 2]>],
    remaining: &mut usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Option<&'a [[f64; 2]]>, String> {
    const MULTIPLE_EXTERIORS: &str =
        "別々の外側輪郭があります。花瓶モードでは形状を分けて書き出してください。";
    let Some((outer_index, outer)) = loops
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| signed_area(a).abs().total_cmp(&signed_area(b).abs()))
    else {
        return Ok(None);
    };
    let interior: Vec<_> = loops
        .iter()
        .enumerate()
        .filter(|(index, ring)| *index != outer_index && !ring.is_empty())
        .map(|(_, ring)| {
            let mut low = ring[0];
            let mut high = ring[0];
            for &[x, y] in &ring[1..] {
                low = [low[0].min(x), low[1].min(y)];
                high = [high[0].max(x), high[1].max(y)];
            }
            (ring, low, high)
        })
        .collect();
    for (index, &(ring, _, _)) in interior.iter().enumerate() {
        let point = ring[0];
        if vase_contains(outer, point, remaining, cancel)? != Some(true) {
            return Err(MULTIPLE_EXTERIORS.into());
        }
        // For disjoint simple rings, material/hole status alternates with depth.
        // If any two interior rings nest, some material ring has depth 2:
        // a single spiral cannot print that island, regardless of ring order.
        for (other, &(boundary, low, high)) in interior.iter().enumerate() {
            if other == index {
                continue;
            }
            use_vase_nesting_check(remaining, cancel)?;
            if point[0] >= low[0]
                && point[0] <= high[0]
                && point[1] >= low[1]
                && point[1] <= high[1]
                && vase_contains(boundary, point, remaining, cancel)? != Some(false)
            {
                return Err(MULTIPLE_EXTERIORS.into());
            }
        }
    }
    Ok(Some(outer))
}

fn use_vase_nesting_check(remaining: &mut usize, cancel: &dyn Fn() -> bool) -> Result<(), String> {
    if *remaining == 0 {
        return Err("輪郭の確認が計算量上限を超えました。形状を簡略化してください。".into());
    }
    if (*remaining).is_multiple_of(4096) && cancel() {
        return Err("計算を停止しました。".into());
    }
    *remaining -= 1;
    Ok(())
}

fn vase_contains(
    ring: &[[f64; 2]],
    [x, y]: [f64; 2],
    remaining: &mut usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Option<bool>, String> {
    let mut inside = false;
    for (&[ax, ay], &[bx, by]) in ring.iter().zip(ring.iter().cycle().skip(1)) {
        use_vase_nesting_check(remaining, cancel)?;
        if x >= ax.min(bx)
            && x <= ax.max(bx)
            && y >= ay.min(by)
            && y <= ay.max(by)
            && (bx - ax) * (y - ay) == (by - ay) * (x - ax)
        {
            return Ok(None);
        }
        if (ay > y) != (by > y) && x < ax + (y - ay) * (bx - ax) / (by - ay) {
            inside = !inside;
        }
    }
    Ok(Some(inside))
}

/// Resample a closed loop at equal arc length, counter-clockwise, about `spacing` apart.
pub(crate) fn resample_ring(
    points: &[[f64; 2]],
    spacing: f64,
) -> Result<Option<Vec<[f64; 2]>>, String> {
    use crate::gcode_job::MAX_POINTS;

    if !spacing.is_finite() || spacing <= 0.0 {
        return Err("サンプル間隔は正の有限値にしてください。".into());
    }
    if points.len() > MAX_POINTS {
        return Err(format!("輪郭の点が上限の {MAX_POINTS} 点を超えています。"));
    }
    if points.iter().flatten().any(|v| !v.is_finite()) {
        return Err("輪郭の座標が有限ではありません。".into());
    }
    let n = points.len();
    if n < 3 {
        return Ok(None);
    }
    let area = signed_area(points);
    if !area.is_finite() {
        return Err("輪郭の面積が有限ではありません。".into());
    }
    let mut source = points.to_vec();
    if area < 0.0 {
        source.reverse();
    }
    let edges: Vec<f64> = source
        .iter()
        .zip(source.iter().cycle().skip(1))
        .map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]))
        .collect();
    let perimeter: f64 = edges.iter().sum();
    if !perimeter.is_finite() {
        return Err("輪郭の長さが有限ではありません。".into());
    }
    if perimeter <= 0.0 {
        return Ok(None);
    }
    // Validate in floating point before casting: Rust saturates a huge or
    // infinite float to usize::MAX, which is not a usable allocation size.
    let requested = (perimeter / spacing).round();
    if !requested.is_finite() || requested > MAX_POINTS as f64 {
        return Err(format!(
            "輪郭の点が上限の {MAX_POINTS} 点を超えます。サンプル間隔を広げてください。"
        ));
    }
    let count = (requested as usize).max(MIN_RING_POINTS);
    let step = perimeter / count as f64;
    let mut out = Vec::new();
    out.try_reserve_exact(count)
        .map_err(|_| "輪郭の点のメモリを確保できません。")?;
    let mut edge = 0usize;
    let mut edge_start = 0.0f64;
    for k in 0..count {
        let target = step * k as f64;
        while edge + 1 < n && edge_start + edges.get(edge).copied().unwrap_or(0.0) <= target {
            edge_start += edges.get(edge).copied().unwrap_or(0.0);
            edge += 1;
        }
        let a = *source.get(edge).ok_or("輪郭の点が見つかりません。")?;
        let b = *source
            .get((edge + 1) % n)
            .ok_or("輪郭の点が見つかりません。")?;
        let len = edges.get(edge).copied().unwrap_or(0.0);
        let t = if len > 0.0 {
            ((target - edge_start) / len).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let point = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        if point.iter().any(|v| !v.is_finite()) {
            return Err("輪郭のサンプル座標が有限ではありません。".into());
        }
        out.push(point);
    }
    Ok(Some(out))
}

/// Start the ring at the point nearest to `target` (the previous layer's start),
/// so consecutive loops join without a visible seam or a long travel.
pub(crate) fn rotate_to_nearest(ring: &mut [[f64; 2]], target: [f64; 2]) {
    let mut best = 0usize;
    let mut best_distance = f64::INFINITY;
    for (index, p) in ring.iter().enumerate() {
        let d = (p[0] - target[0]).powi(2) + (p[1] - target[1]).powi(2);
        if d < best_distance {
            best_distance = d;
            best = index;
        }
    }
    ring.rotate_left(best);
}

/// Shape of the infill in the bottom layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillPattern {
    /// One family of parallel lines (the original pattern).
    Zigzag,
    /// Two families at 90 degrees.
    Grid,
    /// Three families at 60 degrees.
    Triangle,
}

impl FillPattern {
    /// From the node's index: 0 zigzag, 1 grid, 2 triangle.
    pub fn from_index(index: i64) -> Option<Self> {
        match index {
            0 => Some(Self::Zigzag),
            1 => Some(Self::Grid),
            2 => Some(Self::Triangle),
            _ => None,
        }
    }

    /// Scan directions from the base angle, and how far apart each family's lines are
    /// compared with the zigzag spacing. The factor keeps the amount of material per area
    /// the same for every pattern: a grid has twice the families, so twice the spacing.
    fn families(self) -> (&'static [f64], f64) {
        match self {
            Self::Zigzag => (&[0.], 1.),
            Self::Grid => (&[0., 90.], 2.),
            Self::Triangle => (&[0., 60., 120.], 3.),
        }
    }
}

/// Infill lines for one layer: the pattern's families, all turned by `angle_deg`.
/// Zigzag at 0 degrees is exactly `infill(loops, spacing)`.
pub(crate) fn infill_pattern(
    loops: &[Vec<[f64; 2]>],
    spacing: f64,
    pattern: FillPattern,
    angle_deg: f64,
) -> Vec<([f64; 2], [f64; 2])> {
    let (directions, factor) = pattern.families();
    let mut segments = Vec::new();
    for &direction in directions {
        segments.extend(infill_at(loops, spacing * factor, angle_deg + direction));
    }
    segments
}

/// Angle of the infill for one layer. With `alternate`, odd layers turn by 90 degrees.
pub(crate) fn fill_angle(angle_deg: f64, alternate: bool, layer: usize) -> f64 {
    if alternate && layer % 2 == 1 {
        angle_deg + 90.
    } else {
        angle_deg
    }
}

/// Scan lines at `angle_deg`: the loops are turned so the lines run along x, scanned, and turned back.
fn infill_at(loops: &[Vec<[f64; 2]>], spacing: f64, angle_deg: f64) -> Vec<([f64; 2], [f64; 2])> {
    if angle_deg.rem_euclid(360.) == 0. {
        return infill(loops, spacing);
    }
    let (sin, cos) = angle_deg.to_radians().sin_cos();
    // Turning by -angle puts the scan direction on x; turning back restores it.
    let turn = |p: [f64; 2], s: f64| [p[0] * cos + s * p[1] * sin, -s * p[0] * sin + p[1] * cos];
    let turned: Vec<Vec<[f64; 2]>> = loops
        .iter()
        .map(|lp| lp.iter().map(|&p| turn(p, 1.)).collect())
        .collect();
    infill(&turned, spacing)
        .into_iter()
        .map(|(a, b)| (turn(a, -1.), turn(b, -1.)))
        .collect()
}

/// Zigzag scan lines inside all loops (even-odd rule), inset half a line width from the walls.
pub(crate) fn infill(loops: &[Vec<[f64; 2]>], spacing: f64) -> Vec<([f64; 2], [f64; 2])> {
    let mut segments = Vec::new();
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    for lp in loops {
        for p in lp {
            low = low.min(p[1]);
            high = high.max(p[1]);
        }
    }
    if !(low.is_finite() && high.is_finite()) || high - low <= spacing {
        return segments;
    }
    let inset = spacing / 2.0;
    let mut y = low + inset;
    let mut row = 0usize;
    while y <= high - inset {
        let mut crossings: Vec<f64> = Vec::new();
        for lp in loops {
            for (a, b) in lp.iter().zip(lp.iter().cycle().skip(1)) {
                if (a[1] <= y && y < b[1]) || (b[1] <= y && y < a[1]) {
                    crossings.push(a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]));
                }
            }
        }
        crossings.sort_by(f64::total_cmp);
        let mut spans: Vec<(f64, f64)> = crossings
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| (c[0] + inset, c[1] - inset))
            .filter(|(a, b)| b > a)
            .collect();
        if row % 2 == 1 {
            spans.reverse();
            for (a, b) in spans {
                segments.push(([b, y], [a, y]));
            }
        } else {
            for (a, b) in spans {
                segments.push(([a, y], [b, y]));
            }
        }
        y += spacing;
        row += 1;
    }
    segments
}

// ---------------------------------------------------------------------------
// G-code writing
// ---------------------------------------------------------------------------

struct Writer {
    out: String,
    /// Last written position. NaN until the first move.
    pos: [f64; 3],
    /// Absolute filament position, mm (M82).
    e_total: f64,
    /// Filament length per mm of wall: line width × layer height ÷ filament area.
    e_per_mm: f64,
    print_mm_s: f64,
    travel_mm_s: f64,
    last_feed_mm_min: f64,
    seconds: f64,
}

impl Writer {
    fn new(settings: &GcodeSettings, filament_area: f64) -> Self {
        Self {
            out: String::new(),
            pos: [f64::NAN; 3],
            e_total: 0.0,
            e_per_mm: settings.line_width_mm * settings.layer_height_mm / filament_area,
            print_mm_s: settings.speed_mm_s,
            travel_mm_s: settings.travel_mm_s,
            last_feed_mm_min: 0.0,
            seconds: 0.0,
        }
    }

    fn line(&mut self, text: &str) -> Result<(), String> {
        self.out.push_str(text);
        self.out.push('\n');
        if self.out.len() > MAX_OUTPUT_BYTES {
            return Err(
                "G-code が上限の 64 MiB を超えました。層の高さを大きくするか、形状を小さくしてください。"
                    .into(),
            );
        }
        Ok(())
    }

    fn travel(&mut self, to: [f64; 3]) -> Result<(), String> {
        self.move_to(to, false)
    }

    fn print(&mut self, to: [f64; 3]) -> Result<(), String> {
        self.move_to(to, true)
    }

    fn move_to(&mut self, to: [f64; 3], extrude: bool) -> Result<(), String> {
        let known = self.pos.iter().all(|v| v.is_finite());
        if extrude && !known {
            return Err("内部エラー: 押し出しの開始位置が不明です。".into());
        }
        let (dx, dy, dz) = if known {
            (
                to[0] - self.pos[0],
                to[1] - self.pos[1],
                to[2] - self.pos[2],
            )
        } else {
            (0.0, 0.0, 0.0)
        };
        let spatial = dx * dx + dy * dy + dz * dz;
        if known && spatial < 1e-12 {
            return Ok(());
        }
        let speed = if extrude {
            self.print_mm_s
        } else {
            self.travel_mm_s
        };
        let mut text = String::from(if extrude { "G1" } else { "G0" });
        text.push_str(&format!(" X{:.3} Y{:.3} Z{:.4}", to[0], to[1], to[2]));
        if extrude {
            self.e_total += (dx * dx + dy * dy).sqrt() * self.e_per_mm;
            text.push_str(&format!(" E{:.5}", self.e_total));
        }
        let feed = speed * 60.0;
        if feed != self.last_feed_mm_min {
            self.last_feed_mm_min = feed;
            text.push_str(&format!(" F{feed:.0}"));
        }
        if known {
            self.seconds += spatial.sqrt() / speed;
        }
        self.pos = to;
        self.line(&text)
    }
}

/// One closed ring at constant or rising Z. Returns the start point.
/// `z0` is the Z at the start of the loop, `z1` the Z at its end.
fn emit_ring(w: &mut Writer, ring: &[[f64; 2]], z0: f64, z1: f64) -> Result<[f64; 2], String> {
    let n = ring.len();
    let Some(&start) = ring.first() else {
        return Err("内部エラー: 空の輪郭です。".into());
    };
    w.travel([start[0], start[1], z0])?;
    for i in 1..=n {
        let p = ring.get(i % n).copied().unwrap_or(start);
        let z = z0 + (z1 - z0) * i as f64 / n as f64;
        w.print([p[0], p[1], z])?;
    }
    Ok(start)
}

fn write_start(w: &mut Writer, s: &GcodeSettings) -> Result<(), String> {
    let h = s.layer_height_mm;
    w.line("; NODES 花瓶モード G-code（未検証）")?;
    w.line(&format!("; 機種: {}", s.preset.label()))?;
    w.line("; 開始・終了の G-code は一般的な例です。機種の説明書と照らして確認してください。")?;
    if s.preset.is_bambu() {
        w.line("; Bambu Lab 機種は Bambu Studio の .gcode.3mf 書き出しが公式の方法です。この生の G-code は動作未確認です。")?;
    }
    w.line(&format!("M140 S{:.0} ; ベッドを加熱", s.bed_c))?;
    w.line(&format!("M104 S{:.0} ; ノズルを加熱", s.nozzle_c))?;
    w.line("G21 ; 単位は mm")?;
    w.line("G90 ; 座標は絶対値")?;
    w.line("M82 ; 押し出し量は絶対値")?;
    w.line("M107 ; ファン停止")?;
    w.line("G28 ; 全軸をホーム")?;
    w.line(&format!("M190 S{:.0} ; ベッドの温度を待つ", s.bed_c))?;
    w.line(&format!("M109 S{:.0} ; ノズルの温度を待つ", s.nozzle_c))?;
    w.line("G92 E0 ; 押し出し量を 0 に")?;
    // Purge line on the front edge, outside the model's margin.
    let x_end = (EDGE_MARGIN_MM + PURGE_LENGTH_MM).min(s.bed_mm[0] - EDGE_MARGIN_MM);
    w.line("; 捨て打ち線（造形物の外、手前側）")?;
    w.travel([EDGE_MARGIN_MM, PURGE_Y_MM, h])?;
    w.print([x_end, PURGE_Y_MM, h])?;
    w.line(";BODY-START")
}

fn write_end(w: &mut Writer, s: &GcodeSettings, top_mm: f64) -> Result<(), String> {
    w.line(";BODY-END")?;
    let retract_to = w.e_total - RETRACT_MM;
    let lift = (top_mm + 10.0).min(s.bed_mm[2]);
    let travel_feed = s.travel_mm_s * 60.0;
    w.line(&format!("G1 E{retract_to:.5} F2400 ; 引き戻し"))?;
    w.line(&format!("G0 Z{lift:.3} F{travel_feed:.0} ; 上へ逃がす"))?;
    w.line(&format!(
        "G0 X0.000 Y{:.3} F{travel_feed:.0} ; 奥へ移動",
        s.bed_mm[1]
    ))?;
    w.line("M104 S0 ; ノズル加熱を停止")?;
    w.line("M140 S0 ; ベッド加熱を停止")?;
    w.line("M107 ; ファン停止")?;
    w.line("M84 ; モーター停止")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Even-odd test of a point against the loops (the same rule as the infill).
    fn inside(loops: &[Vec<[f64; 2]>], p: [f64; 2]) -> bool {
        let mut crossings = 0;
        for lp in loops {
            for (a, b) in lp.iter().zip(lp.iter().cycle().skip(1)) {
                if (a[1] > p[1]) != (b[1] > p[1]) {
                    let x = a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
                    if x > p[0] {
                        crossings += 1;
                    }
                }
            }
        }
        crossings % 2 == 1
    }

    fn length(segments: &[([f64; 2], [f64; 2])]) -> f64 {
        segments
            .iter()
            .map(|(a, b)| ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt())
            .sum()
    }

    #[test]
    fn infill_patterns_stay_inside_and_keep_their_material() {
        let square = vec![vec![[0., 0.], [10., 0.], [10., 10.], [0., 10.]]];
        // Zigzag at 0 degrees is the original routine, so the default output is unchanged.
        assert_eq!(
            infill_pattern(&square, 0.5, FillPattern::Zigzag, 0.),
            infill(&square, 0.5)
        );
        // Theory: each family has floor((L - s)/s) + 1 lines of length L - s, where s is
        // that family's spacing (grid families are 2 s apart, triangle families 3 s apart).
        let theory = |families: f64, s: f64| {
            let count = ((10. - s) / s).floor() + 1.;
            families * count * (10. - s)
        };
        let grid = infill_pattern(&square, 0.5, FillPattern::Grid, 0.);
        assert!((length(&grid) - theory(2., 1.)).abs() <= theory(2., 1.) * 0.01);
        let zigzag = infill_pattern(&square, 0.5, FillPattern::Zigzag, 0.);
        assert!((length(&zigzag) - theory(1., 0.5)).abs() <= theory(1., 0.5) * 0.01);
        for pattern in [
            FillPattern::Zigzag,
            FillPattern::Grid,
            FillPattern::Triangle,
        ] {
            for angle in [0., 30., 90., 150.] {
                let lines = infill_pattern(&square, 0.5, pattern, angle);
                assert!(!lines.is_empty(), "{pattern:?} at {angle}");
                for (a, b) in lines {
                    assert!(
                        inside(&square, a) && inside(&square, b),
                        "{pattern:?} at {angle}"
                    );
                    assert!(inside(&square, [(a[0] + b[0]) / 2., (a[1] + b[1]) / 2.]));
                }
            }
        }
        // A zigzag turned by 90 degrees runs along y, not x.
        let vertical = infill_pattern(&square, 0.5, FillPattern::Zigzag, 90.);
        assert!(vertical.iter().all(|(a, b)| (a[0] - b[0]).abs() < 1e-9));
    }

    #[test]
    fn fill_angle_alternates_every_other_layer_by_a_quarter_turn() {
        assert_eq!(fill_angle(0., false, 1), 0.);
        assert_eq!(fill_angle(0., true, 0), 0.);
        assert_eq!(fill_angle(0., true, 1), 90.);
        assert_eq!(fill_angle(30., true, 3), 120.);
        assert_eq!(FillPattern::from_index(1), Some(FillPattern::Grid));
        assert_eq!(FillPattern::from_index(3), None);
    }

    #[test]
    fn checked_section_refuses_partial_open_or_branched_components() {
        let verts = [
            [0., 0., 0.],
            [4., 0., 0.],
            [0., 4., 0.],
            [0., 0., 2.],
            [10., 0., 0.],
            [12., 0., 2.],
            [10., 2., 2.],
        ];
        let closed = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]];
        let expected = slice_plane(&verts, &closed, 1.);
        assert_eq!(expected.len(), 1);
        assert!((signed_area(&expected[0]).abs() - 2.).abs() < 1e-9);
        assert_eq!(
            slice_plane_checked(&verts, &closed, 1., &|| false).unwrap(),
            expected
        );
        let mut partial = closed.to_vec();
        partial.push([4, 5, 6]);
        assert_eq!(slice_plane(&verts, &partial, 1.), expected);
        assert!(
            slice_plane_checked(&verts, &partial, 1., &|| false)
                .unwrap_err()
                .contains("断面")
        );
        let mut branched = closed.to_vec();
        branched.push(closed[1]);
        assert!(slice_plane_checked(&verts, &branched, 1., &|| false).is_err());
        let mut doubled = closed.to_vec();
        doubled.extend([[4, 5, 6], [4, 6, 5]]);
        assert!(slice_plane_checked(&verts, &doubled, 1., &|| false).is_err());
        assert!(slice_plane_checked(&verts, &[[0, 1, 99]], 1., &|| false).is_err());
        assert!(slice_plane_checked(&verts, &closed, f64::NAN, &|| false).is_err());
        assert!(slice_plane_checked(&verts, &closed, 1., &|| true).is_err());
    }

    #[test]
    fn default_settings_are_valid() {
        assert!(GcodeSettings::default().validate().is_ok());
    }

    #[test]
    fn layer_height_above_line_width_is_rejected() {
        let s = GcodeSettings {
            layer_height_mm: 0.5,
            line_width_mm: 0.4,
            ..GcodeSettings::default()
        };
        assert!(s.validate().is_err());
    }

    #[test]
    fn resample_keeps_perimeter_and_ccw() {
        let square = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let ring = resample_ring(&square, 1.0).unwrap().unwrap();
        assert_eq!(ring.len(), 40);
        assert!(signed_area(&ring) > 99.0);
    }

    #[test]
    fn resample_rejects_invalid_and_over_budget_counts_before_allocation() {
        let square = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        for spacing in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -0.0, -1.0] {
            assert!(
                resample_ring(&square, spacing)
                    .unwrap_err()
                    .contains("間隔")
            );
        }
        for spacing in [f64::from_bits(1), 1.0e-6] {
            assert!(
                resample_ring(&square, spacing)
                    .unwrap_err()
                    .contains("上限")
            );
        }
        let large = [[0.0, 0.0], [1.0e6, 0.0], [1.0e6, 1.0e6], [0.0, 1.0e6]];
        assert!(resample_ring(&large, 0.2).unwrap_err().contains("上限"));
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut invalid = square;
            invalid[0][0] = bad;
            assert!(resample_ring(&invalid, 1.0).is_err());
        }
        let extreme = [[-f64::MAX, 0.0], [f64::MAX, 0.0], [0.0, 1.0]];
        assert!(resample_ring(&extreme, 1.0).is_err());
        assert!(resample_ring(&square[..2], 1.0).unwrap().is_none());
        assert!(resample_ring(&[[0.0; 2]; 3], 1.0).unwrap().is_none());
    }

    #[test]
    fn bounds_and_layer_count_reject_invalid_numbers() {
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(bounds(&[[0.0; 3], [invalid, 1.0, 1.0]]).is_err());
            assert!(planned_layers(invalid, 1.0).is_err());
            assert!(planned_layers(10.0, invalid).is_err());
        }
        for invalid in [0.0, -0.0, -1.0] {
            assert!(planned_layers(10.0, invalid).is_err());
        }
        assert!(planned_layers(f64::MAX, f64::from_bits(1)).is_err());
        assert_eq!(planned_layers(10.0, 1.0).unwrap(), 10);
        assert_eq!(
            bounds(&[[0.0; 3], [1.0, 2.0, 3.0]]).unwrap(),
            ([0.0; 3], [1.0, 2.0, 3.0])
        );
    }

    #[test]
    fn vase_nesting_checks_have_a_budget_and_a_cancel_checkpoint() {
        let outer = vec![[0., 0.], [10., 0.], [10., 10.], [0., 10.]];
        let hole = vec![[1., 1.], [2., 1.], [2., 2.], [1., 2.]];
        let loops = vec![outer, hole];
        let mut remaining = 3;
        assert!(
            vase_outer(&loops, &mut remaining, &|| false)
                .unwrap_err()
                .contains("計算量上限")
        );
        remaining = 4096;
        assert!(
            vase_outer(&loops, &mut remaining, &|| true)
                .unwrap_err()
                .contains("停止")
        );
        remaining = 4;
        let accepted = vase_outer(&loops, &mut remaining, &|| false)
            .unwrap()
            .unwrap();
        assert_eq!(accepted, loops[0]);
        assert_eq!(remaining, 0);
    }
}
