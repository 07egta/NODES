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
/// Smallest cross-section loop (mm²) the slicer keeps. Smaller slivers and
/// needle-thin contacts are dropped so they cannot produce unprintable paths.
pub(crate) const MIN_LOOP_AREA_MM2: f64 = 1.0;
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

    /// Build volume in mm, read from the printer table entry (the single source).
    /// The Marlin generic value is an example, not a machine limit.
    pub fn bed_mm(self) -> [f64; 3] {
        self.spec().bed_mm
    }

    /// The table entry for this legacy preset.
    pub fn spec(self) -> &'static crate::printer_presets::PrinterSpec {
        let id = match self {
            Preset::BambuA1Mini => "bambu_a1_mini",
            Preset::BambuA1 => "a1",
            Preset::FlashForge => "flashforge_creator5",
            Preset::Marlin => crate::printer_presets::GENERIC_MARLIN_ID,
        };
        crate::printer_presets::by_id(id).unwrap_or(&crate::printer_presets::PRINTERS[0])
    }

    /// The closest legacy preset for a table entry (used for the Bambu checks).
    pub fn for_spec(spec: &crate::printer_presets::PrinterSpec) -> Self {
        match spec.firmware {
            crate::printer_presets::Firmware::Bambu if spec.bed_mm[0] > 180.0 => Preset::BambuA1,
            crate::printer_presets::Firmware::Bambu => Preset::BambuA1Mini,
            _ if spec.brand == "FlashForge" => Preset::FlashForge,
            _ => Preset::Marlin,
        }
    }

    pub fn is_bambu(self) -> bool {
        matches!(self, Preset::BambuA1Mini | Preset::BambuA1)
    }
}

/// 花瓶モードの設定（書き出し前に画面で決める値）。
#[derive(Clone, Debug, PartialEq)]
pub struct GcodeSettings {
    /// 選んだ機種（機種表の 1 件）。ベッド・温度・速度の上限はこれから読みます。
    pub printer: &'static crate::printer_presets::PrinterSpec,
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
            printer: preset.spec(),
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

    /// Highest nozzle temperature accepted: the selected machine's limit, at most 300 ℃.
    pub fn max_nozzle_c(&self) -> f64 {
        if self.printer.nozzle_c_max > 0.0 {
            self.printer.nozzle_c_max.min(300.0)
        } else {
            300.0
        }
    }

    /// Highest bed temperature accepted for the selected machine.
    pub fn max_bed_c(&self) -> f64 {
        // The Japanese A1 guide lists 80 C; use the conservative value
        // for both Bambu presets rather than claiming firmware compatibility.
        if self.printer.bed_c_max > 0.0 {
            self.printer.bed_c_max
        } else if self.preset.is_bambu() {
            80.0
        } else {
            120.0
        }
    }

    fn machine_speed_mm_s(&self) -> f64 {
        if self.printer.max_speed_mm_s > 0.0 {
            self.printer.max_speed_mm_s
        } else {
            f64::INFINITY
        }
    }

    /// Highest print speed accepted: the machine's limit, at most 300 mm/s.
    pub fn max_print_mm_s(&self) -> f64 {
        self.machine_speed_mm_s().min(300.0)
    }

    /// Highest travel speed accepted: the machine's limit, at most 500 mm/s.
    pub fn max_travel_mm_s(&self) -> f64 {
        self.machine_speed_mm_s().min(500.0)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.printer.clay {
            return Err(
                "粘土押し出しの機種は花瓶モードでは書き出せません。熱溶解の機種を選んでください。"
                    .into(),
            );
        }
        if !self.bed_mm.iter().all(|v| in_range(*v, 20.0, 500.0)) {
            return Err("ベッドの大きさは 20〜500 mm の範囲で指定してください。".into());
        }
        if self.printer.clay {
            return Err(
                "粘土プリンターには花瓶モードの G-code（加熱・ファン・捨て打ち線を含む）を書き出せません。"
                    .into(),
            );
        }
        // Only the generic Marlin entry takes a typed-in bed; every other entry
        // has a published build volume that the output must stay inside.
        if self.printer.id != crate::printer_presets::GENERIC_MARLIN_ID
            && self
                .bed_mm
                .iter()
                .zip(self.printer.bed_mm)
                .any(|(size, rated)| *size > rated)
        {
            return Err("指定のベッドが機種の公表造形範囲を超えています。".into());
        }
        let max_nozzle_c = self.max_nozzle_c();
        if !in_range(self.nozzle_c, 150.0, max_nozzle_c) {
            return Err(format!(
                "ノズル温度は 150〜{max_nozzle_c:.0} ℃ の範囲で指定してください。"
            ));
        }
        let max_bed_c = self.max_bed_c();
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
        let max_print = self.max_print_mm_s();
        if !in_range(self.speed_mm_s, 5.0, max_print) {
            return Err(format!(
                "押し出し速度は 5〜{max_print:.0} mm/s の範囲で指定してください。"
            ));
        }
        let max_travel = self.max_travel_mm_s();
        if !in_range(self.travel_mm_s, 10.0, max_travel) {
            return Err(format!(
                "移動速度は 10〜{max_travel:.0} mm/s の範囲で指定してください。"
            ));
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
    writer.flat_top_mm = flat as f64 * h;
    write_start(&mut writer, settings)?;

    let mut prev_start: Option<[f64; 2]> = None;
    let mut nesting_budget = MAX_VASE_NESTING_CHECKS;
    let mut fan_started = false;
    let mut tiny_dropped = 0usize;
    for k in 0..layer_count {
        let plane = (k as f64 + 0.5) * h;
        let (loops, dropped) = filter_tiny_loops(slice_plane(&verts, &mesh.triangles, plane));
        tiny_dropped += dropped;
        let Some(outer) = vase_outer(&loops, &mut nesting_budget, &|| false)
            .map_err(|e| format!("層 {}: {e}", k + 1))?
        else {
            return Err(if dropped > 0 {
                format!(
                    "高さ {plane:.2} mm で断面が得られません（最小面積 {MIN_LOOP_AREA_MM2:.1} mm² 未満の輪郭 {dropped} 個を省略）。形状を大きくするか、厚みを増やしてください。"
                )
            } else {
                format!(
                    "高さ {plane:.2} mm で断面が得られません。形状が閉じているか確認してください。"
                )
            });
        };
        let Some(mut ring) = resample_ring(outer, SAMPLE_SPACING_MM)? else {
            return Err(format!(
                "断面の輪郭が小さすぎるため、書き出せません。断面の輪郭は最小面積 {MIN_LOOP_AREA_MM2:.1} mm² 以上にしてください。"
            ));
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
            let start = emit_ring(&mut writer, &ring, top, top, 0.0)?;
            for (a, b) in infill(&loops, settings.line_width_mm) {
                writer.travel([a[0], a[1], top])?;
                writer.print([b[0], b[1], top])?;
            }
            prev_start = Some(start);
        } else {
            let join_mm = if fan_started {
                2.0 * settings.line_width_mm
            } else {
                0.0
            };
            if !fan_started {
                writer.line(&format!("M106 S{fan_value:.0} ; ファン開始"))?;
                fan_started = true;
            }
            writer.line(&format!("; 層 {} 螺旋", k + 1))?;
            // Z rises from the layer bottom to its top along the loop.
            let start = emit_ring(&mut writer, &ring, base, top, join_mm)?;
            prev_start = Some(start);
        }
    }

    if tiny_dropped > 0 {
        writer.line(&format!(
            "; 注意: 最小面積 {MIN_LOOP_AREA_MM2:.1} mm² 未満の断面輪郭を {tiny_dropped} 個省略しました。"
        ))?;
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
    let mut segments: Vec<Segment> = Vec::new();
    'triangles: for tri in triangles {
        let (Some(p0), Some(p1), Some(p2)) = (
            corner(verts, tri[0]),
            corner(verts, tri[1]),
            corner(verts, tri[2]),
        ) else {
            continue 'triangles;
        };
        let points = [p0, p1, p2];
        let dist = points.map(|p| p[2] - z);
        let above = dist.map(|d| d >= 0.0);
        if above[0] == above[1] && above[1] == above[2] {
            continue;
        }
        // A plane crosses a triangle's edges at most twice; kept on the stack (this runs for
        // every crossed triangle of every layer).
        let mut crossings = [((0u32, 0u32), [0.0f64; 2]); 3];
        let mut count = 0;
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
            crossings[count] = ((tri[lo], tri[hi]), point);
            count += 1;
        }
        if let [first, second] = &crossings[..count] {
            segments.push(Segment {
                a_key: first.0,
                a: first.1,
                b_key: second.0,
                b: second.1,
            });
        }
    }
    chain_loops(&segments)
}

fn chain_loops(segments: &[Segment]) -> Vec<Vec<[f64; 2]>> {
    // Every segment under both of its end keys, sorted by key and then by segment, so a key's
    // segments are found by binary search in the order they were made. (A map of lists did the
    // same with two hashed lookups and a small allocation per crossing, every layer.)
    let mut by_key: Vec<((u32, u32), usize)> = Vec::with_capacity(segments.len() * 2);
    for (index, seg) in segments.iter().enumerate() {
        by_key.push((seg.a_key, index));
        by_key.push((seg.b_key, index));
    }
    by_key.sort_unstable();
    let at_key = |key: (u32, u32)| {
        let start = by_key.partition_point(|(k, _)| *k < key);
        by_key[start..]
            .iter()
            .take_while(move |(k, _)| *k == key)
            .map(|(_, index)| *index)
    };
    let mut used = vec![false; segments.len()];
    let mut loops = Vec::new();
    for first in 0..segments.len() {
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
            let next = at_key(current).find(|&j| !used[j]);
            let Some(j) = next else {
                break;
            };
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
        // Open chains (non-manifold input) are dropped; the last point repeats the first.
        if closed {
            points.pop();
            loops.push(points);
        }
    }
    loops
}

pub(crate) fn signed_area(points: &[[f64; 2]]) -> f64 {
    let twice: f64 = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum();
    twice * 0.5
}

/// Keep the cross-section loops that reach `MIN_LOOP_AREA_MM2` and report how many
/// smaller loops were dropped. Both the slice node and the vase path use this so
/// their geometry and their explanation of the 1 mm² minimum agree.
pub(crate) fn filter_tiny_loops(loops: Vec<Vec<[f64; 2]>>) -> (Vec<Vec<[f64; 2]>>, usize) {
    let mut kept = Vec::with_capacity(loops.len());
    let mut dropped = 0usize;
    for ring in loops {
        if signed_area(ring.as_slice()).abs() >= MIN_LOOP_AREA_MM2 {
            kept.push(ring);
        } else {
            dropped += 1;
        }
    }
    (kept, dropped)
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
    /// Top of the flat bottom layers. Above it the first spiral loop sits on a flat
    /// surface, so its bead grows from zero to a full layer (see `bead_fraction`).
    flat_top_mm: f64,
    layer_mm: f64,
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
            flat_top_mm: f64::INFINITY,
            layer_mm: settings.layer_height_mm,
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
            let z_mid = to[2] - dz / 2.0;
            self.e_total += (dx * dx + dy * dy).sqrt()
                * self.e_per_mm
                * bead_fraction(z_mid, self.flat_top_mm, self.layer_mm);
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

/// Share of a full layer under the nozzle at height `z_mid` (mm).
///
/// The first spiral loop starts on the flat top at `flat_top_mm` with no gap below the
/// nozzle and climbs one layer height, so its bead thickness, and the filament it
/// needs, grows linearly from 0 to 1. Every other move lays a full layer.
pub(crate) fn bead_fraction(z_mid: f64, flat_top_mm: f64, layer_mm: f64) -> f64 {
    if z_mid > flat_top_mm && layer_mm > 0.0 {
        ((z_mid - flat_top_mm) / layer_mm).min(1.0)
    } else {
        1.0
    }
}

/// One closed ring at constant or rising Z. Returns the start point.
/// `z0` is the Z at the start of the loop, `z1` the Z at its end.
/// With `join_mm` > 0 the nozzle reaches the start by printing, not travelling,
/// when it already sits at `z0` within that distance (the seam between two spiral
/// loops), so the wall has no unextruded gap.
fn emit_ring(
    w: &mut Writer,
    ring: &[[f64; 2]],
    z0: f64,
    z1: f64,
    join_mm: f64,
) -> Result<[f64; 2], String> {
    let n = ring.len();
    let Some(&start) = ring.first() else {
        return Err("内部エラー: 空の輪郭です。".into());
    };
    let joins = w.pos.iter().all(|v| v.is_finite())
        && (w.pos[2] - z0).abs() < 1e-9
        && (w.pos[0] - start[0]).hypot(w.pos[1] - start[1]) <= join_mm;
    if joins {
        w.print([start[0], start[1], z0])?;
    } else {
        w.travel([start[0], start[1], z0])?;
    }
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
    w.line(&format!("; 機種: {}", s.printer.name_ja))?;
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

    /// `chain_loops` as it was, on a map of lists: the sorted index must chain the same loops,
    /// in the same order, from the same points.
    fn chain_loops_by_map(segments: &[Segment]) -> Vec<Vec<[f64; 2]>> {
        let mut by_key: std::collections::HashMap<(u32, u32), Vec<usize>> = Default::default();
        for (index, seg) in segments.iter().enumerate() {
            by_key.entry(seg.a_key).or_default().push(index);
            by_key.entry(seg.b_key).or_default().push(index);
        }
        let mut used = vec![false; segments.len()];
        let mut loops = Vec::new();
        for first in 0..segments.len() {
            if used[first] {
                continue;
            }
            used[first] = true;
            let seed = segments[first];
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
                let Some(j) = next else { break };
                used[j] = true;
                let seg = segments[j];
                if seg.a_key == current {
                    points.push(seg.b);
                    current = seg.b_key;
                } else {
                    points.push(seg.a);
                    current = seg.a_key;
                }
            }
            if closed {
                points.pop();
                loops.push(points);
            }
        }
        loops
    }

    #[test]
    fn sorted_key_chaining_matches_the_map_of_lists() {
        // Clean slices of a closed mesh, and tangles from a few keys: keys shared by three or
        // more segments, segments with both ends on one key, open chains, repeats.
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let mut sets = Vec::new();
        let ring = |n: u32, offset: u32| -> Vec<Segment> {
            (0..n)
                .map(|i| {
                    let (a, b) = (offset + i, offset + (i + 1) % n);
                    let at = |k: u32| [f64::from(k).cos(), f64::from(k).sin()];
                    Segment {
                        a_key: (a, a + 1),
                        a: at(a),
                        b_key: (b, b + 1),
                        b: at(b),
                    }
                })
                .collect()
        };
        sets.push([ring(40, 0), ring(7, 100), ring(3, 200)].concat());
        for keys in [3u64, 5, 12, 60] {
            let segments: Vec<Segment> = (0..80)
                .map(|_| {
                    let (a, b) = (next(keys) as u32, next(keys) as u32);
                    let (x, y) = (next(1000) as f64 * 0.01, next(1000) as f64 * 0.01);
                    Segment {
                        a_key: (a, a / 2),
                        a: [x, y],
                        b_key: (b, b / 2),
                        b: [y, -x],
                    }
                })
                .collect();
            sets.push(segments);
        }
        let mut shuffled = sets[0].clone();
        for i in (1..shuffled.len()).rev() {
            shuffled.swap(i, next(i as u64 + 1) as usize);
        }
        sets.push(shuffled);
        for (n, segments) in sets.iter().enumerate() {
            let want = chain_loops_by_map(segments);
            assert_eq!(chain_loops(segments), want, "set {n}");
        }
        assert_eq!(chain_loops(&sets[0]).len(), 3);
    }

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

    // -----------------------------------------------------------------------
    // Property sweep over every printer entry: the parsed G-code must obey the
    // vase-mode physics independently of `gcode_verify`.
    // -----------------------------------------------------------------------

    use crate::printer_presets::{PRINTERS, PrinterSpec};

    /// Closed frustum (CCW from above, outward normals) standing on Z = 0.
    fn frustum(sides: usize, r0: f64, r1: f64, height: f64) -> Tree {
        let mut vertices = Vec::new();
        for (radius, z) in [(r0, 0.0), (r1, height)] {
            for i in 0..sides {
                let a = 2.0 * PI * i as f64 / sides as f64;
                vertices.push([radius * a.cos(), radius * a.sin(), z]);
            }
        }
        vertices.push([0.0, 0.0, 0.0]);
        vertices.push([0.0, 0.0, height]);
        let n = sides as u32;
        let (bc, tc) = (2 * n, 2 * n + 1);
        let mut triangles = Vec::new();
        for i in 0..n {
            let j = (i + 1) % n;
            triangles.push([bc, j, i]);
            triangles.push([tc, n + i, n + j]);
            triangles.push([i, j, n + j]);
            triangles.push([i, n + j, n + i]);
        }
        Tree::single(Value::Mesh(std::sync::Arc::new(Mesh {
            vertices,
            triangles,
        })))
    }

    /// The settings the dialog produces after picking `spec` (see `apply_printer`).
    fn settings_for(spec: &'static PrinterSpec) -> GcodeSettings {
        let mut s = GcodeSettings::for_preset(Preset::for_spec(spec));
        s.printer = spec;
        s.bed_mm = spec.bed_mm;
        s.nozzle_c = s.nozzle_c.min(spec.nozzle_c_max);
        s.bed_c = s.bed_c.min(spec.bed_c_max);
        s.speed_mm_s = s.speed_mm_s.min(spec.max_speed_mm_s);
        s.travel_mm_s = s.travel_mm_s.min(spec.max_speed_mm_s);
        s
    }

    #[derive(Clone, Copy, Debug)]
    struct Move {
        g0: bool,
        to: [f64; 3],
        e: Option<f64>,
        feed: f64,
        body: bool,
        after_fan: bool,
    }

    fn word(fields: &[&str], letter: char) -> Option<f64> {
        fields
            .iter()
            .find_map(|f| f.strip_prefix(letter))
            .map(|v| v.parse::<f64>().expect("number"))
    }

    /// Parses motion and the S values of temperature and fan commands.
    fn parse(text: &str) -> (Vec<Move>, Vec<(String, f64)>) {
        let mut moves = Vec::new();
        let mut commands = Vec::new();
        let (mut body, mut fan, mut feed) = (false, false, f64::NAN);
        let mut pos = [f64::NAN; 3];
        for raw in text.lines() {
            match raw {
                ";BODY-START" => body = true,
                ";BODY-END" => body = false,
                _ => {}
            }
            let code = raw.split(';').next().unwrap_or("").trim();
            let fields: Vec<&str> = code.split_whitespace().collect();
            let Some(&head) = fields.first() else {
                continue;
            };
            for value in fields.iter().skip(1) {
                let number = value[1..].parse::<f64>().expect("numeric word");
                assert!(number.is_finite(), "non-finite value in {raw:?}");
            }
            match head {
                "G0" | "G1" => {
                    if let Some(f) = word(&fields, 'F') {
                        feed = f;
                    }
                    for (axis, letter) in ['X', 'Y', 'Z'].into_iter().enumerate() {
                        if let Some(v) = word(&fields, letter) {
                            pos[axis] = v;
                        }
                    }
                    moves.push(Move {
                        g0: head == "G0",
                        to: pos,
                        e: word(&fields, 'E'),
                        feed,
                        body,
                        after_fan: fan,
                    });
                }
                "M106" => {
                    fan = true;
                    commands.push((head.to_string(), word(&fields, 'S').unwrap()));
                }
                "M104" | "M109" | "M140" | "M190" => {
                    commands.push((head.to_string(), word(&fields, 'S').unwrap()));
                }
                _ => {}
            }
        }
        (moves, commands)
    }

    /// Checks every vase-mode invariant on one generated file.
    fn check_vase_physics(s: &GcodeSettings, text: &str, report: &GcodeReport, label: &str) {
        let h = s.layer_height_mm;
        let area = PI * (s.filament_mm / 2.0).powi(2);
        let flat_top = report.flat_layers as f64 * h;
        let top = report.layers as f64 * h;
        let (moves, commands) = parse(text);

        for (cmd, value) in &commands {
            let limit = match cmd.as_str() {
                "M104" | "M109" => s.printer.nozzle_c_max,
                "M140" | "M190" => s.printer.bed_c_max,
                _ => 255.0,
            };
            assert!(
                (0.0..=limit).contains(value),
                "{label}: {cmd} S{value} over {limit}"
            );
        }

        let mut last: Option<[f64; 3]> = None;
        let mut last_e = 0.0;
        let mut first_body_print_z = None;
        let mut spiral_travels = 0;
        let mut spiral_prints = 0;
        let mut ramp_seen = false;
        for m in &moves {
            for axis in 0..3 {
                if m.to[axis].is_nan() {
                    continue; // the end moves name only some axes
                }
                assert!(
                    (0.0..=s.bed_mm[axis]).contains(&m.to[axis]),
                    "{label}: axis {axis} = {} outside bed {:?}",
                    m.to[axis],
                    s.bed_mm
                );
            }
            // Feed rates are mm/min: speed (mm/s) × 60, and within the machine limit.
            let speed = if m.g0 { s.travel_mm_s } else { s.speed_mm_s };
            if m.body {
                assert_eq!(m.feed, (speed * 60.0).round(), "{label}: feed {m:?}");
            }
            assert!(
                m.feed > 0.0 && m.feed <= s.printer.max_speed_mm_s * 60.0,
                "{label}: {m:?}"
            );
            if !m.body {
                if let Some(e) = m.e
                    && m.to.iter().all(|v| v.is_finite())
                    && e >= last_e
                {
                    last_e = e;
                }
                last = Some(m.to);
                continue;
            }
            let prev = last.expect("body starts after the purge line");
            if m.g0 {
                assert!(m.e.is_none(), "{label}: travel extrudes");
                if m.after_fan {
                    spiral_travels += 1;
                }
            } else {
                let e = m.e.expect("print move carries E");
                let de = e - last_e;
                assert!(de >= 0.0, "{label}: E goes backwards at {m:?}");
                let length = (m.to[0] - prev[0]).hypot(m.to[1] - prev[1]);
                let z_mid = (m.to[2] + prev[2]) / 2.0;
                let fraction = if z_mid > flat_top {
                    ((z_mid - flat_top) / h).min(1.0)
                } else {
                    1.0
                };
                // Filament volume = bead cross-section × length.
                let volume = s.line_width_mm * h * fraction * length;
                let tol = 0.002 * s.line_width_mm * h / area + 2e-5;
                assert!(
                    (de * area - volume).abs() <= tol * area,
                    "{label}: ΔE {de} for {length} mm at z {z_mid} (fraction {fraction})"
                );
                if fraction < 0.5 {
                    ramp_seen = true;
                }
                last_e = e;
                first_body_print_z.get_or_insert(m.to[2]);
                if m.after_fan {
                    spiral_prints += 1;
                    // Spiral: Z never drops and climbs at most one ring step per move.
                    let dz = m.to[2] - prev[2];
                    assert!(
                        (-1e-9..=h / MIN_RING_POINTS as f64 + 2e-4).contains(&dz),
                        "{label}: Z jump {dz} at {m:?}"
                    );
                } else {
                    assert!(
                        (m.to[2] - prev[2]).abs() < 1e-9,
                        "{label}: flat layer climbs"
                    );
                    let layer = m.to[2] / h;
                    assert!(
                        (layer - layer.round()).abs() < 1e-3,
                        "{label}: z {}",
                        m.to[2]
                    );
                }
            }
            last = Some(m.to);
        }
        assert_eq!(
            first_body_print_z,
            Some((h * 1e4).round() / 1e4),
            "{label}: first layer"
        );
        assert!(
            (last_e - report.filament_mm).abs() < 1e-5,
            "{label}: total E"
        );
        let grams = report.filament_mm * area * 1.24 / 1000.0;
        assert!(
            (report.filament_grams - grams).abs() < 1e-9,
            "{label}: grams"
        );
        if report.spiral_layers > 0 {
            // One travel onto the first spiral loop; after that the wall is continuous.
            assert_eq!(spiral_travels, 1, "{label}: travel moves inside the spiral");
            assert!(
                spiral_prints > 0 && ramp_seen,
                "{label}: first spiral loop ramp"
            );
            let last_body_z = moves.iter().rfind(|m| m.body).map(|m| m.to[2]).unwrap();
            assert!(
                (last_body_z - top).abs() < 1e-4,
                "{label}: spiral ends at the top"
            );
        }
    }

    #[test]
    fn vase_gcode_obeys_extrusion_z_bed_and_limit_physics_for_every_printer() {
        // Small deterministic generator, so the sweep differs per printer but is repeatable.
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move |n: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((seed >> 33) as usize) % n
        };
        let mut checked = 0;
        for spec in PRINTERS.iter().filter(|p| !p.clay) {
            for round in 0..2 {
                let mut s = settings_for(spec);
                if round == 1 {
                    s.layer_height_mm = [0.1, 0.16, 0.28][next(3)];
                    s.line_width_mm = [0.4, 0.5, 0.62][next(3)];
                    s.filament_mm = [1.75, 2.85][next(2)];
                    s.bottom_layers = [0, 1, 4][next(3)];
                    s.speed_mm_s = s.speed_mm_s.min(25.0 + next(60) as f64);
                }
                s.validate().unwrap_or_else(|e| panic!("{}: {e}", spec.id));
                let reach = (s.bed_mm[0].min(s.bed_mm[1]) / 2.0 - EDGE_MARGIN_MM - 1.0).min(22.0);
                let tree = frustum(40, reach, reach * 0.7, 6.0);
                let (text, report) = generate(std::slice::from_ref(&tree), &s)
                    .unwrap_or_else(|e| panic!("{} round {round}: {e}", spec.id));
                check_vase_physics(&s, &text, &report, &format!("{} round {round}", spec.id));
                checked += 1;
            }
        }
        assert!(checked >= 40, "only {checked} printer runs");
    }

    #[test]
    fn first_spiral_loop_ramps_from_zero_and_later_loops_are_full() {
        let s = GcodeSettings::default();
        let h = s.layer_height_mm;
        assert_eq!(bead_fraction(h, 3.0 * h, h), 1.0); // purge and flat layers
        assert_eq!(bead_fraction(3.0 * h, 3.0 * h, h), 1.0); // on the flat top
        assert!((bead_fraction(3.25 * h, 3.0 * h, h) - 0.25).abs() < 1e-12);
        assert!((bead_fraction(4.0 * h, 3.0 * h, h) - 1.0).abs() < 1e-12);
        assert_eq!(bead_fraction(7.5 * h, 3.0 * h, h), 1.0);
    }

    #[test]
    fn settings_respect_the_selected_printer_limits() {
        let by_id = |id: &str| crate::printer_presets::by_id(id).unwrap();
        // 100 mm/s and 250 ℃ machine: the dialog's generic 300 limits must not pass.
        let slow = by_id("marlin_i3_220");
        let mut s = settings_for(slow);
        assert!(s.validate().is_ok());
        s.speed_mm_s = 150.0;
        assert!(s.validate().unwrap_err().contains("100"));
        s.speed_mm_s = 40.0;
        s.travel_mm_s = 150.0;
        assert!(s.validate().unwrap_err().contains("100"));
        s.travel_mm_s = 100.0;
        s.nozzle_c = 260.0;
        assert!(s.validate().unwrap_err().contains("250"));
        s.nozzle_c = 250.0;
        assert!(s.validate().is_ok());
        // A non-Bambu table entry cannot be given a bed larger than its build volume.
        s.bed_mm[0] = 300.0;
        assert!(s.validate().is_err());
        // The generic Marlin entry keeps its typed-in bed.
        let mut generic = settings_for(by_id(crate::printer_presets::GENERIC_MARLIN_ID));
        generic.bed_mm = [300.0, 300.0, 300.0];
        assert!(generic.validate().is_ok());
        // Clay printers have no heater, fan or purge: vase G-code would be wrong.
        let clay = PRINTERS.iter().find(|p| p.clay).unwrap();
        assert!(settings_for(clay).validate().unwrap_err().contains("粘土"));
    }
}
