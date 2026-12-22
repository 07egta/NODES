//! Pure data model, planning, checking and writing for the G-code node set.
//!
//! This file does not use the rest of the crate, so its maths and writer can be tested
//! on their own. `gcode_nodes.rs` adapts it to graph nodes and uses `gcode.rs` for the
//! slicing and infill that already exist for the vase-mode export.
//!
//! Design: one value, `GcodeJob`, flows through the Gコード nodes. Settings nodes change
//! its `Profile`; slicing fills `slices`; path nodes fill `paths`; the writer walks the
//! paths once and produces moves (print, travel, retract, hop, dwell). The estimate, the
//! safety check and the text writer all consume that same walk.
//!
//! Status: not verified on any printer. Start and end sequences are generic examples.

use std::collections::HashMap;
use std::f64::consts::PI;
use std::fmt::Write as _;

use crate::print_info::bridge_paths::inspect_bridges;

/// Upper bound on stored path points (and slice points), so a graph cannot exhaust memory.
pub const MAX_POINTS: usize = 800_000;
/// Upper bound on the number of paths.
pub const MAX_PATHS: usize = 100_000;
/// Upper bound on the generated text.
pub const MAX_OUTPUT_BYTES: usize = 64 * 1024 * 1024;
/// Upper bound on a start or end script typed by the user.
pub const MAX_SCRIPT_BYTES: usize = 20_000;
const STOPPED: &str = "計算を停止しました。";
const CANCEL_EVERY: usize = 1024;
const PLA_DENSITY_G_PER_CM3: f64 = 1.24;

// ---------------------------------------------------------------------------
// Printer
// ---------------------------------------------------------------------------

use crate::printer_presets::{self as table, PrinterSpec};
pub use crate::printer_presets::{Firmware, Origin, Purge};

/// Legacy preset names. Graphs store the number (0 to 4), which is the table index.
/// Every variant maps to one `PRINTERS` entry, so old files keep their machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Preset {
    #[default]
    BambuA1MiniCorner,
    BambuA1MiniCenter,
    FlashForgeCreator5,
    TronxyMoore1Clay,
    GenericMarlin,
}

impl Preset {
    pub const ALL: [Preset; table::LEGACY_COUNT] = [
        Preset::BambuA1MiniCorner,
        Preset::BambuA1MiniCenter,
        Preset::FlashForgeCreator5,
        Preset::TronxyMoore1Clay,
        Preset::GenericMarlin,
    ];

    /// Preset for a stored number. Any table index is accepted by `printer_presets::by_index`.
    pub fn from_index(index: i64) -> Option<Self> {
        usize::try_from(index)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
    }

    /// The table entry this legacy name stands for.
    pub fn spec(self) -> &'static PrinterSpec {
        let index = Self::ALL.iter().position(|p| *p == self).unwrap_or(0);
        table::by_index(index as i64).unwrap_or(&table::PRINTERS[0])
    }

    pub fn label(self) -> &'static str {
        self.spec().name_ja
    }

    /// Manufacturer-rated build volume in mm for named models.
    pub fn bed(self) -> [f64; 3] {
        self.spec().bed_mm
    }

    pub fn origin(self) -> Origin {
        self.spec().origin
    }

    pub fn is_clay(self) -> bool {
        self.spec().clay
    }

    pub fn is_bambu(self) -> bool {
        self.spec().firmware == Firmware::Bambu
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Printer {
    /// The machine, from the table in `printer_presets`.
    pub spec: &'static PrinterSpec,
    /// Bed size X, Y and the usable height Z, mm.
    pub bed: [f64; 3],
    pub origin: Origin,
    /// False for clay printers: no heater, fan or purge line is written.
    pub heated: bool,
    /// Explicit user confirmation of Marlin ADVANCED_PAUSE_FEATURE on this machine.
    pub m600_confirmed: bool,
    /// Klipper only: write PRINT_START and PRINT_END (the printer.cfg macros) instead of
    /// the explicit sequence. The macro arguments must match the user's configuration.
    pub use_klipper_macros: bool,
    /// Filament diameter, or the cartridge diameter of a clay printer, mm.
    pub filament_d: f64,
    pub nozzle_d: f64,
}

impl Printer {
    pub fn from_preset(preset: Preset) -> Self {
        let mut p = Self::from_spec(preset.spec());
        p.origin = preset.origin();
        p
    }

    /// A printer from a table entry, with that entry's origin and default nozzle.
    pub fn from_spec(spec: &'static PrinterSpec) -> Self {
        let clay = spec.clay;
        Self {
            spec,
            bed: spec.bed_mm,
            origin: spec.origin,
            heated: !clay,
            m600_confirmed: false,
            use_klipper_macros: false,
            filament_d: if clay { 30.0 } else { 1.75 },
            nozzle_d: if clay { 2.0 } else { spec.nozzle_mm_default },
        }
    }

    /// A preset alone cannot establish support for a firmware-dependent command.
    pub fn can_emit_m600(&self) -> bool {
        self.heated && self.spec.id == table::GENERIC_MARLIN_ID && self.m600_confirmed
    }

    /// Machine X, Y = design X, Y plus this offset.
    pub fn offset(&self) -> [f64; 2] {
        match self.origin {
            Origin::Corner => [0.0, 0.0],
            Origin::Center => [self.bed[0] / 2.0, self.bed[1] / 2.0],
        }
    }

    /// Where the middle of the bed is, in design coordinates.
    pub fn bed_center_design(&self) -> [f64; 2] {
        let o = self.offset();
        [self.bed[0] / 2.0 - o[0], self.bed[1] / 2.0 - o[1]]
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.bed.iter().all(|v| in_range(*v, 20.0, 1000.0)) {
            return Err("ベッドの大きさは 20〜1000 mm の範囲にしてください。".into());
        }
        if self.spec.id != table::GENERIC_MARLIN_ID
            && self
                .bed
                .iter()
                .zip(self.spec.bed_mm)
                .any(|(size, rated)| *size > rated)
        {
            return Err("指定のベッドが機種の公表造形範囲を超えています。".into());
        }
        if self.heated == self.spec.clay {
            return Err("機種と加熱設定が一致しません。".into());
        }
        if !in_range(self.filament_d, 1.0, 100.0) {
            return Err("フィラメント（押出筒）の直径は 1〜100 mm にしてください。".into());
        }
        if !in_range(self.nozzle_d, 0.1, 20.0) {
            return Err("ノズル径は 0.1〜20 mm にしてください。".into());
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Profile (settings changed by the setting nodes)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub layer_h: f64,
    pub width: f64,
    /// Flow multiplier in percent.
    pub flow_pct: f64,
    /// True: M83 (relative E). False: M82 (absolute E).
    pub relative_e: bool,
    pub speed_outer: f64,
    pub speed_inner: f64,
    pub speed_travel: f64,
    pub speed_first: f64,
    pub first_layers: u32,
    pub nozzle_c: f64,
    pub bed_c: f64,
    pub fan_pct: f64,
    pub fan_from_layer: u32,
    pub retract_mm: f64,
    pub retract_speed: f64,
    pub retract_min_travel: f64,
    pub hop_mm: f64,
    pub hop_min_travel: f64,
    /// Clay: dwell after a path so the pressure can drop, ms.
    pub pressure_dwell_ms: u32,
    /// Clay: dwell before a path so the clay is flowing, ms.
    pub preflow_dwell_ms: u32,
    /// Safety limit for the volumetric flow, mm³/s. 0 = not checked.
    pub max_flow_mm3_s: f64,
    /// Speed of bridge spans (mm/s). None = same as the normal speed.
    pub bridge_speed: Option<f64>,
    /// Fan of bridge spans (%). None = same as the normal fan.
    pub bridge_fan_pct: Option<f64>,
    /// Arc fitting tolerance, mm. 0 = off. Uses G2/G3, so the firmware must support arcs.
    pub arc_tol_mm: f64,
    /// Leave out X/Y/Z words that equal the last written position (F is already left out
    /// when unchanged).
    pub compact: bool,
    /// No retraction for a travel that crosses no printed wall (outer or inner perimeter).
    pub skip_retract_inside: bool,
}

impl Profile {
    /// Settings for a printer. Temperatures and speeds are capped at the table's limits.
    pub fn for_printer(printer: &Printer) -> Self {
        let mut p = Self::base_for_printer(printer);
        let spec = printer.spec;
        if printer.heated {
            p.nozzle_c = p.nozzle_c.min(spec.nozzle_c_max);
            p.bed_c = p.bed_c.min(spec.bed_c_max);
        }
        if spec.max_speed_mm_s > 0.0 {
            let cap = spec.max_speed_mm_s;
            p.speed_outer = p.speed_outer.min(cap);
            p.speed_inner = p.speed_inner.min(cap);
            p.speed_first = p.speed_first.min(cap);
            p.speed_travel = p.speed_travel.min(cap);
        }
        p
    }

    fn base_for_printer(printer: &Printer) -> Self {
        if printer.spec.clay {
            Self {
                layer_h: 1.0,
                width: 2.4,
                flow_pct: 100.0,
                relative_e: true,
                speed_outer: 20.0,
                speed_inner: 20.0,
                speed_travel: 60.0,
                speed_first: 15.0,
                first_layers: 1,
                nozzle_c: 0.0,
                bed_c: 0.0,
                fan_pct: 0.0,
                fan_from_layer: 0,
                retract_mm: 2.0,
                retract_speed: 10.0,
                retract_min_travel: 5.0,
                hop_mm: 3.0,
                hop_min_travel: 3.0,
                pressure_dwell_ms: 0,
                preflow_dwell_ms: 0,
                max_flow_mm3_s: 0.0,
                bridge_speed: None,
                bridge_fan_pct: None,
                arc_tol_mm: 0.0,
                compact: false,
                skip_retract_inside: false,
            }
        } else {
            Self {
                layer_h: 0.2,
                width: 0.42,
                flow_pct: 100.0,
                relative_e: false,
                speed_outer: 40.0,
                speed_inner: 60.0,
                speed_travel: 150.0,
                speed_first: 20.0,
                first_layers: 1,
                nozzle_c: 220.0,
                bed_c: 60.0,
                fan_pct: 100.0,
                fan_from_layer: 2,
                retract_mm: 0.8,
                retract_speed: 30.0,
                retract_min_travel: 2.0,
                hop_mm: 0.0,
                hop_min_travel: 2.0,
                pressure_dwell_ms: 0,
                preflow_dwell_ms: 0,
                max_flow_mm3_s: 15.0,
                bridge_speed: None,
                bridge_fan_pct: None,
                arc_tol_mm: 0.0,
                compact: false,
                skip_retract_inside: false,
            }
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !in_range(self.layer_h, 0.02, 10.0) {
            return Err("層の高さは 0.02〜10 mm にしてください。".into());
        }
        if !in_range(self.width, 0.1, 20.0) {
            return Err("線幅は 0.1〜20 mm にしてください。".into());
        }
        if !in_range(self.flow_pct, 1.0, 400.0) {
            return Err("流量は 1〜400 % にしてください。".into());
        }
        for (v, name) in [
            (self.speed_outer, "外壁の速度"),
            (self.speed_inner, "内側の速度"),
            (self.speed_first, "1層目の速度"),
        ] {
            if !in_range(v, 1.0, 500.0) {
                return Err(format!("{name}は 1〜500 mm/s にしてください。"));
            }
        }
        if !in_range(self.speed_travel, 5.0, 1000.0) {
            return Err("移動の速度は 5〜1000 mm/s にしてください。".into());
        }
        if !in_range(self.nozzle_c, 0.0, 400.0) || !in_range(self.bed_c, 0.0, 200.0) {
            return Err("温度が範囲外です（ノズル 0〜400 ℃、ベッド 0〜200 ℃）。".into());
        }
        if !in_range(self.fan_pct, 0.0, 100.0) {
            return Err("ファンは 0〜100 % にしてください。".into());
        }
        if !in_range(self.arc_tol_mm, 0.0, 0.5) {
            return Err("円弧の許容誤差は 0〜0.5 mm にしてください。".into());
        }
        if self.bridge_speed.is_some_and(|v| !in_range(v, 1.0, 500.0)) {
            return Err("ブリッジの速度は 1〜500 mm/s にしてください。".into());
        }
        if self
            .bridge_fan_pct
            .is_some_and(|v| !in_range(v, 0.0, 100.0))
        {
            return Err("ブリッジのファンは 0〜100 % にしてください。".into());
        }
        if !in_range(self.retract_mm, 0.0, 30.0)
            || !in_range(self.retract_speed, 1.0, 200.0)
            || !in_range(self.retract_min_travel, 0.0, 500.0)
        {
            return Err("リトラクトの値が範囲外です。".into());
        }
        if !in_range(self.hop_mm, 0.0, 50.0) || !in_range(self.hop_min_travel, 0.0, 500.0) {
            return Err("Zホップの値が範囲外です。".into());
        }
        if !self.max_flow_mm3_s.is_finite() || self.max_flow_mm3_s < 0.0 {
            return Err("最大押出流量は有限の非負値にしてください。".into());
        }
        if self.pressure_dwell_ms > 60_000 || self.preflow_dwell_ms > 60_000 {
            return Err("待ち時間は 60000 ms 以下にしてください。".into());
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Paths
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathKind {
    /// Outermost wall of a loop.
    Outer,
    /// Further walls.
    Inner,
    Infill,
    /// One continuous spiral (vase mode).
    Spiral,
}

impl PathKind {
    /// Position in [`Stats::by_kind`].
    pub fn index(self) -> usize {
        match self {
            PathKind::Outer => 0,
            PathKind::Inner => 1,
            PathKind::Infill => 2,
            PathKind::Spiral => 3,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PathKind::Outer => "外壁",
            PathKind::Inner => "内壁",
            PathKind::Infill => "充填",
            PathKind::Spiral => "らせん",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PathSeg {
    pub pts: Vec<[f64; 3]>,
    pub kind: PathKind,
    pub layer: u32,
    /// Order inside a layer: lower ranks print first. Sorting never crosses ranks.
    pub rank: u8,
    /// A closed path returns to its first point.
    pub closed: bool,
}

impl PathSeg {
    pub fn edge_count(&self) -> usize {
        match self.pts.len() {
            0 | 1 => 0,
            n if self.closed && n > 2 => n,
            n => n - 1,
        }
    }

    pub fn length(&self) -> f64 {
        let mut total = 0.0;
        for i in 0..self.edge_count() {
            if let (Some(a), Some(b)) = (self.pts.get(i), self.pts.get((i + 1) % self.pts.len())) {
                total += dist3(*a, *b);
            }
        }
        total
    }
}

/// One slice of a mesh: closed loops in XY at the top height of the layer.
#[derive(Clone, Debug, PartialEq)]
pub struct Slice {
    pub z_top: f64,
    pub loops: Vec<Vec<[f64; 2]>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScriptMode {
    /// Standard sequence of the printer.
    #[default]
    Auto,
    /// Standard sequence followed by the user's text.
    AutoPlus,
    /// Only the user's text.
    Custom,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Script {
    pub mode: ScriptMode,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorBy {
    #[default]
    Speed,
    Extrusion,
    Layer,
    Kind,
}

impl ColorBy {
    pub fn from_index(i: i64) -> Option<Self> {
        match i {
            0 => Some(Self::Speed),
            1 => Some(Self::Extrusion),
            2 => Some(Self::Layer),
            3 => Some(Self::Kind),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preview {
    pub color_by: ColorBy,
    pub show_travel: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    pub error: bool,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GcodeJob {
    pub printer: Printer,
    pub profile: Profile,
    pub slices: Vec<Slice>,
    pub paths: Vec<PathSeg>,
    pub start: Script,
    pub end: Script,
    pub preview: Option<Preview>,
    /// Result of the last 安全チェック node.
    pub notes: Vec<Issue>,
    /// Requested layer indices (0 = first layer) for filament changes.
    /// Sorted, no duplicates, never contains 0.
    pub color_changes: Vec<u32>,
}

/// Shared error for adding or checking too many filament changes.
fn color_change_limit_error() -> String {
    format!("色替えは {MAX_COLOR_CHANGES} 回までです。回数を減らしてください。")
}

fn origin_label(origin: Origin) -> &'static str {
    match origin {
        Origin::Corner => "角原点",
        Origin::Center => "中心原点",
    }
}

fn firmware_label(firmware: Firmware) -> &'static str {
    match firmware {
        Firmware::Marlin => "Marlin",
        Firmware::Klipper => "Klipper",
        Firmware::Prusa => "Prusa",
        Firmware::Bambu => "Bambu Lab",
        Firmware::RepRapFirmware => "RepRapFirmware",
    }
}

/// Most filament changes one job may hold.
pub const MAX_COLOR_CHANGES: usize = 256;

impl GcodeJob {
    pub fn new(printer: Printer) -> Self {
        let profile = Profile::for_printer(&printer);
        Self {
            printer,
            profile,
            slices: Vec::new(),
            paths: Vec::new(),
            start: Script::default(),
            end: Script::default(),
            preview: None,
            notes: Vec::new(),
            color_changes: Vec::new(),
        }
    }

    /// Adds filament changes at the start of the given layers. Layer 0 is ignored
    /// (a change before anything is printed is just a loading step). On error the
    /// existing changes are left untouched.
    pub fn add_color_changes(&mut self, layers: &[u32]) -> Result<(), String> {
        let mut merged = self.color_changes.clone();
        merged.extend(layers.iter().copied().filter(|&l| l > 0));
        merged.sort_unstable();
        merged.dedup();
        if merged.len() > MAX_COLOR_CHANGES {
            return Err(color_change_limit_error());
        }
        self.color_changes = merged;
        Ok(())
    }

    /// Checks that `other` can be joined after `self` without changing the
    /// meaning of its coordinates, printer commands or extrusion. Settings and
    /// start G-code are taken from the first job, so anything that affects those
    /// must match; purely stylistic settings may differ and are ignored.
    pub fn ensure_join_compatible(&self, other: &GcodeJob) -> Result<(), String> {
        let end = (other.end.mode != ScriptMode::Auto).then_some(&other.end);
        self.ensure_join_compatible_with_end(other, end)
    }

    /// Same as `ensure_join_compatible`, with `other_end` being the end script
    /// that actually replaces the first job's end after joining (`None` when
    /// `other`'s end is Auto or a later job's end wins).
    pub(crate) fn ensure_join_compatible_with_end(
        &self,
        other: &GcodeJob,
        other_end: Option<&Script>,
    ) -> Result<(), String> {
        const EPS: f64 = 1e-9;
        let close = |a: f64, b: f64| (a - b).abs() <= EPS;
        let pa = &self.printer;
        let pb = &other.printer;
        if pa.spec.firmware != pb.spec.firmware {
            return Err(format!(
                "結合する Gコードのファームウェアが一致しません（先: {} / 後: {}）。同じファームウェアのプリンタで作った Gコードだけを結合してください。",
                firmware_label(pa.spec.firmware),
                firmware_label(pb.spec.firmware)
            ));
        }
        if pa.origin != pb.origin {
            let (oa, ob) = (pa.offset(), pb.offset());
            return Err(format!(
                "結合する Gコードの原点オフセットが一致しません（先: {}（{:.1}, {:.1}）/ 後: {}（{:.1}, {:.1}））。座標がずれるため結合できません。同じ原点設定の Gコードだけを結合してください。",
                origin_label(pa.origin),
                oa[0],
                oa[1],
                origin_label(pb.origin),
                ob[0],
                ob[1]
            ));
        }
        if pa.spec.id != pb.spec.id {
            return Err(format!(
                "結合する Gコードの機種が一致しません（先: {} / 後: {}）。同じプリンタ設定で作った Gコードだけを結合してください。",
                pa.spec.name_ja, pb.spec.name_ja
            ));
        }
        if !pa.bed.iter().zip(pb.bed.iter()).all(|(a, b)| close(*a, *b)) {
            return Err(format!(
                "結合する Gコードのベッドの大きさが一致しません（先: {:.1}×{:.1}×{:.1} mm / 後: {:.1}×{:.1}×{:.1} mm）。同じベッド設定の Gコードだけを結合してください。",
                pa.bed[0], pa.bed[1], pa.bed[2], pb.bed[0], pb.bed[1], pb.bed[2]
            ));
        }
        if pa.heated != pb.heated {
            return Err(
                "結合する Gコードの加熱設定（加熱あり／なし）が一致しません。同じプリンタ設定で作った Gコードだけを結合してください。"
                    .into(),
            );
        }
        if pa.m600_confirmed != pb.m600_confirmed {
            let needs_m600 = other.color_changes.iter().any(|&l| l < other.layer_count())
                || other_end.is_some_and(|script| contains_m600(&script.text));
            if needs_m600 && !pa.can_emit_m600() {
                return Err(format!(
                    "結合する Gコードの M600 対応確認が一致しません（先: {} / 後: {}）。後の Gコードは M600 を必要としますが、先のプリンタ設定では M600 を出力できません。同じプリンタ設定で作った Gコードだけを結合してください。",
                    if pa.m600_confirmed {
                        "確認済み"
                    } else {
                        "未確認"
                    },
                    if pb.m600_confirmed {
                        "確認済み"
                    } else {
                        "未確認"
                    },
                ));
            }
        }
        if pa.use_klipper_macros != pb.use_klipper_macros {
            let a_macros = pa.use_klipper_macros && pa.spec.firmware == Firmware::Klipper;
            let b_macros = pb.use_klipper_macros && pb.spec.firmware == Firmware::Klipper;
            let uses_macros = other_end.is_some_and(|script| {
                b_macros
                    && (script.mode == ScriptMode::AutoPlus || contains_klipper_macro(&script.text))
            });
            if uses_macros && !a_macros {
                return Err(
                    "結合する Gコードの Klipper マクロ設定が一致しません（先: マクロなし / 後: マクロあり）。後の終了Gコードは PRINT_END などの Klipper マクロを使いますが、先の設定ではマクロを使いません。同じプリンタ設定で作った Gコードだけを結合してください。"
                        .into(),
                );
            }
        }
        if !close(pa.filament_d, pb.filament_d) {
            return Err(format!(
                "結合する Gコードのフィラメント径が一致しません（先: {} mm / 後: {} mm）。押出量が変わるため結合できません。",
                pa.filament_d, pb.filament_d
            ));
        }
        if !close(pa.nozzle_d, pb.nozzle_d) {
            return Err(format!(
                "結合する Gコードのノズル径が一致しません（先: {} mm / 後: {} mm）。同じノズル設定の Gコードだけを結合してください。",
                pa.nozzle_d, pb.nozzle_d
            ));
        }
        let fa = &self.profile;
        let fb = &other.profile;
        if !close(fa.layer_h, fb.layer_h) {
            return Err(format!(
                "結合する Gコードの層の高さが一致しません（先: {} mm / 後: {} mm）。層の番号と押出量がずれるため結合できません。",
                fa.layer_h, fb.layer_h
            ));
        }
        if !close(fa.width, fb.width) {
            return Err(format!(
                "結合する Gコードの線幅が一致しません（先: {} mm / 後: {} mm）。押出量が変わるため結合できません。",
                fa.width, fb.width
            ));
        }
        if !close(fa.flow_pct, fb.flow_pct) {
            return Err(format!(
                "結合する Gコードの流量が一致しません（先: {} % / 後: {} %）。押出量が変わるため結合できません。",
                fa.flow_pct, fb.flow_pct
            ));
        }
        if !close(fa.nozzle_c, fb.nozzle_c) {
            return Err(format!(
                "結合する Gコードのノズル温度が一致しません（先: {} ℃ / 後: {} ℃）。加熱設定が変わるため結合できません。",
                fa.nozzle_c, fb.nozzle_c
            ));
        }
        if !close(fa.bed_c, fb.bed_c) {
            return Err(format!(
                "結合する Gコードのベッド温度が一致しません（先: {} ℃ / 後: {} ℃）。加熱設定が変わるため結合できません。",
                fa.bed_c, fb.bed_c
            ));
        }
        if !close(fa.max_flow_mm3_s, fb.max_flow_mm3_s) {
            return Err(format!(
                "結合する Gコードの最大押出流量が一致しません（先: {} mm³/s / 後: {} mm³/s）。押出量の上限が変わるため結合できません。",
                fa.max_flow_mm3_s, fb.max_flow_mm3_s
            ));
        }
        if !close(fa.fan_pct, fb.fan_pct) {
            return Err(format!(
                "結合する Gコードのファン設定が一致しません（先: {} % / 後: {} %）。冷却設定が変わるため結合できません。",
                fa.fan_pct, fb.fan_pct
            ));
        }
        if fa.relative_e != fb.relative_e {
            return Err(format!(
                "結合する Gコードの押出モード（相対 E／絶対 E）が一致しません（先: {} / 後: {}）。E の意味が変わるため結合できません。",
                if fa.relative_e {
                    "相対 (M83)"
                } else {
                    "絶対 (M82)"
                },
                if fb.relative_e {
                    "相対 (M83)"
                } else {
                    "絶対 (M82)"
                }
            ));
        }
        Ok(())
    }

    pub fn point_count(&self) -> usize {
        let slice_points: usize = self
            .slices
            .iter()
            .map(|s| s.loops.iter().map(Vec::len).sum::<usize>())
            .sum();
        self.paths
            .iter()
            .map(|p| p.pts.len())
            .sum::<usize>()
            .saturating_add(slice_points)
    }

    pub fn weight(&self) -> usize {
        self.point_count()
            .saturating_add(self.paths.len())
            .saturating_add(1)
    }

    pub fn check_limits(&self) -> Result<(), String> {
        if self.paths.len() > MAX_PATHS {
            return Err(format!(
                "経路の数が上限の {MAX_PATHS} 本を超えました。分割の長さを大きくするか、形状を小さくしてください。"
            ));
        }
        if self.point_count() > MAX_POINTS {
            return Err(format!(
                "経路の点が上限の {MAX_POINTS} 点を超えました。層の高さを大きくするか、サンプル間隔を広げてください。"
            ));
        }
        Ok(())
    }

    pub fn layer_count(&self) -> u32 {
        self.paths
            .iter()
            .map(|p| p.layer)
            .max()
            .map_or(0, |m| m.saturating_add(1))
    }

    fn feed_for(&self, kind: PathKind, layer: u32) -> f64 {
        let p = &self.profile;
        let base = match kind {
            PathKind::Outer | PathKind::Spiral => p.speed_outer,
            PathKind::Inner | PathKind::Infill => p.speed_inner,
        };
        if layer < p.first_layers {
            base.min(p.speed_first)
        } else {
            base
        }
    }

    fn e_per_mm(&self) -> f64 {
        extrusion_e(
            1.0,
            self.profile.width,
            self.profile.layer_h,
            self.printer.filament_d,
        ) * self.profile.flow_pct
            / 100.0
    }

    /// Arc-length ranges (mm, measured from each path's first point) of the bridge spans,
    /// sorted per path. Empty unless a bridge speed or fan is set, so a default job walks
    /// exactly as before.
    fn bridge_arcs(&self, cancel: &dyn Fn() -> bool) -> Result<Vec<Vec<(f64, f64)>>, String> {
        let mut out: Vec<Vec<(f64, f64)>> = vec![Vec::new(); self.paths.len()];
        if self.profile.bridge_speed.is_none() && self.profile.bridge_fan_pct.is_none() {
            return Ok(out);
        }
        let report = inspect_bridges(self, cancel)?;
        let mut cached: Option<(usize, Vec<f64>)> = None;
        for span in &report.spans {
            let Some(path) = self.paths.get(span.path_index) else {
                continue;
            };
            if cached.as_ref().is_none_or(|(i, _)| *i != span.path_index) {
                cached = Some((span.path_index, arc_table(path)));
            }
            let Some((_, cum)) = cached.as_ref() else {
                continue;
            };
            let (Some(&base), Some(a)) = (cum.get(span.first_edge), path.pts.get(span.first_edge))
            else {
                continue;
            };
            let s0 = base + (span.start_mm[0] - a[0]).hypot(span.start_mm[1] - a[1]);
            if let Some(slot) = out.get_mut(span.path_index) {
                slot.push((s0, s0 + span.length_mm));
            }
        }
        for slot in &mut out {
            slot.sort_by(|x, y| x.0.total_cmp(&y.0));
        }
        Ok(out)
    }

    /// Visit every move of the job in print order. This is the one place that decides
    /// where retractions, hops and dwells go.
    pub fn walk(
        &self,
        cancel: &dyn Fn() -> bool,
        visit: &mut dyn FnMut(&Move) -> Result<(), String>,
    ) -> Result<(), String> {
        let p = &self.profile;
        let e_mm = self.e_per_mm();
        let mut cur: Option<[f64; 3]> = None;
        let mut retracted = false;
        let mut last_layer: Option<u32> = None;
        let mut steps = 0usize;
        let bridges = self.bridge_arcs(cancel)?;
        // None = retract every long travel (the option is off, or the grid is too big).
        let walls = if p.skip_retract_inside {
            self.wall_grid(cancel)?
        } else {
            None
        };
        let empty: &[(f64, f64)] = &[];
        for (path_index, path) in self.paths.iter().enumerate() {
            let Some(&first) = path.pts.first() else {
                continue;
            };
            if path.pts.len() < 2 {
                continue;
            }
            steps += 1;
            if steps.is_multiple_of(CANCEL_EVERY) && cancel() {
                return Err(STOPPED.into());
            }
            let kind = path.kind;
            let layer = path.layer;
            let mk = |op: Op, from: [f64; 3], to: [f64; 3], feed: f64, e: f64, hop: bool| Move {
                op,
                from,
                to,
                feed,
                e,
                kind,
                layer,
                hop,
                bridge: false,
            };
            if last_layer != Some(layer) {
                visit(&mk(Op::Layer, first, first, 0.0, 0.0, false))?;
                last_layer = Some(layer);
            }
            match cur {
                None => {
                    if p.hop_mm > 0.0 {
                        let above = [first[0], first[1], first[2] + p.hop_mm];
                        visit(&mk(Op::Travel, above, above, p.speed_travel, 0.0, true))?;
                        visit(&mk(Op::Travel, above, first, p.speed_travel, 0.0, false))?;
                    } else {
                        visit(&mk(Op::Travel, first, first, p.speed_travel, 0.0, false))?;
                    }
                }
                Some(c) => {
                    let d = dist3(c, first);
                    if d > 1e-6 {
                        let long = d >= p.retract_min_travel
                            && walls
                                .as_ref()
                                .is_none_or(|grid| crosses_wall(grid, c, first));
                        if p.retract_mm > 0.0 && long && !retracted {
                            visit(&mk(
                                Op::Retract,
                                c,
                                c,
                                p.retract_speed,
                                -p.retract_mm,
                                false,
                            ))?;
                            retracted = true;
                        }
                        if p.hop_mm > 0.0 && d >= p.hop_min_travel {
                            let top = c[2].max(first[2]) + p.hop_mm;
                            let up = [c[0], c[1], top];
                            let over = [first[0], first[1], top];
                            visit(&mk(Op::Travel, c, up, p.speed_travel, 0.0, true))?;
                            visit(&mk(Op::Travel, up, over, p.speed_travel, 0.0, true))?;
                            visit(&mk(Op::Travel, over, first, p.speed_travel, 0.0, true))?;
                        } else {
                            visit(&mk(Op::Travel, c, first, p.speed_travel, 0.0, false))?;
                        }
                    }
                }
            }
            if retracted {
                visit(&mk(
                    Op::Unretract,
                    first,
                    first,
                    p.retract_speed,
                    p.retract_mm,
                    false,
                ))?;
                retracted = false;
            }
            if p.preflow_dwell_ms > 0 {
                visit(&mk(
                    Op::Dwell(p.preflow_dwell_ms),
                    first,
                    first,
                    0.0,
                    0.0,
                    false,
                ))?;
            }
            let feed = self.feed_for(kind, layer);
            let bridge_feed = p.bridge_speed.unwrap_or(feed);
            let ranges = bridges.get(path_index).map_or(empty, Vec::as_slice);
            let mut cursor = 0usize;
            let mut arc = 0.0_f64;
            let n = path.pts.len();
            let mut at = first;
            for i in 0..path.edge_count() {
                let Some(&to) = path.pts.get((i + 1) % n) else {
                    break;
                };
                let len = dist3(at, to);
                let (c0, c1) = (arc, arc + len);
                arc = c1;
                if len > 1e-9 {
                    for (t0, t1, bridge) in bridge_pieces(ranges, &mut cursor, c0, c1) {
                        let from = if t0 <= 0.0 { at } else { lerp3(at, to, t0) };
                        let end = if t1 >= 1.0 { to } else { lerp3(at, to, t1) };
                        let piece = dist3(from, end);
                        if piece > 1e-9 {
                            let feed_here = if bridge { bridge_feed } else { feed };
                            let mut mv = mk(Op::Print, from, end, feed_here, piece * e_mm, false);
                            mv.bridge = bridge;
                            visit(&mv)?;
                        }
                    }
                }
                at = to;
                steps += 1;
                if steps.is_multiple_of(CANCEL_EVERY) && cancel() {
                    return Err(STOPPED.into());
                }
            }
            cur = Some(at);
            if p.pressure_dwell_ms > 0 {
                visit(&mk(Op::Dwell(p.pressure_dwell_ms), at, at, 0.0, 0.0, false))?;
            }
        }
        Ok(())
    }
}

/// Cumulative arc length at each point of a path: entry k is the length up to point k.
fn arc_table(path: &PathSeg) -> Vec<f64> {
    let mut cum = vec![0.0];
    let mut total = 0.0;
    let n = path.pts.len();
    for i in 0..path.edge_count() {
        let (Some(&a), Some(&b)) = (path.pts.get(i), path.pts.get((i + 1) % n)) else {
            break;
        };
        total += dist3(a, b);
        cum.push(total);
    }
    cum
}

fn lerp3(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Splits the edge that runs from arc length `c0` to `c1` where it enters or leaves a
/// bridge range. Returns (start, end, bridge) as fractions of the edge. `ranges` is sorted
/// and disjoint; `cursor` only moves forward, so one path is scanned in linear time.
fn bridge_pieces(
    ranges: &[(f64, f64)],
    cursor: &mut usize,
    c0: f64,
    c1: f64,
) -> Vec<(f64, f64, bool)> {
    while ranges.get(*cursor).is_some_and(|r| r.1 <= c0) {
        *cursor += 1;
    }
    let start = *cursor;
    let overlapping = ranges.get(start..).unwrap_or(&[]);
    let mut cuts = vec![c0, c1];
    for &(s, e) in overlapping.iter().take_while(|r| r.0 < c1) {
        cuts.extend([s, e].into_iter().filter(|v| *v > c0 && *v < c1));
    }
    cuts.sort_by(f64::total_cmp);
    cuts.dedup();
    let span = c1 - c0;
    cuts.windows(2)
        .filter(|w| w[1] > w[0])
        .map(|w| {
            let mid = (w[0] + w[1]) / 2.0;
            let bridge = overlapping
                .iter()
                .take_while(|r| r.0 < c1)
                .any(|r| r.0 <= mid && mid <= r.1);
            ((w[0] - c0) / span, (w[1] - c0) / span, bridge)
        })
        .collect()
}

/// Decides whether the fan must change before a move. `want` is true for a print inside
/// a bridge while the normal fan is on. Returns the M106 value to write, and updates `active`.
pub fn bridge_fan_switch(
    active: &mut bool,
    want: bool,
    normal: f64,
    bridge: Option<f64>,
) -> Option<f64> {
    let want = want && bridge.is_some();
    if want == *active {
        return None;
    }
    *active = want;
    Some(match (want, bridge) {
        (true, Some(value)) => value,
        _ => normal,
    })
}

impl GcodeJob {
    /// Highest printed outer or inner perimeter height per grid cell. `None` when the
    /// grid would be too large; the caller then retracts as before.
    fn wall_grid(&self, cancel: &dyn Fn() -> bool) -> Result<Option<WallGrid>, String> {
        let mut grid: WallGrid = HashMap::new();
        for (k, path) in self.paths.iter().enumerate() {
            if k.is_multiple_of(CANCEL_EVERY) && cancel() {
                return Err(STOPPED.into());
            }
            if !matches!(path.kind, PathKind::Outer | PathKind::Inner) {
                continue;
            }
            let n = path.pts.len();
            for i in 0..path.edge_count() {
                let (Some(&a), Some(&b)) = (path.pts.get(i), path.pts.get((i + 1) % n)) else {
                    continue;
                };
                if !mark_segment(&mut grid, a, b) {
                    return Ok(None);
                }
            }
        }
        Ok(Some(grid))
    }
}

/// Visit every grid cell the XY segment passes through, with the parameter range
/// `[t0, t1]` spent in that cell. Cells are found by grid traversal, not sampling, so a
/// short diagonal crossing cannot skip a cell. Returns false if `limit` cells are exceeded.
fn for_segment_cells(
    from: [f64; 2],
    to: [f64; 2],
    limit: usize,
    mut visit: impl FnMut((i32, i32), f64, f64) -> bool,
) -> bool {
    if !from
        .iter()
        .chain(to.iter())
        .all(|v| v.is_finite() && v.abs() < 1e7)
    {
        return true;
    }
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let mut cx = cell_axis(from[0]);
    let mut cy = cell_axis(from[1]);
    let (sx, sy) = (
        if dx > 0.0 {
            1
        } else if dx < 0.0 {
            -1
        } else {
            0
        },
        if dy > 0.0 {
            1
        } else if dy < 0.0 {
            -1
        } else {
            0
        },
    );
    let mut t0 = 0.0;
    let mut visited = 0usize;
    loop {
        let tx = axis_crossing_t(from[0], dx, cx, sx);
        let ty = axis_crossing_t(from[1], dy, cy, sy);
        let next = tx.min(ty);
        let t1 = next.min(1.0).max(t0);
        debug_assert!((0.0..=1.0).contains(&t0));
        debug_assert!(t0 <= t1 && t1 <= 1.0);
        visited += 1;
        if visited > limit {
            return false;
        }
        if !visit((cx, cy), t0, t1) {
            return true;
        }
        if next >= 1.0 {
            break;
        }
        let corner = tx.is_finite()
            && ty.is_finite()
            && (tx - ty).abs() <= GRID_CORNER_T_EPS * tx.abs().max(ty.abs()).max(1.0);
        if corner {
            // The segment passes through a grid corner, up to rounding. Include both
            // side cells so a wall and a travel crossing the same corner share a cell,
            // even when their exact paths differ by rounding error.
            let (lo, hi) = if tx <= ty { (tx, ty) } else { (ty, tx) };
            let lo = lo.min(1.0).max(t0);
            let hi = hi.min(1.0).max(lo);
            debug_assert!(t0 <= lo && lo <= hi && hi <= 1.0);
            for key in [(cx.saturating_add(sx), cy), (cx, cy.saturating_add(sy))] {
                visited += 1;
                if visited > limit {
                    return false;
                }
                if !visit(key, lo, hi) {
                    return true;
                }
            }
            if hi >= 1.0 {
                break;
            }
            t0 = hi;
            cx = cx.saturating_add(sx);
            cy = cy.saturating_add(sy);
        } else if tx < ty {
            t0 = next.clamp(0.0, 1.0);
            cx = cx.saturating_add(sx);
        } else {
            t0 = next.clamp(0.0, 1.0);
            cy = cy.saturating_add(sy);
        }
    }
    let end = cell(to[0], to[1]);
    if (cx, cy) != end {
        visited += 1;
        if visited > limit {
            return false;
        }
        if !visit(end, 1.0, 1.0) {
            return true;
        }
    }
    true
}

/// Register every cell a printed segment passes through with its highest Z there.
/// Returns false when the grid grows past `MAX_GRID_CELLS`.
fn mark_segment(grid: &mut WallGrid, from: [f64; 3], to: [f64; 3]) -> bool {
    if !from
        .iter()
        .chain(to.iter())
        .all(|v| v.is_finite() && v.abs() < 1e7)
    {
        return true;
    }
    let dz = to[2] - from[2];
    let mut full = false;
    let walked = for_segment_cells(
        [from[0], from[1]],
        [to[0], to[1]],
        MAX_GRID_CELLS,
        |key, t0, t1| {
            let z = (from[2] + dz * t0).max(from[2] + dz * t1);
            let entry = grid.entry(key).or_insert(f64::NEG_INFINITY);
            if z > *entry {
                *entry = z;
            }
            if grid.len() > MAX_GRID_CELLS {
                full = true;
            }
            !full
        },
    );
    walked && !full
}

/// True when a straight travel passes over a printed wall at about its own height.
/// The start and end 3 mm of the travel are ignored, in both the walk and the check.
fn crosses_wall(grid: &WallGrid, from: [f64; 3], to: [f64; 3]) -> bool {
    if grid.is_empty()
        || !from
            .iter()
            .chain(to.iter())
            .all(|v| v.is_finite() && v.abs() < 1e7)
    {
        return false;
    }
    let xy = (to[0] - from[0]).hypot(to[1] - from[1]);
    let margin = 1.5 * GRID_CELL_MM;
    if xy < 2.0 * margin {
        return false;
    }
    let t_in = margin / xy;
    let t_out = 1.0 - t_in;
    let dz = to[2] - from[2];
    let mut hit = false;
    let complete = for_segment_cells(
        [from[0], from[1]],
        [to[0], to[1]],
        MAX_TRAVEL_CELLS,
        |key, t0, t1| {
            let a = t0.max(t_in);
            let b = t1.min(t_out);
            if a > b {
                return true;
            }
            let z = (from[2] + dz * a).min(from[2] + dz * b);
            if grid.get(&key).is_some_and(|top| *top >= z - 0.05) {
                hit = true;
                return false;
            }
            true
        },
    );
    // A travel too long to walk exhaustively is treated conservatively as crossing.
    hit || !complete
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Print,
    Travel,
    Retract,
    Unretract,
    Dwell(u32),
    /// Start of a new layer (a comment, and the fan switch).
    Layer,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    pub op: Op,
    pub from: [f64; 3],
    pub to: [f64; 3],
    /// mm/s
    pub feed: f64,
    /// Filament length, mm. Negative for a retraction.
    pub e: f64,
    pub kind: PathKind,
    pub layer: u32,
    /// A travel at lifted height (Z hop).
    pub hop: bool,
    /// A print inside a detected bridge span (see `bridge_paths`).
    pub bridge: bool,
}

// ---------------------------------------------------------------------------
// Extrusion
// ---------------------------------------------------------------------------

/// Filament length for a line of `len` mm: E = len·w·h / (π(d/2)²).
pub fn extrusion_e(len: f64, width: f64, height: f64, filament_d: f64) -> f64 {
    let area = PI * (filament_d / 2.0).powi(2);
    if area > 0.0 {
        len * width * height / area
    } else {
        0.0
    }
}

// ---------------------------------------------------------------------------
// Estimate
// ---------------------------------------------------------------------------

/// Time and extruded length of one kind of path. Travel, retraction and dwell time is
/// counted under the kind of the path it leads to, so the kinds add up to the totals.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct KindTotal {
    pub seconds: f64,
    /// Printed (extruded) path length, mm.
    pub mm: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub seconds: f64,
    /// Per path kind, in [`PathKind::index`] order.
    pub by_kind: [KindTotal; 4],
    pub filament_mm: f64,
    /// Material volume, cm³.
    pub volume_cm3: f64,
    /// Mass for PLA at 1.24 g/cm³; meaningless for clay.
    pub grams: f64,
    pub print_mm: f64,
    pub travel_mm: f64,
    pub layers: u32,
    pub retractions: usize,
    /// Number of M600 filament changes. The time they take (heating, manual swap) is not counted.
    pub color_changes: usize,
    pub low: [f64; 3],
    pub high: [f64; 3],
}

impl GcodeJob {
    pub fn stats(&self, cancel: &dyn Fn() -> bool) -> Result<Stats, String> {
        let mut s = Stats {
            low: [f64::INFINITY; 3],
            high: [f64::NEG_INFINITY; 3],
            layers: self.layer_count(),
            color_changes: self.color_changes.len(),
            ..Stats::default()
        };
        self.walk(cancel, &mut |m| {
            let kind = m.kind.index();
            let mut dt = 0.0;
            match m.op {
                Op::Print => {
                    let len = dist3(m.from, m.to);
                    s.print_mm += len;
                    s.by_kind[kind].mm += len;
                    s.filament_mm += m.e;
                    if m.feed > 0.0 {
                        dt = len / m.feed;
                    }
                    for axis in 0..3 {
                        s.low[axis] = s.low[axis].min(m.to[axis]).min(m.from[axis]);
                        s.high[axis] = s.high[axis].max(m.to[axis]).max(m.from[axis]);
                    }
                }
                Op::Travel => {
                    let len = dist3(m.from, m.to);
                    s.travel_mm += len;
                    if m.feed > 0.0 {
                        dt = len / m.feed;
                    }
                }
                Op::Retract | Op::Unretract => {
                    s.retractions += usize::from(m.op == Op::Retract);
                    if m.feed > 0.0 {
                        dt = m.e.abs() / m.feed;
                    }
                }
                Op::Dwell(ms) => dt = f64::from(ms) / 1000.0,
                Op::Layer => {}
            }
            s.seconds += dt;
            s.by_kind[kind].seconds += dt;
            Ok(())
        })?;
        let area = PI * (self.printer.filament_d / 2.0).powi(2);
        s.volume_cm3 = s.filament_mm * area / 1000.0;
        s.grams = s.volume_cm3 * PLA_DENSITY_G_PER_CM3;
        if !s.low.iter().chain(s.high.iter()).all(|v| v.is_finite()) {
            s.low = [0.0; 3];
            s.high = [0.0; 3];
        }
        Ok(s)
    }
}

/// Evenly spaced layers for a colour gradient: `count` changes, the first at `from`
/// and the last at `to` (0-based layer indices). One change goes at `from`.
pub fn gradient_layers(from: u32, to: u32, count: u32) -> Result<Vec<u32>, String> {
    if count == 0 || count as usize > MAX_COLOR_CHANGES {
        return Err(format!(
            "色替えの回数は 1〜{MAX_COLOR_CHANGES} にしてください。"
        ));
    }
    if to < from {
        return Err("終わりの層は、はじめの層以上にしてください。".into());
    }
    if count == 1 {
        return Ok(vec![from]);
    }
    let span = f64::from(to - from);
    let steps = f64::from(count - 1);
    let mut out: Vec<u32> = (0..count)
        .map(|k| from + (span * f64::from(k) / steps).round() as u32)
        .collect();
    out.dedup();
    Ok(out)
}

// ---------------------------------------------------------------------------
// Safety check
// ---------------------------------------------------------------------------

const GRID_CELL_MM: f64 = 2.0;
const MAX_GRID_CELLS: usize = 2_000_000;
/// Maximum grid cells one travel check may visit.
const MAX_TRAVEL_CELLS: usize = 4096;
/// Crossing-time tolerance for treating two axis crossings as one grid corner.
const GRID_CORNER_T_EPS: f64 = 1e-9;
/// Highest printed outer or inner wall height per grid cell.
type WallGrid = HashMap<(i32, i32), f64>;

fn cell_axis(v: f64) -> i32 {
    (v / GRID_CELL_MM).floor().clamp(-1e9, 1e9) as i32
}

/// Parameter at which an axis leaves `cell` in `step` direction, computed directly from
/// the segment origin so repeated additions do not accumulate rounding drift.
fn axis_crossing_t(from: f64, delta: f64, cell: i32, step: i32) -> f64 {
    if step == 0 {
        return f64::INFINITY;
    }
    let boundary = if step > 0 {
        (f64::from(cell) + 1.0) * GRID_CELL_MM
    } else {
        f64::from(cell) * GRID_CELL_MM
    };
    (boundary - from) / delta
}

fn cell(x: f64, y: f64) -> (i32, i32) {
    (cell_axis(x), cell_axis(y))
}

impl GcodeJob {
    /// Look for things that can damage a print or the printer. Messages are Japanese.
    pub fn check(&self, cancel: &dyn Fn() -> bool) -> Result<Vec<Issue>, String> {
        let mut out: Vec<Issue> = Vec::new();
        let mut push = |error: bool, text: String| out.push(Issue { error, text });
        let pr = &self.printer;
        let pf = &self.profile;
        if cancel() {
            return Err(STOPPED.into());
        }
        self.check_limits()?;
        if self.color_changes.len() > MAX_COLOR_CHANGES {
            push(true, color_change_limit_error());
        }
        if self.paths.is_empty() {
            push(
                true,
                "経路がありません。輪切り → 等高線パス（またはらせん連続Z）をつないでください。"
                    .into(),
            );
            return Ok(out);
        }
        if let Err(e) = pr.validate().and_then(|()| pf.validate()) {
            push(true, e);
            return Ok(out);
        }

        for script in [&self.start, &self.end] {
            if script.mode != ScriptMode::Auto {
                if let Err(e) = validate_script(&script.text) {
                    push(true, e);
                } else if !pr.can_emit_m600() && contains_m600(&script.text) {
                    push(
                        true,
                        "開始・終了スクリプトのM600は、対応確認済みMarlin汎用機のみ許可されます。"
                            .into(),
                    );
                }
            }
        }

        if !self.color_changes.is_empty() {
            let layer_count = self.layer_count();
            if self.color_changes.iter().any(|&l| l < layer_count) && !pr.can_emit_m600() {
                push(
                    true,
                    "色替えは M600 対応を確認した Marlin 汎用機でのみ書き出せます。プリンタ設定の確認項目を有効にするか、色替えを外してスライサーで設定してください。".into(),
                );
            }
            if self.color_changes.iter().any(|&l| l >= layer_count) {
                push(
                    false,
                    format!(
                        "色替えの層が全 {layer_count} 層より後にあります。その色替えは書き出されません。"
                    ),
                );
            }
        }

        // Non-finite or absurd coordinates.
        let mut bad = 0usize;
        let mut first_bad: Option<(u32, usize)> = None;
        let off = pr.offset();
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        for (pi, path) in self.paths.iter().enumerate() {
            if pi % 256 == 0 && cancel() {
                return Err(STOPPED.into());
            }
            for p in &path.pts {
                if !p.iter().all(|v| v.is_finite() && v.abs() < 1e7) {
                    bad += 1;
                    first_bad.get_or_insert((path.layer, pi));
                    continue;
                }
                let m = [p[0] + off[0], p[1] + off[1], p[2]];
                for axis in 0..3 {
                    low[axis] = low[axis].min(m[axis]);
                    high[axis] = high[axis].max(m[axis]);
                }
            }
        }
        if first_bad.is_none() && !low[0].is_finite() {
            push(true, "経路に点がありません。".into());
            return Ok(out);
        }
        if let Some((layer, index)) = first_bad {
            push(
                true,
                format!(
                    "数値でない座標または極端に大きい座標が {bad} 点あります（層 {} の経路 {} が最初）。",
                    u64::from(layer) + 1,
                    index + 1
                ),
            );
            return Ok(out);
        }

        // Outside the bed (machine coordinates).
        let axes = ["X", "Y", "Z"];
        for axis in 0..3 {
            let (lo, hi) = (low[axis], high[axis]);
            let size = pr.bed[axis];
            if lo < -0.001 || hi > size + 0.001 {
                push(
                    true,
                    format!(
                        "{} が {:.1}〜{:.1} mm で、ベッド（0〜{:.0} mm）の外に出ます。配置を見直してください。",
                        axes[axis], lo, hi, size
                    ),
                );
            }
        }

        // Over-extrusion and flow.
        if pf.width > pr.nozzle_d * 2.5 {
            push(
                true,
                format!(
                    "線幅 {:.2} mm がノズル径 {:.2} mm の 2.5 倍を超えています（過押出）。",
                    pf.width, pr.nozzle_d
                ),
            );
        } else if pf.width < pr.nozzle_d * 0.5 {
            push(
                false,
                format!(
                    "線幅 {:.2} mm がノズル径 {:.2} mm の半分未満です（押出不足で線が切れることがあります）。",
                    pf.width, pr.nozzle_d
                ),
            );
        }
        if pf.layer_h > pr.nozzle_d * 0.8 {
            push(
                true,
                format!(
                    "層の高さ {:.2} mm がノズル径 {:.2} mm の 80 % を超えています（過押出）。",
                    pf.layer_h, pr.nozzle_d
                ),
            );
        }
        if pf.flow_pct > 150.0 {
            push(
                true,
                format!(
                    "流量 {:.0} % は多すぎます（150 % 以下にしてください）。",
                    pf.flow_pct
                ),
            );
        } else if pf.flow_pct < 50.0 {
            push(false, format!("流量 {:.0} % は少なめです。", pf.flow_pct));
        }
        if pf.max_flow_mm3_s > 0.0 {
            let fastest = pf.speed_outer.max(pf.speed_inner);
            let flow = pf.width * pf.layer_h * fastest * pf.flow_pct / 100.0;
            if flow > pf.max_flow_mm3_s * 1.5 {
                push(
                    true,
                    format!(
                        "最大の押出流量が {flow:.1} mm³/s で、目安の上限 {:.0} mm³/s を大きく超えます。速度を下げてください。",
                        pf.max_flow_mm3_s
                    ),
                );
            } else if flow > pf.max_flow_mm3_s {
                push(
                    false,
                    format!(
                        "最大の押出流量が {flow:.1} mm³/s で、目安の上限 {:.0} mm³/s を超えます。",
                        pf.max_flow_mm3_s
                    ),
                );
            }
        }
        let max_nozzle_c = pr.spec.nozzle_c_max;
        let max_bed_c = pr.spec.bed_c_max;
        if pr.heated && (pf.nozzle_c > max_nozzle_c || pf.bed_c > max_bed_c) {
            push(
                true,
                format!(
                    "温度が高すぎます（ノズル {max_nozzle_c:.0} ℃・ベッド {max_bed_c:.0} ℃ まで）。"
                ),
            );
        }
        if !pr.heated && (pf.nozzle_c != 0.0 || pf.bed_c != 0.0) {
            push(true, "非加熱機種には加熱温度を指定できません。".into());
        }
        let max_print = pr.spec.max_speed_mm_s;
        let max_travel = pr.spec.max_speed_mm_s;
        if pf.speed_outer.max(pf.speed_inner).max(pf.speed_first) > max_print
            || pf.speed_travel > max_travel
        {
            push(true, "設定された機種の速度上限を超えています。".into());
        }
        if pr.heated && pf.nozzle_c < 150.0 {
            push(true, "ノズル温度が 150 ℃ 未満では押し出せません。".into());
        }

        // Travel through printed area, and steep slopes.
        let mut printed: WallGrid = HashMap::new();
        let mut cells_full = false;
        let mut crossings: HashMap<u32, usize> = HashMap::new();
        let mut steep = 0usize;
        let mut first_steep: Option<(u32, [f64; 3])> = None;
        let mut has_print = false;
        let mut invalid_move = false;
        self.walk(cancel, &mut |m| {
            if matches!(m.op, Op::Travel | Op::Print) {
                for p in [m.from, m.to] {
                    let machine = [p[0] + off[0], p[1] + off[1], p[2]];
                    if machine
                        .iter()
                        .zip(pr.bed)
                        .any(|(v, size)| !in_range(*v, 0.0, size))
                    {
                        invalid_move = true;
                    }
                }
            }
            match m.op {
                Op::Print => {
                    has_print = true;
                    let dxy = (m.to[0] - m.from[0]).hypot(m.to[1] - m.from[1]);
                    let dz = (m.to[2] - m.from[2]).abs();
                    if dxy > 0.01 && dz / dxy > 1.0 {
                        steep += 1;
                        first_steep.get_or_insert((m.layer, m.to));
                    }
                    if !cells_full && !mark_segment(&mut printed, m.from, m.to) {
                        cells_full = true;
                    }
                }
                Op::Travel if !m.hop && crosses_wall(&printed, m.from, m.to) => {
                    *crossings.entry(m.layer).or_insert(0) += 1;
                }
                _ => {}
            }
            Ok(())
        })?;
        if invalid_move {
            push(
                true,
                "生成された移動（Zホップを含む）がベッド範囲外です。".into(),
            );
        }
        if !has_print {
            push(true, "有効な押出経路がありません。".into());
        }
        if !crossings.is_empty() {
            let total: usize = crossings.values().sum();
            let first = crossings.keys().min().copied().unwrap_or(0);
            push(
                false,
                format!(
                    "印刷済みの部分を横切る移動が {total} 回あります（最初は層 {}）。Zホップを入れるか、経路の並び替えを見直してください。",
                    u64::from(first) + 1
                ),
            );
        }
        if cells_full {
            push(
                false,
                "経路が多いため、横切り移動の確認を一部省略しました。".into(),
            );
        }
        if let Some((layer, at)) = first_steep {
            push(
                false,
                format!(
                    "傾斜が 45° を超える部分が {steep} か所あります（層 {}、X {:.1} Y {:.1}）。ノズルが印刷物に当たる恐れがあります。",
                    u64::from(layer) + 1,
                    at[0],
                    at[1]
                ),
            );
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// Writer
// ---------------------------------------------------------------------------

struct Text {
    out: String,
}

impl Text {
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
}

/// Klipper macro lines written when `use_klipper_macros` is set.
pub(crate) const PRINT_START_LINE: &str =
    "PRINT_START ; printer.cfg の PRINT_START マクロ（引数は設定に合わせてください）";
pub(crate) const PRINT_END_LINE: &str =
    "PRINT_END ; printer.cfg の PRINT_END マクロ（引数は設定に合わせてください）";

/// Purge line in machine coordinates: (start X, end X, Y), mm. Used by the writer and the
/// read-back check, so both agree on where the line is.
pub(crate) fn purge_span(pr: &Printer) -> (f64, f64, f64) {
    let p = pr.spec.purge.unwrap_or(table::Purge {
        x: 10.0,
        y: 4.0,
        length_mm: 120.0,
    });
    let x0 = p.x.max(0.0).min(pr.bed[0]);
    // Keep 5 mm from the far edge so the nozzle does not run into the wall.
    let x1 = (x0 + p.length_mm).min(pr.bed[0] - 5.0).max(x0);
    let y = p.y.max(0.0).min(pr.bed[1]);
    (x0, x1, y)
}

/// The bed-levelling command for a machine, or None when the machine does it itself.
pub(crate) fn leveling_command(spec: &PrinterSpec) -> Option<&'static str> {
    if !spec.has_auto_leveling {
        return None;
    }
    let cmd = match (spec.leveling_cmd, spec.firmware) {
        (Some(cmd), _) => cmd,
        (None, Firmware::Marlin) => "G29",
        (None, Firmware::Klipper) => "BED_MESH_CALIBRATE",
        (None, Firmware::Prusa) => "G80",
        (None, Firmware::RepRapFirmware) => "G32",
        (None, Firmware::Bambu) => return None,
    };
    table::is_safe_command(cmd).then_some(cmd)
}

/// Start sequence: heat (bed and nozzle start together, then wait), home, level, and leave
/// the heaters running for the purge that follows. Klipper with macros uses PRINT_START.
fn write_start_sequence(
    t: &mut Text,
    pr: &Printer,
    pf: &Profile,
    macros: bool,
) -> Result<(), String> {
    t.line("G21 ; 単位は mm")?;
    t.line("G90 ; 座標は絶対値")?;
    if macros {
        t.line(PRINT_START_LINE)?;
        return Ok(());
    }
    if pr.heated {
        t.line(&format!("M140 S{:.0} ; ベッドを加熱（待たない）", pf.bed_c))?;
        t.line(&format!(
            "M104 S{:.0} ; ノズルを加熱（待たない）",
            pf.nozzle_c
        ))?;
        t.line("M107 ; ファン停止")?;
        t.line(&format!("M190 S{:.0} ; ベッドの温度を待つ", pf.bed_c))?;
        t.line(&format!("M109 S{:.0} ; ノズルの温度を待つ", pf.nozzle_c))?;
    }
    t.line("G28 ; 全軸をホーム")?;
    if let Some(cmd) = leveling_command(pr.spec) {
        t.line(&format!("{cmd} ; ベッドのレベリング"))?;
    }
    Ok(())
}

/// Reject user script text that could break the file. Only printable text, bounded.
/// Detect explicit M600 commands, including lower-case, leading zeroes and
/// numbered lines. This is not a general G-code interpreter or safety proof.
pub(crate) fn contains_m600(text: &str) -> bool {
    text.split(['\r', '\n']).any(|line| {
        let mut comment_depth = 0usize;
        let mut bytes = line.as_bytes().iter().copied().peekable();
        while let Some(b) = bytes.next() {
            if b == b';' && comment_depth == 0 {
                break;
            }
            if b == b'(' {
                comment_depth = comment_depth.saturating_add(1);
                continue;
            }
            if b == b')' {
                comment_depth = comment_depth.saturating_sub(1);
                continue;
            }
            if comment_depth != 0 || !b.eq_ignore_ascii_case(&b'M') {
                continue;
            }
            while bytes.peek().is_some_and(u8::is_ascii_whitespace) {
                bytes.next();
            }
            let mut value = 0u32;
            let mut digits = 0usize;
            while bytes.peek().is_some_and(u8::is_ascii_digit) {
                if let Some(digit) = bytes.next() {
                    value = value
                        .saturating_mul(10)
                        .saturating_add(u32::from(digit - b'0'));
                    digits += 1;
                }
            }
            if digits > 0 && value == 600 {
                return true;
            }
        }
        false
    })
}

/// Detect explicit Klipper PRINT_START / PRINT_END macro commands, ignoring comments.
pub(crate) fn contains_klipper_macro(text: &str) -> bool {
    text.split(['\r', '\n']).any(|line| {
        let mut comment_depth = 0usize;
        let bytes = line.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b';' && comment_depth == 0 {
                break;
            }
            if b == b'(' {
                comment_depth = comment_depth.saturating_add(1);
                i += 1;
                continue;
            }
            if b == b')' {
                comment_depth = comment_depth.saturating_sub(1);
                i += 1;
                continue;
            }
            if comment_depth == 0 && (b.is_ascii_alphanumeric() || b == b'_') {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let word = &line[start..i];
                if word.eq_ignore_ascii_case("PRINT_START")
                    || word.eq_ignore_ascii_case("PRINT_END")
                {
                    return true;
                }
                continue;
            }
            i += 1;
        }
        false
    })
}

pub fn validate_script(text: &str) -> Result<(), String> {
    if text.len() > MAX_SCRIPT_BYTES {
        return Err(format!(
            "Gコードの文章が長すぎます（{MAX_SCRIPT_BYTES} バイトまで）。"
        ));
    }
    if text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t' && c != '\r')
    {
        return Err("Gコードの文章に使えない制御文字があります。".into());
    }
    if text.lines().any(|l| l.len() > 300) {
        return Err("Gコードの1行が長すぎます（300 バイトまで）。".into());
    }
    Ok(())
}

fn push_script(t: &mut Text, text: &str) -> Result<(), String> {
    for line in text.lines() {
        t.line(line.trim_end())?;
    }
    Ok(())
}

/// Writes the body of the file from the walk. Keeps the modal state (E total, feed,
/// fan, last position) that the text depends on. Print moves are held until their run
/// ends so that consecutive ones can be fitted with arcs.
struct Body<'a> {
    t: Text,
    job: &'a GcodeJob,
    off: [f64; 2],
    next_change: usize,
    fan_on: bool,
    e_abs: f64,
    feed_last: f64,
    top_z: f64,
    last: [f64; 3],
    /// Last position written, as integer keys (X/Y in 0.001 mm, Z in 0.0001 mm).
    emitted: Option<[i64; 3]>,
    /// Print moves waiting for the end of their run.
    run: Vec<Move>,
    fan_value: f64,
    bridge_fan: Option<f64>,
    bridge_active: bool,
}

impl Body<'_> {
    fn visit(&mut self, m: &Move) -> Result<(), String> {
        if m.op == Op::Print {
            if let Some(prev) = self.run.last()
                && (prev.layer != m.layer || prev.feed != m.feed || prev.bridge != m.bridge)
            {
                self.flush()?;
            }
            self.bridge_switch(m.bridge)?;
            self.run.push(*m);
            return Ok(());
        }
        self.flush()?;
        if m.op != Op::Layer {
            self.bridge_switch(false)?;
        }
        let pr = &self.job.printer;
        let pf = &self.job.profile;
        match m.op {
            Op::Layer => {
                let mut change_here = false;
                while self
                    .job
                    .color_changes
                    .get(self.next_change)
                    .is_some_and(|&l| l <= m.layer)
                {
                    self.next_change += 1;
                    change_here = true;
                }
                if change_here && pr.can_emit_m600() {
                    self.t.line(&format!(
                        "M600 ; 色替え（層 {} の前）",
                        u64::from(m.layer) + 1
                    ))?;
                }
                self.t.line(&format!(";LAYER:{}", m.layer))?;
                self.t.line(&format!(";Z:{:.3}", m.to[2]))?;
                if pr.heated
                    && pf.fan_pct > 0.0
                    && !self.fan_on
                    && (m.layer >= pf.fan_from_layer || m.kind == PathKind::Spiral)
                {
                    let fan_value = self.fan_value;
                    self.t.line(&format!("M106 S{fan_value:.0} ; ファン開始"))?;
                    self.fan_on = true;
                }
            }
            Op::Travel => {
                let mut words = vec!["G0".to_string()];
                words.extend(self.axis_words(m.to));
                words.extend(self.feed_word(m.feed));
                self.t.line(&words.join(" "))?;
                self.last = m.to;
            }
            Op::Print => self.print_line(m)?,
            Op::Retract | Op::Unretract => {
                self.e_abs += m.e;
                let e = if pf.relative_e { m.e } else { self.e_abs };
                let mut words = vec!["G1".to_string(), format!("E{e:.5}")];
                words.extend(self.feed_word(m.feed));
                self.t.line(&words.join(" "))?;
            }
            Op::Dwell(ms) => self.t.line(&format!("G4 P{ms}"))?,
        }
        Ok(())
    }

    /// Writes the fan change for a bridge span, when the state changes.
    fn bridge_switch(&mut self, bridge: bool) -> Result<(), String> {
        let want = self.fan_on && bridge;
        if let Some(v) = bridge_fan_switch(
            &mut self.bridge_active,
            want,
            self.fan_value,
            self.bridge_fan,
        ) {
            self.t
                .line(&format!("M106 S{v:.0} ; ファン（ブリッジ区間）"))?;
        }
        Ok(())
    }

    /// Writes the held print moves: arcs where the fit allows, lines elsewhere.
    fn flush(&mut self) -> Result<(), String> {
        if self.run.is_empty() {
            return Ok(());
        }
        let run = std::mem::take(&mut self.run);
        let tol = self.job.profile.arc_tol_mm;
        if tol <= 0.0 || run.len() < MIN_ARC_SEGMENTS {
            for m in &run {
                self.print_line(m)?;
            }
            return Ok(());
        }
        let pieces = run_pieces(&run, tol);
        let pts = run_points(&run);
        for piece in pieces {
            match piece {
                Piece::Line(k) => {
                    if let Some(m) = run.get(k) {
                        self.print_line(m)?;
                    }
                }
                Piece::Arc {
                    first,
                    last,
                    ccw,
                    center,
                } => {
                    if let (Some(segs), Some(&start)) = (run.get(first..last), pts.get(first)) {
                        self.arc(segs, ccw, center, start)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn print_line(&mut self, m: &Move) -> Result<(), String> {
        let relative = self.job.profile.relative_e;
        self.top_z = self.top_z.max(m.to[2]);
        self.e_abs += m.e;
        let e = if relative { m.e } else { self.e_abs };
        let mut words = vec!["G1".to_string()];
        words.extend(self.axis_words(m.to));
        words.push(format!("E{e:.5}"));
        words.extend(self.feed_word(m.feed));
        self.t.line(&words.join(" "))?;
        self.last = m.to;
        Ok(())
    }

    /// One G2 (clockwise) or G3 (counter-clockwise) move over the segments `segs`.
    /// `center` is in design coordinates; I and J are offsets from the arc start.
    fn arc(
        &mut self,
        segs: &[Move],
        ccw: bool,
        center: [f64; 2],
        start: [f64; 3],
    ) -> Result<(), String> {
        let (Some(first), Some(end)) = (segs.first(), segs.last()) else {
            return Ok(());
        };
        let (radius, sweep) =
            arc_geometry([start[0], start[1]], [end.to[0], end.to[1]], center, ccw)
                .ok_or_else(|| "円弧の形状を計算できません。".to_string())?;
        let chord_sum: f64 = segs.iter().map(|m| dist3(m.from, m.to)).sum();
        let planned_e: f64 = segs.iter().map(|m| m.e).sum();
        let rate = if chord_sum > 1e-12 {
            planned_e / chord_sum
        } else {
            self.job.e_per_mm()
        };
        let e_arc = radius * sweep * rate;
        if !e_arc.is_finite() {
            return Err("円弧の押出量が有限ではありません。".into());
        }
        let relative = self.job.profile.relative_e;
        self.top_z = self.top_z.max(end.to[2]);
        self.e_abs += e_arc;
        let e = if relative { e_arc } else { self.e_abs };
        let mut words = vec![if ccw { "G3" } else { "G2" }.to_string()];
        words.extend(self.axis_words(end.to));
        words.push(format!(
            "I{:.3} J{:.3}",
            center[0] - start[0],
            center[1] - start[1]
        ));
        words.push(format!("E{e:.5}"));
        words.extend(self.feed_word(first.feed));
        self.t.line(&words.join(" "))?;
        self.last = end.to;
        Ok(())
    }

    /// X/Y/Z words for a position. With `compact`, an axis equal to the last written
    /// value is left out (G-code keeps it modal).
    fn axis_words(&mut self, to: [f64; 3]) -> Vec<String> {
        let mx = to[0] + self.off[0];
        let my = to[1] + self.off[1];
        let key = [
            (mx * 1000.0).round() as i64,
            (my * 1000.0).round() as i64,
            (to[2] * 10000.0).round() as i64,
        ];
        let compact = self.job.profile.compact;
        let same = |axis: usize| compact && self.emitted.is_some_and(|p| p[axis] == key[axis]);
        let mut words = Vec::with_capacity(3);
        if !same(0) {
            words.push(format!("X{mx:.3}"));
        }
        if !same(1) {
            words.push(format!("Y{my:.3}"));
        }
        if !same(2) {
            words.push(format!("Z{:.4}", to[2]));
        }
        self.emitted = Some(key);
        words
    }

    /// F word, only when the feed rate changed.
    fn feed_word(&mut self, feed_mm_s: f64) -> Option<String> {
        let f = (feed_mm_s * 60.0).round();
        if f != self.feed_last && f > 0.0 {
            self.feed_last = f;
            Some(format!("F{f:.0}"))
        } else {
            None
        }
    }
}

impl GcodeJob {
    /// Text of the whole file and its estimate. Refuses a job the safety check calls an error.
    pub fn render(&self, cancel: &dyn Fn() -> bool) -> Result<(String, Stats), String> {
        let issues = self.check(cancel)?;
        let errors: Vec<&str> = issues
            .iter()
            .filter(|i| i.error)
            .map(|i| i.text.as_str())
            .collect();
        if !errors.is_empty() {
            return Err(format!(
                "安全チェックで問題が見つかったため書き出せません。\n{}",
                errors.join("\n")
            ));
        }
        validate_script(&self.start.text)?;
        validate_script(&self.end.text)?;
        let stats = self.stats(cancel)?;
        let pr = &self.printer;
        let pf = &self.profile;
        let off = pr.offset();
        let mut t = Text {
            out: String::with_capacity(self.point_count().saturating_mul(48).min(MAX_OUTPUT_BYTES)),
        };

        // Start.
        t.line("; NODES で作成した G-code（実機では未検証です）")?;
        t.line(&format!("; 機種: {}", pr.spec.name_ja))?;
        t.line("; 開始・終了の G-code は一般的な例です。機種の説明書と照らして確認し、初回は印刷を見守ってください。")?;
        if pr.spec.firmware == Firmware::Bambu {
            t.line("; 警告: Bambu Lab 機種は Bambu Studio の .gcode.3mf が公式の方法です。この生の G-code は動作未確認です。")?;
        }
        let macros = pr.use_klipper_macros && pr.spec.firmware == Firmware::Klipper;
        if self.start.mode != ScriptMode::Custom {
            write_start_sequence(&mut t, pr, pf, macros)?;
        }
        if self.start.mode != ScriptMode::Auto {
            t.line(
                "; 注意: ユーザーの開始 G-code の動作・座標オフセット・機種固有設定は未検証です。",
            )?;
            t.line("; ---- ユーザーの開始 G-code ----")?;
            push_script(&mut t, &self.start.text)?;
            t.line("; ---- ここまで ----")?;
        }
        // Body coordinates are absolute millimeters. A custom start script may
        // leave the printer in inches or relative XYZ mode. Restore both before
        // selecting E mode, since G90 can also affect E on some firmware.
        t.line("G21 ; 単位は mm")?;
        t.line("G90 ; 座標は絶対値")?;
        // The extruder mode is always set here, whatever the script did.
        t.line(if pf.relative_e {
            "M83 ; 押し出し量は相対値"
        } else {
            "M82 ; 押し出し量は絶対値"
        })?;
        t.line("G92 E0 ; 押し出し量を 0 に")?;
        if self.start.mode == ScriptMode::Auto && pr.heated && !macros {
            // Heating has finished (M109 / M190 above), so the purge line is extruded hot.
            let (x0, x1, y) = purge_span(pr);
            let e = extrusion_e(x1 - x0, pf.width, pf.layer_h, pr.filament_d);
            t.line("; 捨て打ち線")?;
            t.line(&format!(
                "G0 X{x0:.3} Y{y:.3} Z{:.3} F{:.0}",
                pf.layer_h,
                pf.speed_travel * 60.0
            ))?;
            let e_text = if pf.relative_e { e } else { e.max(0.0) };
            t.line(&format!(
                "G1 X{x1:.3} Y{y:.3} E{e_text:.5} F{:.0}",
                pf.speed_first * 60.0
            ))?;
            t.line("G92 E0 ; 押し出し量を 0 に")?;
        }
        t.line(";BODY-START")?;

        // Body. Print moves are held until their run ends so that arcs can be fitted.
        let fan_value = (pf.fan_pct * 2.55).round();
        let mut body = Body {
            t,
            job: self,
            off,
            next_change: 0,
            fan_on: false,
            e_abs: 0.0,
            feed_last: f64::NAN,
            top_z: 0.0,
            last: [0.0, 0.0, 0.0],
            emitted: None,
            run: Vec::new(),
            fan_value,
            bridge_fan: pf.bridge_fan_pct.map(|p| (p * 2.55).round()),
            bridge_active: false,
        };
        self.walk(cancel, &mut |m| body.visit(m))?;
        body.flush()?;
        if let Some(v) =
            bridge_fan_switch(&mut body.bridge_active, false, fan_value, body.bridge_fan)
        {
            body.t
                .line(&format!("M106 S{v:.0} ; ファン（ブリッジ区間の終了）"))?;
        }
        let t = &mut body.t;
        let e_abs = body.e_abs;
        let top_z = body.top_z;
        let last = body.last;
        let relative = pf.relative_e;

        // End.
        t.line(";BODY-END")?;
        if self.end.mode != ScriptMode::Custom {
            let macros = pr.use_klipper_macros && pr.spec.firmware == Firmware::Klipper;
            if pf.retract_mm > 0.0 {
                let e = if relative {
                    -pf.retract_mm
                } else {
                    e_abs - pf.retract_mm
                };
                t.line(&format!(
                    "G1 E{e:.5} F{:.0} ; 引き戻し",
                    pf.retract_speed * 60.0
                ))?;
            }
            if macros {
                t.line(PRINT_END_LINE)?;
            } else {
                // Lift within the build height, then park at the back of the bed.
                let lift = (top_z + 10.0).min(pr.bed[2]).max(last[2]);
                t.line(&format!(
                    "G0 Z{lift:.3} F{:.0} ; 上へ逃がす",
                    pf.speed_travel * 60.0
                ))?;
                t.line(&format!(
                    "G0 X0.000 Y{:.3} F{:.0} ; 奥へ移動",
                    pr.bed[1],
                    pf.speed_travel * 60.0
                ))?;
                if pr.heated {
                    t.line("M104 S0 ; ノズル加熱を停止")?;
                    t.line("M140 S0 ; ベッド加熱を停止")?;
                    t.line("M107 ; ファン停止")?;
                }
                t.line("M84 ; モーター停止")?;
            }
        }
        if self.end.mode != ScriptMode::Auto {
            t.line("; 注意: ユーザーの終了 G-code の動作は未検証です。")?;
            t.line("; ---- ユーザーの終了 G-code ----")?;
            push_script(t, &self.end.text)?;
            t.line("; ---- ここまで ----")?;
        }
        Ok((body.t.out, stats))
    }
}

// ---------------------------------------------------------------------------
// Preview segments (for the viewport)
// ---------------------------------------------------------------------------

pub type PreviewSegment = ([f64; 3], [f64; 3], [u8; 3]);

fn ramp(t: f64) -> [u8; 3] {
    // Blue (low) to green to yellow to red (high).
    let t = t.clamp(0.0, 1.0);
    let stops: [[f64; 3]; 4] = [
        [45.0, 90.0, 210.0],
        [40.0, 180.0, 130.0],
        [235.0, 205.0, 60.0],
        [215.0, 60.0, 50.0],
    ];
    let scaled = t * 3.0;
    let i = (scaled.floor() as usize).min(2);
    let f = scaled - i as f64;
    let (Some(a), Some(b)) = (stops.get(i), stops.get(i + 1)) else {
        return [128, 128, 128];
    };
    [
        (a[0] + (b[0] - a[0]) * f).round() as u8,
        (a[1] + (b[1] - a[1]) * f).round() as u8,
        (a[2] + (b[2] - a[2]) * f).round() as u8,
    ]
}

fn kind_color(kind: PathKind) -> [u8; 3] {
    match kind {
        PathKind::Outer => [45, 130, 200],
        PathKind::Inner => [60, 170, 120],
        PathKind::Infill => [225, 160, 50],
        PathKind::Spiral => [190, 80, 170],
    }
}

impl GcodeJob {
    /// Coloured line segments of the extrusion paths, at most about `max` of them.
    /// Travels are shown in grey when `show_travel` is set.
    pub fn preview_segments(&self, max: usize) -> Vec<PreviewSegment> {
        let view = self.preview.unwrap_or(Preview {
            color_by: ColorBy::Kind,
            show_travel: false,
        });
        let total: usize = self.paths.iter().map(PathSeg::edge_count).sum();
        if total == 0 || max == 0 {
            return Vec::new();
        }
        let stride = total.div_ceil(max).max(1);
        let layers = self.layer_count().max(1);
        let (mut vmin, mut vmax) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in &self.paths {
            let f = self.feed_for(p.kind, p.layer);
            vmin = vmin.min(f);
            vmax = vmax.max(f);
        }
        let mut out = Vec::new();
        let mut index = 0usize;
        let mut done = 0.0_f64;
        let mut cur: Option<[f64; 3]> = None;
        for path in &self.paths {
            let n = path.pts.len();
            if n < 2 {
                continue;
            }
            if view.show_travel
                && let (Some(c), Some(&first)) = (cur, path.pts.first())
                && dist3(c, first) > 0.5
                && out.len() < max
            {
                out.push((c, first, [150, 150, 150]));
            }
            for i in 0..path.edge_count() {
                let (Some(&a), Some(&b)) = (path.pts.get(i), path.pts.get((i + 1) % n)) else {
                    break;
                };
                let len = dist3(a, b);
                done += len;
                if index.is_multiple_of(stride) {
                    let color = match view.color_by {
                        ColorBy::Speed => {
                            let f = self.feed_for(path.kind, path.layer);
                            if vmax > vmin {
                                ramp((f - vmin) / (vmax - vmin))
                            } else {
                                ramp(0.5)
                            }
                        }
                        ColorBy::Extrusion => ramp(done / self.total_print_len().max(1e-9)),
                        ColorBy::Layer => ramp(f64::from(path.layer) / f64::from(layers)),
                        ColorBy::Kind => kind_color(path.kind),
                    };
                    out.push((a, b, color));
                }
                index += 1;
            }
            cur = path.pts.get(if path.closed { 0 } else { n - 1 }).copied();
        }
        out
    }

    fn total_print_len(&self) -> f64 {
        self.paths.iter().map(PathSeg::length).sum()
    }

    /// One line for the data inspector.
    pub fn summary(&self) -> String {
        let mut text = format!(
            "Gコード · {} · 経路 {} 本 · {} 点",
            self.printer.spec.name_ja,
            self.paths.len(),
            self.paths.iter().map(|p| p.pts.len()).sum::<usize>()
        );
        if self.paths.is_empty() && !self.slices.is_empty() {
            let _ = write!(
                text,
                " · 輪切り {} 層（経路はまだありません）",
                self.slices.len()
            );
        }
        let layers = self.layer_count();
        if layers > 0 {
            let _ = write!(text, " · {layers} 層");
        }
        if !self.notes.is_empty() {
            for note in self.notes.iter().take(8) {
                let _ = write!(
                    text,
                    "\n{} {}",
                    if note.error {
                        "[エラー]"
                    } else {
                        "[注意]"
                    },
                    note.text
                );
            }
            if self.notes.len() > 8 {
                let _ = write!(text, "\n…ほか {} 件", self.notes.len() - 8);
            }
        }
        text
    }
}

// ---------------------------------------------------------------------------
// Path transforms
// ---------------------------------------------------------------------------

/// Insert points so no edge is longer than `step`. Fails when the result would be too big.
pub fn subdivide(
    pts: &[[f64; 3]],
    closed: bool,
    step: f64,
    budget: &mut usize,
) -> Result<Vec<[f64; 3]>, String> {
    let n = pts.len();
    let mut out = Vec::with_capacity(n);
    let edges = if closed && n > 2 {
        n
    } else {
        n.saturating_sub(1)
    };
    for i in 0..n {
        let Some(&a) = pts.get(i) else { break };
        out.push(a);
        if i >= edges {
            continue;
        }
        let Some(&b) = pts.get((i + 1) % n) else {
            break;
        };
        let pieces = (dist3(a, b) / step).ceil();
        if !pieces.is_finite() {
            return Err("経路の長さが無効です。".into());
        }
        let pieces = pieces as usize;
        if pieces > 1 {
            if pieces > *budget {
                return Err("細かく分けた結果が大きすぎます。間隔を広げてください。".into());
            }
            for k in 1..pieces {
                let t = k as f64 / pieces as f64;
                out.push([
                    a[0] + (b[0] - a[0]) * t,
                    a[1] + (b[1] - a[1]) * t,
                    a[2] + (b[2] - a[2]) * t,
                ]);
            }
            *budget -= pieces - 1;
        }
    }
    if out.len() > *budget + n && *budget == 0 {
        return Err("細かく分けた結果が大きすぎます。間隔を広げてください。".into());
    }
    Ok(out)
}

/// Valid parameter ranges for the path transforms below. The node input clamps in
/// `gcode_nodes.rs` use the same constants, so the UI and the checks stay in sync.
pub const SPLIT_MAX_LEN_RANGE: (f64, f64) = (1.0, 1000.0);
pub const SPLIT_CORNER_RANGE_DEG: (f64, f64) = (0.0, 179.0);
pub const NONPLANAR_MODE_MAX: u8 = 3;
/// Negative amplitudes invert the wave, which mode 3 cannot reproduce by a
/// phase shift, so the whole -20..20 range stays valid for saved graphs.
pub const NONPLANAR_AMPLITUDE_RANGE_MM: (f64, f64) = (-20.0, 20.0);
pub const NONPLANAR_WAVELENGTH_RANGE_MM: (f64, f64) = (1.0, 1000.0);
pub const NONPLANAR_PHASE_RANGE_DEG: (f64, f64) = (-360.0, 360.0);
pub const NONPLANAR_LAYER_MAX: u32 = 3000;
pub const TEXTURE_MODE_MAX: u8 = 2;
pub const TEXTURE_AMPLITUDE_RANGE_MM: (f64, f64) = (0.0, 20.0);
pub const TEXTURE_WAVELENGTH_RANGE_MM: (f64, f64) = (1.0, 200.0);
pub const TEXTURE_Z_WAVELENGTH_RANGE_MM: (f64, f64) = (0.0, 500.0);
pub const TEXTURE_TWIST_RANGE_DEG: (f64, f64) = (-360.0, 360.0);

fn check_range(label: &str, value: f64, (lo, hi): (f64, f64), unit: &str) -> Result<(), String> {
    if !value.is_finite() {
        return Err(format!(
            "{label}は有限の数値で指定してください（{lo}〜{hi} {unit} の範囲）。"
        ));
    }
    if !in_range(value, lo, hi) {
        return Err(format!(
            "{label}は {lo}〜{hi} {unit} の範囲で指定してください。"
        ));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nonplanar {
    /// 0 = wave along X, 1 = along Y, 2 = concentric, 3 = egg crate.
    pub mode: u8,
    pub amplitude: f64,
    pub wavelength: f64,
    pub phase_deg: f64,
    pub start_layer: u32,
    pub fade_layers: u32,
}

impl Nonplanar {
    /// Reject values outside the documented ranges before any path is changed.
    pub fn validate(&self) -> Result<(), String> {
        if self.mode > NONPLANAR_MODE_MAX {
            return Err(format!(
                "ノンプラナーのモードは 0〜{NONPLANAR_MODE_MAX} で指定してください。"
            ));
        }
        check_range(
            "ノンプラナーの振幅",
            self.amplitude,
            NONPLANAR_AMPLITUDE_RANGE_MM,
            "mm",
        )?;
        check_range(
            "ノンプラナーの波長",
            self.wavelength,
            NONPLANAR_WAVELENGTH_RANGE_MM,
            "mm",
        )?;
        check_range(
            "ノンプラナーの位相",
            self.phase_deg,
            NONPLANAR_PHASE_RANGE_DEG,
            "度",
        )?;
        if self.start_layer > NONPLANAR_LAYER_MAX {
            return Err(format!(
                "ノンプラナーの開始する層は 0〜{NONPLANAR_LAYER_MAX} で指定してください。"
            ));
        }
        if !(1..=NONPLANAR_LAYER_MAX).contains(&self.fade_layers) {
            return Err(format!(
                "ノンプラナーのフェード層数は 1〜{NONPLANAR_LAYER_MAX} で指定してください。"
            ));
        }
        Ok(())
    }
}

fn wave_value(mode: u8, x: f64, y: f64, c: [f64; 2], wl: f64, phase: f64) -> f64 {
    let k = 2.0 * PI / wl;
    match mode {
        0 => (k * x + phase).sin(),
        1 => (k * y + phase).sin(),
        2 => (k * (x - c[0]).hypot(y - c[1]) + phase).sin(),
        _ => (k * x + phase).sin() * (k * y + phase).sin(),
    }
}

pub fn bounds_xy(paths: &[PathSeg]) -> Option<([f64; 2], [f64; 2])> {
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for p in paths.iter().flat_map(|p| p.pts.iter()) {
        for axis in 0..2 {
            low[axis] = low[axis].min(p[axis]);
            high[axis] = high[axis].max(p[axis]);
        }
    }
    (low.iter().chain(high.iter()).all(|v| v.is_finite())).then_some((low, high))
}

impl GcodeJob {
    pub fn apply_nonplanar(
        &mut self,
        np: Nonplanar,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        np.validate()?;
        let (low, high) = bounds_xy(&self.paths).ok_or("経路がありません。")?;
        let centre = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
        let step = (np.wavelength / 8.0).clamp(0.2, 1.0);
        let mut budget = MAX_POINTS.saturating_sub(self.point_count());
        let phase = np.phase_deg.to_radians();
        for (i, path) in self.paths.iter_mut().enumerate() {
            if i % 64 == 0 && cancel() {
                return Err(STOPPED.into());
            }
            if path.layer < np.start_layer {
                continue;
            }
            let fade = f64::from(np.fade_layers.max(1));
            let weight = (f64::from(path.layer - np.start_layer + 1) / fade).min(1.0);
            let subdivided = subdivide(&path.pts, path.closed, step, &mut budget)?;
            path.pts = subdivided;
            for p in &mut path.pts {
                p[2] += np.amplitude
                    * weight
                    * wave_value(np.mode, p[0], p[1], centre, np.wavelength, phase);
            }
        }
        self.check_limits()
    }

    pub fn apply_split(
        &mut self,
        max_len: f64,
        corner_deg: f64,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        check_range("分割の最大長", max_len, SPLIT_MAX_LEN_RANGE, "mm")?;
        check_range("角で分ける角度", corner_deg, SPLIT_CORNER_RANGE_DEG, "度")?;
        let cos_limit = corner_deg.to_radians().cos();
        let mut out: Vec<PathSeg> = Vec::with_capacity(self.paths.len());
        let mut total = 0usize;
        for (index, path) in self.paths.drain(..).enumerate() {
            if index % 64 == 0 && cancel() {
                return Err(STOPPED.into());
            }
            if path.kind == PathKind::Spiral && corner_deg <= 0.0 && max_len >= 1e6 {
                out.push(path);
                continue;
            }
            // Walk the path (closed paths return to the start) and cut where needed.
            let mut pts = path.pts.clone();
            if path.closed
                && pts.len() > 2
                && let Some(&f) = pts.first()
            {
                pts.push(f);
            }
            let mut budget = MAX_POINTS.saturating_sub(total);
            let pts = subdivide(&pts, false, max_len, &mut budget)?;
            let mut cur: Vec<[f64; 3]> = Vec::new();
            let mut acc = 0.0;
            for (i, &p) in pts.iter().enumerate() {
                if let Some(&prev) = cur.last() {
                    let d = dist3(prev, p);
                    if cur.len() >= 2 && acc + d > max_len + 1e-9 {
                        total += cur.len();
                        out.push(PathSeg {
                            pts: std::mem::take(&mut cur),
                            kind: path.kind,
                            layer: path.layer,
                            rank: path.rank,
                            closed: false,
                        });
                        cur.push(prev);
                        acc = 0.0;
                    }
                    acc += d;
                }
                cur.push(p);
                let mut cut = false;
                if corner_deg > 0.0
                    && i >= 1
                    && i + 1 < pts.len()
                    && let (Some(&a), Some(&c)) = (pts.get(i - 1), pts.get(i + 1))
                    && let (Some(u), Some(v)) = (norm3(sub3(p, a)), norm3(sub3(c, p)))
                {
                    cut = dot3(u, v) < cos_limit;
                }
                if cut && cur.len() >= 2 {
                    total += cur.len();
                    out.push(PathSeg {
                        pts: std::mem::take(&mut cur),
                        kind: path.kind,
                        layer: path.layer,
                        rank: path.rank,
                        closed: false,
                    });
                    cur.push(p);
                    acc = 0.0;
                }
            }
            if cur.len() >= 2 {
                total += cur.len();
                out.push(PathSeg {
                    pts: cur,
                    kind: path.kind,
                    layer: path.layer,
                    rank: path.rank,
                    closed: false,
                });
            }
            if out.len() > MAX_PATHS || total > MAX_POINTS {
                return Err("分割した結果が大きすぎます。分割の長さを大きくしてください。".into());
            }
        }
        self.paths = out;
        Ok(())
    }

    /// Nearest-neighbour order inside each (layer, rank) group. Closed paths are rotated
    /// to start at the point nearest to the head; open paths may be reversed.
    pub fn sort_nearest(&mut self, cancel: &dyn Fn() -> bool) -> Result<(), String> {
        let mut keys: Vec<(u32, u8)> = self.paths.iter().map(|p| (p.layer, p.rank)).collect();
        keys.dedup();
        let mut groups: HashMap<(u32, u8), Vec<usize>> = HashMap::new();
        for (i, p) in self.paths.iter().enumerate() {
            groups.entry((p.layer, p.rank)).or_default().push(i);
        }
        if groups.values().any(|g| g.len() > 20_000) {
            return Err(
                "1つの層の経路が多すぎて並び替えできません。経路の分割を減らしてください。".into(),
            );
        }
        let mut order_keys: Vec<(u32, u8)> = groups.keys().copied().collect();
        order_keys.sort_unstable();
        let mut taken: Vec<Option<PathSeg>> = self.paths.drain(..).map(Some).collect();
        let mut result: Vec<PathSeg> = Vec::with_capacity(taken.len());
        let mut head: Option<[f64; 3]> = None;
        let mut spent = 0usize;
        for key in order_keys {
            let Some(members) = groups.get(&key) else {
                continue;
            };
            let mut left: Vec<usize> = members.clone();
            while !left.is_empty() {
                spent += left.len();
                if spent > 2_000_000 {
                    spent = 0;
                    if cancel() {
                        return Err(STOPPED.into());
                    }
                }
                let target = head;
                let mut best = 0usize;
                let mut best_d = f64::INFINITY;
                let mut best_rev = false;
                for (slot, &idx) in left.iter().enumerate() {
                    let Some(Some(p)) = taken.get(idx) else {
                        continue;
                    };
                    let Some(t) = target else {
                        best = slot;
                        break;
                    };
                    if let Some(&f) = p.pts.first() {
                        let d = dist3(t, f);
                        if d < best_d {
                            best_d = d;
                            best = slot;
                            best_rev = false;
                        }
                    }
                    if !p.closed
                        && let Some(&l) = p.pts.last()
                    {
                        let d = dist3(t, l);
                        if d < best_d {
                            best_d = d;
                            best = slot;
                            best_rev = true;
                        }
                    }
                    if p.closed && p.kind != PathKind::Spiral {
                        for &q in &p.pts {
                            let d = dist3(t, q);
                            if d < best_d {
                                best_d = d;
                                best = slot;
                                best_rev = false;
                            }
                        }
                    }
                }
                let idx = left.swap_remove(best);
                let Some(mut p) = taken.get_mut(idx).and_then(Option::take) else {
                    continue;
                };
                if best_rev {
                    p.pts.reverse();
                } else if p.closed
                    && p.kind != PathKind::Spiral
                    && let Some(t) = target
                {
                    let mut at = 0usize;
                    let mut d_min = f64::INFINITY;
                    for (i, q) in p.pts.iter().enumerate() {
                        let d = dist3(t, *q);
                        if d < d_min {
                            d_min = d;
                            at = i;
                        }
                    }
                    p.pts.rotate_left(at);
                }
                head = if p.closed {
                    p.pts.first().copied()
                } else {
                    p.pts.last().copied()
                };
                result.push(p);
            }
        }
        self.paths = result;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Texture {
    /// 0 = sine, 1 = triangle, 2 = soft square.
    pub mode: u8,
    pub amplitude: f64,
    pub wavelength: f64,
    /// Vertical wavelength in mm. 0 = no vertical variation.
    pub z_wavelength: f64,
    /// Extra phase per layer, degrees.
    pub twist_deg: f64,
}

impl Texture {
    /// Reject values outside the documented ranges before any path is changed.
    pub fn validate(&self) -> Result<(), String> {
        if self.mode > TEXTURE_MODE_MAX {
            return Err(format!(
                "テクスチャのモードは 0〜{TEXTURE_MODE_MAX} で指定してください。"
            ));
        }
        check_range(
            "テクスチャの振幅",
            self.amplitude,
            TEXTURE_AMPLITUDE_RANGE_MM,
            "mm",
        )?;
        check_range(
            "テクスチャの波長",
            self.wavelength,
            TEXTURE_WAVELENGTH_RANGE_MM,
            "mm",
        )?;
        check_range(
            "テクスチャの縦の波長",
            self.z_wavelength,
            TEXTURE_Z_WAVELENGTH_RANGE_MM,
            "mm",
        )?;
        check_range(
            "テクスチャの層ごとのねじり",
            self.twist_deg,
            TEXTURE_TWIST_RANGE_DEG,
            "度",
        )?;
        Ok(())
    }
}

fn shape(mode: u8, phase: f64) -> f64 {
    let t = phase / (2.0 * PI);
    let frac = t - t.floor();
    match mode {
        0 => phase.sin(),
        1 => 1.0 - 4.0 * (frac - 0.5).abs(),
        _ => (3.0 * phase.sin()).tanh(),
    }
}

impl GcodeJob {
    /// Move wall points sideways (away from the material) by a periodic amount.
    /// Works on outer, inner and spiral paths. Contour paths must be oriented
    /// counter-clockwise for outer loops (the contour node does that).
    pub fn apply_texture(&mut self, tx: Texture, cancel: &dyn Fn() -> bool) -> Result<(), String> {
        tx.validate()?;
        let step = (tx.wavelength / 10.0).clamp(0.2, 1.0);
        let mut budget = MAX_POINTS.saturating_sub(self.point_count());
        for (i, path) in self.paths.iter_mut().enumerate() {
            if i % 32 == 0 && cancel() {
                return Err(STOPPED.into());
            }
            if path.kind == PathKind::Infill {
                continue;
            }
            let pts = subdivide(&path.pts, path.closed, step, &mut budget)?;
            let n = pts.len();
            if n < 3 {
                path.pts = pts;
                continue;
            }
            let mut s = Vec::with_capacity(n);
            let mut acc = 0.0;
            for k in 0..n {
                if let (Some(a), Some(b)) = (pts.get(k.saturating_sub(1)), pts.get(k)) {
                    acc += dist3(*a, *b);
                }
                s.push(acc);
            }
            let perimeter = if path.closed {
                acc + match (pts.last(), pts.first()) {
                    (Some(a), Some(b)) => dist3(*a, *b),
                    _ => 0.0,
                }
            } else {
                acc
            };
            // A closed wall gets a whole number of waves so the seam matches.
            let wl = if path.closed {
                let waves = (perimeter / tx.wavelength).round().max(1.0);
                perimeter / waves
            } else {
                tx.wavelength
            };
            let layer_phase = f64::from(path.layer) * tx.twist_deg.to_radians();
            let mut moved = Vec::with_capacity(n);
            for k in 0..n {
                let (Some(&p), Some(&sk)) = (pts.get(k), s.get(k)) else {
                    break;
                };
                let prev = if k == 0 {
                    if path.closed {
                        pts.get(n - 1)
                    } else {
                        pts.first()
                    }
                } else {
                    pts.get(k - 1)
                };
                let next = if k + 1 == n {
                    if path.closed {
                        pts.first()
                    } else {
                        pts.get(n - 1)
                    }
                } else {
                    pts.get(k + 1)
                };
                let (Some(&a), Some(&b)) = (prev, next) else {
                    break;
                };
                let tx_ = b[0] - a[0];
                let ty = b[1] - a[1];
                let len = tx_.hypot(ty);
                if len < 1e-9 {
                    moved.push(p);
                    continue;
                }
                // Right-hand normal of a counter-clockwise loop points out of the material.
                let nx = ty / len;
                let ny = -tx_ / len;
                let mut phase = 2.0 * PI * sk / wl + layer_phase;
                if tx.z_wavelength > 0.0 {
                    phase += 2.0 * PI * p[2] / tx.z_wavelength;
                }
                let d = tx.amplitude * shape(tx.mode, phase);
                moved.push([p[0] + nx * d, p[1] + ny * d, p[2]]);
            }
            path.pts = moved;
        }
        self.check_limits()
    }
}

// ---------------------------------------------------------------------------
// Small maths helpers
// ---------------------------------------------------------------------------

pub fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm3(a: [f64; 3]) -> Option<[f64; 3]> {
    let l = dot3(a, a).sqrt();
    (l > 1e-12).then(|| [a[0] / l, a[1] / l, a[2] / l])
}

fn in_range(v: f64, lo: f64, hi: f64) -> bool {
    v.is_finite() && (lo..=hi).contains(&v)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Arc fitting and travel ordering
// ---------------------------------------------------------------------------

/// Fewest segments that may become one arc. Shorter runs stay lines.
pub(crate) const MIN_ARC_SEGMENTS: usize = 3;
/// Most segments one arc may cover.
const MAX_ARC_SEGMENTS: usize = 64;
/// Larger radii are nearly straight; lines are kept there.
const MAX_ARC_RADIUS_MM: f64 = 10_000.0;
/// Runs longer than this are not reordered (the pass is quadratic).
const MAX_TWO_OPT_PATHS: usize = 1_500;
const MAX_TWO_OPT_PASSES: usize = 20;

/// One piece of a polyline after arc fitting. An `Arc` covers segments `first..last`,
/// so it starts at point `first` and ends at point `last`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Piece {
    Line(usize),
    Arc {
        first: usize,
        last: usize,
        ccw: bool,
        center: [f64; 2],
    },
}

/// Radius and positive sweep angle (radians) from `start` to `end` around `center`
/// in the given direction. Equal start and end points mean a full circle (2π), as in
/// G-code. Returns `None` for a zero or non-finite radius.
pub(crate) fn arc_geometry(
    start: [f64; 2],
    end: [f64; 2],
    center: [f64; 2],
    ccw: bool,
) -> Option<(f64, f64)> {
    let radius = (start[0] - center[0]).hypot(start[1] - center[1]);
    let end_radius = (end[0] - center[0]).hypot(end[1] - center[1]);
    if !radius.is_finite() || !end_radius.is_finite() || radius <= 1e-9 || end_radius <= 1e-9 {
        return None;
    }
    let sweep = if (end[0] - start[0]).hypot(end[1] - start[1]) <= 1e-12 {
        2.0 * PI
    } else {
        let t0 = (start[1] - center[1]).atan2(start[0] - center[0]);
        let t1 = (end[1] - center[1]).atan2(end[0] - center[0]);
        if ccw {
            (t1 - t0).rem_euclid(2.0 * PI)
        } else {
            (t0 - t1).rem_euclid(2.0 * PI)
        }
    };
    (sweep.is_finite() && sweep > 0.0).then_some((radius, sweep))
}

/// Points of a held print run: its start followed by every move's end.
pub(crate) fn run_points(run: &[Move]) -> Vec<[f64; 3]> {
    let mut pts = Vec::with_capacity(run.len() + 1);
    if let Some(first) = run.first() {
        pts.push(first.from);
        pts.extend(run.iter().map(|m| m.to));
    }
    pts
}

/// Pieces emitted for a held print run. With arcs off, or for too short a run,
/// every move stays one line.
pub(crate) fn run_pieces(run: &[Move], tol: f64) -> Vec<Piece> {
    if tol <= 0.0 || run.len() < MIN_ARC_SEGMENTS {
        return (0..run.len()).map(Piece::Line).collect();
    }
    fit_arcs(&run_points(run), tol)
}

/// Greedy arc fitting over a polyline `pts` (segment k runs from `pts[k]` to `pts[k+1]`).
/// Every point an arc covers lies within `tol` of its circle, every chord stays within
/// `tol` of the arc, and the arc keeps the polyline's direction of travel.
pub(crate) fn fit_arcs(pts: &[[f64; 3]], tol: f64) -> Vec<Piece> {
    let segments = pts.len().saturating_sub(1);
    let mut out = Vec::new();
    let mut k = 0usize;
    while k < segments {
        let limit = (k + MAX_ARC_SEGMENTS).min(segments);
        let mut best: Option<(usize, bool, [f64; 2])> = None;
        let mut end = k + MIN_ARC_SEGMENTS;
        while end <= limit {
            let Some(window) = pts.get(k..=end) else {
                break;
            };
            let Some((ccw, center)) = arc_through(window, tol) else {
                break;
            };
            best = Some((end, ccw, center));
            end += 1;
        }
        match best {
            Some((last, ccw, center)) => {
                out.push(Piece::Arc {
                    first: k,
                    last,
                    ccw,
                    center,
                });
                k = last;
            }
            None => {
                out.push(Piece::Line(k));
                k += 1;
            }
        }
    }
    out
}

/// Circle through the first, middle and last point of `window`, if every point is within
/// `tol` of it, at one height, and the points advance monotonically around it.
/// Returns (counter-clockwise, centre).
fn arc_through(window: &[[f64; 3]], tol: f64) -> Option<(bool, [f64; 2])> {
    let a = *window.first()?;
    let c = *window.last()?;
    let b = *window.get(window.len() / 2)?;
    if window.iter().any(|p| (p[2] - a[2]).abs() > 1e-9) {
        return None;
    }
    let (ax, ay, bx, by, cx, cy) = (a[0], a[1], b[0], b[1], c[0], c[1]);
    let d = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
    if d.abs() < 1e-9 {
        return None;
    }
    let (a2, b2, c2) = (ax * ax + ay * ay, bx * bx + by * by, cx * cx + cy * cy);
    let ux = (a2 * (by - cy) + b2 * (cy - ay) + c2 * (ay - by)) / d;
    let uy = (a2 * (cx - bx) + b2 * (ax - cx) + c2 * (bx - ax)) / d;
    let r = (ax - ux).hypot(ay - uy);
    if !r.is_finite() || r <= 1e-9 || r > MAX_ARC_RADIUS_MM {
        return None;
    }
    let ccw = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax) > 0.0;
    let angle = |p: &[f64; 3]| (p[1] - uy).atan2(p[0] - ux);
    let t0 = angle(&a);
    let mut prev = 0.0_f64;
    for p in window {
        if ((p[0] - ux).hypot(p[1] - uy) - r).abs() > tol {
            return None;
        }
        let t = angle(p);
        let phi = if ccw {
            (t - t0).rem_euclid(2.0 * PI)
        } else {
            (t0 - t).rem_euclid(2.0 * PI)
        };
        if phi + 1e-9 < prev {
            return None;
        }
        prev = phi;
    }
    if prev <= 0.0 || prev >= 2.0 * PI - 1e-6 {
        return None;
    }
    // Being on the circle is not enough: a straight chord between two vertices
    // cuts across the circle. For a chord sweeping at most half a turn, the
    // largest gap to the swept arc is the sagitta `r - closest`. For a chord
    // sweeping more than half a turn the chord stays on the minor side while the
    // arc goes the long way round, so the largest gap is `r + closest`.
    for pair in window.windows(2) {
        let (Some(p), Some(q)) = (pair.first(), pair.get(1)) else {
            return None;
        };
        let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
        let (tp, tq) = (angle(p), angle(q));
        let sweep = if ccw {
            (tq - tp).rem_euclid(2.0 * PI)
        } else {
            (tp - tq).rem_euclid(2.0 * PI)
        };
        let len2 = dx * dx + dy * dy;
        let closest = if len2 > 1e-24 {
            let t = (((ux - p[0]) * dx + (uy - p[1]) * dy) / len2).clamp(0.0, 1.0);
            (p[0] + t * dx - ux).hypot(p[1] + t * dy - uy)
        } else {
            (p[0] - ux).hypot(p[1] - uy)
        };
        let gap = if sweep > PI {
            r + closest
        } else {
            (r - closest).abs()
        };
        if gap > tol + 1e-9 {
            return None;
        }
    }
    Some((ccw, [ux, uy]))
}

fn path_start(p: &PathSeg) -> [f64; 3] {
    p.pts.first().copied().unwrap_or([0.0; 3])
}

/// Where a path leaves the nozzle. A closed loop starts and ends at its first point.
fn path_end(p: &PathSeg) -> [f64; 3] {
    if p.closed {
        path_start(p)
    } else {
        p.pts.last().copied().unwrap_or([0.0; 3])
    }
}

/// Reverse a path's direction. A closed loop keeps its first point, so its start
/// does not move.
fn flip(p: &mut PathSeg) {
    if p.closed {
        if let Some(rest) = p.pts.get_mut(1..) {
            rest.reverse();
        }
    } else {
        p.pts.reverse();
    }
}

/// 2-opt over one run of paths that starts at `start` (the nozzle position).
/// Returns the number of reversals made.
fn two_opt_run(
    run: &mut [PathSeg],
    start: Option<[f64; 3]>,
    cancel: &dyn Fn() -> bool,
) -> Result<usize, String> {
    let mut applied = 0usize;
    for _ in 0..MAX_TWO_OPT_PASSES {
        let mut improved = false;
        for i in 0..run.len() {
            if cancel() {
                return Err(STOPPED.into());
            }
            for j in i..run.len() {
                let from = if i == 0 {
                    start
                } else {
                    run.get(i - 1).map(path_end)
                };
                let (Some(first), Some(last)) = (run.get(i), run.get(j)) else {
                    break;
                };
                let (b, c) = (path_start(first), path_end(last));
                let next = run.get(j + 1).map(path_start);
                // An unknown start (the first run of the job) costs nothing.
                let removed = from.map_or(0.0, |f| dist3(f, b)) + next.map_or(0.0, |x| dist3(c, x));
                let added = from.map_or(0.0, |f| dist3(f, c)) + next.map_or(0.0, |x| dist3(b, x));
                if added + 1e-6 < removed {
                    if let Some(block) = run.get_mut(i..=j) {
                        block.reverse();
                        for p in block.iter_mut() {
                            flip(p);
                        }
                    }
                    applied += 1;
                    improved = true;
                    break;
                }
            }
        }
        if !improved {
            break;
        }
    }
    Ok(applied)
}

impl GcodeJob {
    /// 2-opt pass over each run of consecutive paths that share a layer and rank, which
    /// is the order `sort_nearest` leaves them in. Spiral runs and runs longer than
    /// the limit are left alone. Returns the number of reversals.
    /// Run this after the paths are in their final order: it only reverses and reorders.
    pub fn two_opt(&mut self, cancel: &dyn Fn() -> bool) -> Result<usize, String> {
        let n = self.paths.len();
        let mut applied = 0usize;
        let mut start: Option<[f64; 3]> = None;
        let mut i = 0usize;
        while i < n {
            let key = self.paths.get(i).map(|p| (p.layer, p.rank));
            let mut j = i;
            while self.paths.get(j).map(|p| (p.layer, p.rank)) == key && j < n {
                j += 1;
            }
            let len = j - i;
            let eligible = (2..=MAX_TWO_OPT_PATHS).contains(&len)
                && self.paths[i..j].iter().all(|p| p.kind != PathKind::Spiral);
            if eligible {
                applied += two_opt_run(&mut self.paths[i..j], start, cancel)?;
            }
            start = self.paths.get(j - 1).map(path_end);
            i = j;
        }
        Ok(applied)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn never() -> bool {
        false
    }

    fn square(z: f64, layer: u32, kind: PathKind) -> PathSeg {
        PathSeg {
            pts: vec![
                [20.0, 20.0, z],
                [40.0, 20.0, z],
                [40.0, 40.0, z],
                [20.0, 40.0, z],
            ],
            kind,
            layer,
            rank: 0,
            closed: true,
        }
    }

    fn job_with(paths: Vec<PathSeg>) -> GcodeJob {
        let mut job = GcodeJob::new(Printer::from_preset(Preset::BambuA1MiniCorner));
        job.paths = paths;
        job
    }

    fn line_seg(x0: f64, y0: f64, x1: f64, y1: f64, z: f64) -> PathSeg {
        PathSeg {
            pts: vec![[x0, y0, z], [x1, y1, z]],
            kind: PathKind::Outer,
            layer: 0,
            rank: 0,
            closed: false,
        }
    }

    #[test]
    fn gradient_layers_are_even_and_include_both_ends() {
        assert_eq!(
            gradient_layers(10, 50, 5).unwrap(),
            vec![10, 20, 30, 40, 50]
        );
        assert_eq!(gradient_layers(7, 7, 1).unwrap(), vec![7]);
        // Too many changes for the span collapse onto the same layers.
        assert_eq!(gradient_layers(3, 5, 6).unwrap(), vec![3, 4, 5]);
        assert!(gradient_layers(5, 3, 2).is_err());
        assert!(gradient_layers(0, 10, 0).is_err());
        assert!(gradient_layers(0, 10, 100_000).is_err());
    }

    #[test]
    fn color_change_is_written_once_before_its_layer() {
        let mut job = job_with(vec![
            square(0.2, 0, PathKind::Outer),
            square(0.4, 1, PathKind::Outer),
            square(0.6, 2, PathKind::Outer),
        ]);
        job.printer = Printer::from_preset(Preset::GenericMarlin);
        job.printer.m600_confirmed = true;
        job.add_color_changes(&[0, 2, 2]).unwrap();
        assert_eq!(job.color_changes, vec![2]);
        let (text, stats) = job.render(&never).unwrap();
        assert_eq!(text.matches("M600").count(), 1);
        let m600 = text.find("M600").unwrap();
        assert!(m600 > text.find(";LAYER:1").unwrap());
        assert!(m600 < text.find(";LAYER:2").unwrap());
        assert_eq!(stats.color_changes, 1);
        assert!(
            job.check(&never)
                .unwrap()
                .iter()
                .all(|n| !(n.error && n.text.contains("色替え")))
        );
    }

    #[test]
    fn color_change_requires_explicit_marlin_confirmation() {
        for preset in Preset::ALL {
            for confirmed in [false, true] {
                let mut job = job_with(vec![
                    square(0.2, 0, PathKind::Outer),
                    square(0.4, 1, PathKind::Outer),
                ]);
                job.printer = Printer::from_preset(preset);
                job.profile = Profile::for_printer(&job.printer);
                job.printer.m600_confirmed = confirmed;
                job.add_color_changes(&[1]).unwrap();
                let supported = preset == Preset::GenericMarlin && confirmed;
                let issues = job.check(&never).unwrap();
                assert_eq!(
                    issues.iter().any(|i| i.error && i.text.contains("M600")),
                    !supported,
                    "{preset:?} confirmed={confirmed}"
                );
                if supported {
                    let (code, _) = job.render(&never).unwrap();
                    assert_eq!(code.lines().filter(|l| l.starts_with("M600 ")).count(), 1);
                } else {
                    assert!(job.render(&never).unwrap_err().contains("M600"));
                }
            }
        }
    }

    #[test]
    fn color_change_past_the_last_layer_is_warned_not_written() {
        let mut job = job_with(vec![square(0.2, 0, PathKind::Outer)]);
        job.add_color_changes(&[5]).unwrap();
        let (text, _) = job.render(&never).unwrap();
        assert!(!text.contains("M600"));
        assert!(
            job.check(&never)
                .unwrap()
                .iter()
                .any(|n| !n.error && n.text.contains("色替え"))
        );
    }

    #[test]
    fn add_color_changes_is_transactional_when_over_the_limit() {
        let mut job = job_with(vec![square(0.2, 0, PathKind::Outer)]);
        job.add_color_changes(&[2, 4]).unwrap();
        let before = job.color_changes.clone();
        let too_many: Vec<u32> = (10..(10 + MAX_COLOR_CHANGES as u32 + 1)).collect();
        let err = job.add_color_changes(&too_many).unwrap_err();
        assert!(err.contains("256") && err.contains("色替え"), "{err}");
        assert_eq!(job.color_changes, before);
        // A reversed batch that sorts and dedups to the same oversized result also
        // leaves the existing changes untouched.
        let mut descending = too_many;
        descending.reverse();
        assert!(job.add_color_changes(&descending).is_err());
        assert_eq!(job.color_changes, before);
    }

    #[test]
    fn add_color_changes_accepts_exactly_the_limit_and_rejects_one_more() {
        let mut job = job_with(vec![square(0.2, 0, PathKind::Outer)]);
        let mut layers: Vec<u32> = vec![0, 1, 1];
        layers.extend(2..=(MAX_COLOR_CHANGES as u32));
        // Layer 0 is ignored and duplicate 1 collapses: exactly MAX_COLOR_CHANGES remain.
        job.add_color_changes(&layers).unwrap();
        assert_eq!(job.color_changes.len(), MAX_COLOR_CHANGES);
        assert_eq!(job.color_changes.first().copied(), Some(1));
        assert_eq!(
            job.color_changes.last().copied(),
            Some(MAX_COLOR_CHANGES as u32)
        );
        let before = job.color_changes.clone();
        let err = job
            .add_color_changes(&[MAX_COLOR_CHANGES as u32 + 1])
            .unwrap_err();
        assert!(err.contains("256") && err.contains("色替え"), "{err}");
        assert_eq!(job.color_changes, before);
    }

    #[test]
    fn check_and_render_report_color_changes_over_the_limit() {
        let mut job = job_with(vec![square(0.2, 0, PathKind::Outer)]);
        job.color_changes = (1..=(MAX_COLOR_CHANGES as u32 + 1)).collect();
        let issues = job.check(&never).unwrap();
        assert!(
            issues
                .iter()
                .any(|i| i.error && i.text.contains("色替え") && i.text.contains("256")),
            "{issues:?}"
        );
        let err = job.render(&never).unwrap_err();
        assert!(err.contains("色替え") && err.contains("256"), "{err}");
    }

    #[test]
    fn extrusion_formula_matches_hand_calculation() {
        // 10 mm line, 0.4 wide, 0.2 high, 1.75 filament: 10*0.08/(pi*0.875^2)
        let e = extrusion_e(10.0, 0.4, 0.2, 1.75);
        assert!((e - 0.332_6).abs() < 1e-3, "{e}");
        assert_eq!(extrusion_e(10.0, 0.4, 0.2, 0.0), 0.0);
    }

    #[test]
    fn walk_prints_a_closed_square_with_four_edges() {
        let job = job_with(vec![square(0.2, 0, PathKind::Outer)]);
        let mut prints = 0;
        let mut length = 0.0;
        job.walk(&never, &mut |m| {
            if m.op == Op::Print {
                prints += 1;
                length += dist3(m.from, m.to);
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(prints, 4);
        assert!((length - 80.0).abs() < 1e-9);
    }

    #[test]
    fn stats_by_kind_add_up_to_the_totals_and_untouched_kinds_stay_zero() {
        let job = job_with(vec![
            square(0.2, 0, PathKind::Outer),
            square(0.4, 0, PathKind::Infill),
        ]);
        let s = job.stats(&never).unwrap();
        let sum_seconds: f64 = s.by_kind.iter().map(|k| k.seconds).sum();
        let sum_mm: f64 = s.by_kind.iter().map(|k| k.mm).sum();
        assert!((sum_seconds - s.seconds).abs() <= 1e-9 * s.seconds.max(1.0));
        assert!((sum_mm - s.print_mm).abs() < 1e-9);
        assert!((s.by_kind[PathKind::Outer.index()].mm - 80.0).abs() < 1e-9);
        assert!((s.by_kind[PathKind::Infill.index()].mm - 80.0).abs() < 1e-9);
        assert_eq!(s.by_kind[PathKind::Inner.index()], KindTotal::default());
        assert_eq!(s.by_kind[PathKind::Spiral.index()], KindTotal::default());
    }

    #[test]
    fn stats_filament_equals_formula() {
        let job = job_with(vec![square(0.2, 0, PathKind::Outer)]);
        let s = job.stats(&never).unwrap();
        let expected = extrusion_e(80.0, 0.42, 0.2, 1.75);
        assert!((s.filament_mm - expected).abs() < 1e-9);
        assert!(s.seconds > 0.0);
        assert!((s.print_mm - 80.0).abs() < 1e-9);
    }

    #[test]
    fn render_always_sets_body_units_xyz_and_extruder_mode() {
        for relative in [false, true] {
            for mode in [ScriptMode::Auto, ScriptMode::AutoPlus, ScriptMode::Custom] {
                let mut job = job_with(vec![square(0.2, 0, PathKind::Outer)]);
                job.profile.relative_e = relative;
                job.start = Script {
                    mode,
                    text: "G28\nG20\nG91\nM83\nM82".into(),
                };
                let (text, _) = job.render(&never).unwrap();
                let wanted = if relative { "M83" } else { "M82" };
                let body = text.find(";BODY-START").unwrap();
                let head = &text[..body];
                let last_mode = head
                    .lines()
                    .rfind(|l| l.starts_with("M82") || l.starts_with("M83"))
                    .unwrap();
                assert!(
                    last_mode.starts_with(wanted),
                    "{mode:?} {relative}: {last_mode}"
                );
                let units = head.rfind("G21").unwrap();
                let xyz = head.rfind("G90").unwrap();
                let extrusion = head.rfind(wanted).unwrap();
                let reset = head.rfind("G92 E0").unwrap();
                assert!(units < xyz && xyz < extrusion && extrusion < reset);
                if mode != ScriptMode::Auto {
                    assert!(head.rfind("G20").unwrap() < units);
                    assert!(head.rfind("G91").unwrap() < xyz);
                } else {
                    assert!(!head.contains("G20"));
                    assert!(!head.contains("G91"));
                }
            }
        }
    }

    #[test]
    fn absolute_e_increases_and_relative_e_is_per_move() {
        let mut job = job_with(vec![square(0.2, 0, PathKind::Outer)]);
        let (abs, _) = job.render(&never).unwrap();
        let body = abs.split(";BODY-START").nth(1).unwrap();
        let es: Vec<f64> = body
            .lines()
            .filter(|l| l.starts_with("G1 X"))
            .filter_map(|l| l.split(" E").nth(1)?.split(' ').next()?.parse().ok())
            .collect();
        assert!(es.windows(2).all(|w| w[1] >= w[0]));
        job.profile.relative_e = true;
        let (rel, _) = job.render(&never).unwrap();
        assert!(rel.contains("M83"));
        assert!(!rel.contains("\nM82"));
    }

    #[test]
    fn origin_center_adds_half_the_bed() {
        let mut job = job_with(vec![PathSeg {
            pts: vec![[-10.0, -10.0, 0.2], [10.0, -10.0, 0.2]],
            kind: PathKind::Outer,
            layer: 0,
            rank: 0,
            closed: false,
        }]);
        job.printer = Printer::from_preset(Preset::BambuA1MiniCenter);
        let (text, _) = job.render(&never).unwrap();
        assert!(text.contains("X80.000 Y80.000"), "{text}");
        assert!(text.contains("X100.000 Y80.000"));
    }

    #[test]
    fn safety_flags_outside_bed_nan_and_overextrusion() {
        let mut job = job_with(vec![PathSeg {
            pts: vec![[-5.0, 10.0, 0.2], [400.0, 10.0, 0.2]],
            kind: PathKind::Outer,
            layer: 0,
            rank: 0,
            closed: false,
        }]);
        let issues = job.check(&never).unwrap();
        assert!(issues.iter().any(|i| i.error && i.text.contains("ベッド")));
        assert!(job.render(&never).is_err());

        job.paths[0].pts[1][0] = f64::NAN;
        let issues = job.check(&never).unwrap();
        assert!(
            issues
                .iter()
                .any(|i| i.error && i.text.contains("数値でない"))
        );

        let mut over = job_with(vec![square(0.2, 0, PathKind::Outer)]);
        over.profile.width = 2.0;
        assert!(
            over.check(&never)
                .unwrap()
                .iter()
                .any(|i| i.error && i.text.contains("過押出"))
        );
    }

    #[test]
    fn safety_flags_travel_across_printed_wall_without_hop() {
        // A wall along y = 40, then a short path below it and one above it.
        let a = PathSeg {
            pts: vec![[20.0, 40.0, 0.2], [60.0, 40.0, 0.2]],
            kind: PathKind::Outer,
            layer: 0,
            rank: 0,
            closed: false,
        };
        let b = PathSeg {
            pts: vec![[40.0, 10.0, 0.2], [40.0, 20.0, 0.2]],
            kind: PathKind::Outer,
            layer: 0,
            rank: 0,
            closed: false,
        };
        let c = PathSeg {
            pts: vec![[40.0, 60.0, 0.2], [40.0, 70.0, 0.2]],
            kind: PathKind::Outer,
            layer: 0,
            rank: 0,
            closed: false,
        };
        let mut job = job_with(vec![a, b, c]);
        let issues = job.check(&never).unwrap();
        assert!(
            issues.iter().any(|i| i.text.contains("横切る")),
            "{issues:?}"
        );
        job.profile.hop_mm = 1.0;
        let issues = job.check(&never).unwrap();
        assert!(
            !issues.iter().any(|i| i.text.contains("横切る")),
            "{issues:?}"
        );
    }

    #[test]
    fn safety_flags_travel_across_wall_away_from_midpoint() {
        // The wall passes through x = 50, which the old three-point registration missed.
        let mut job = job_with(vec![
            line_seg(20.0, 40.0, 60.0, 40.0, 0.2),
            line_seg(50.0, 10.0, 50.0, 20.0, 0.2),
            line_seg(50.0, 60.0, 50.0, 70.0, 0.2),
        ]);
        let issues = job.check(&never).unwrap();
        assert!(
            issues.iter().any(|i| i.text.contains("横切る")),
            "{issues:?}"
        );
        job.profile.hop_mm = 1.0;
        let issues = job.check(&never).unwrap();
        assert!(
            !issues.iter().any(|i| i.text.contains("横切る")),
            "{issues:?}"
        );
    }

    #[test]
    fn safety_flags_travel_across_long_oblique_wall() {
        let wall = line_seg(12.0, 14.0, 154.0, 86.0, 0.2);
        let below = line_seg(101.0, 10.0, 101.0, 20.0, 0.2);
        let above = line_seg(101.0, 120.0, 101.0, 130.0, 0.2);
        let job = job_with(vec![wall.clone(), below, above]);
        let issues = job.check(&never).unwrap();
        assert!(
            issues.iter().any(|i| i.text.contains("横切る")),
            "{issues:?}"
        );

        let job = job_with(vec![wall]);
        let grid = job.wall_grid(&never).unwrap().unwrap();
        // x = 73 and x = 101 cross the wall away from its midpoint and grid corners.
        assert!(crosses_wall(&grid, [73.0, 20.0, 0.2], [73.0, 80.0, 0.2]));
        assert!(crosses_wall(&grid, [101.0, 20.0, 0.2], [101.0, 120.0, 0.2]));
        // Above the wall, before the wall ends in x, or stopping short does not cross.
        assert!(!crosses_wall(&grid, [73.0, 20.0, 0.4], [73.0, 80.0, 0.4]));
        assert!(!crosses_wall(&grid, [5.0, 20.0, 0.2], [5.0, 80.0, 0.2]));
        assert!(!crosses_wall(&grid, [50.0, 10.0, 0.2], [50.0, 30.0, 0.2]));
    }

    #[test]
    fn safety_flags_travel_crossing_wall_at_grid_corner() {
        // Two diagonals meeting at (40, 40), a corner of the 2 mm grid.
        let job = job_with(vec![
            line_seg(30.0, 30.0, 50.0, 50.0, 0.2),
            line_seg(20.0, 50.0, 30.0, 50.0, 0.2),
            line_seg(50.0, 30.0, 60.0, 30.0, 0.2),
        ]);
        let issues = job.check(&never).unwrap();
        assert!(
            issues.iter().any(|i| i.text.contains("横切る")),
            "{issues:?}"
        );
    }

    #[test]
    fn safety_flags_audit_travel_through_grid_corner_wall_end() {
        // Audit repro: the wall ends at (100, 100), a 2 mm grid corner, and the
        // travel crosses that corner outside the 3 mm end margin.
        let job = job_with(vec![line_seg(100.0, 100.0, 160.0, 160.0, 0.2)]);
        let grid = job.wall_grid(&never).unwrap().unwrap();
        assert!(grid.contains_key(&(50, 50)));
        assert!(crosses_wall(&grid, [90.0, 120.0, 0.2], [110.0, 80.0, 0.2]));
        assert!(crosses_wall(&grid, [110.0, 80.0, 0.2], [90.0, 120.0, 0.2]));
        // Perpendicular crossing through the same corner from both directions.
        assert!(crosses_wall(&grid, [110.0, 90.0, 0.2], [90.0, 110.0, 0.2]));
        assert!(crosses_wall(&grid, [90.0, 110.0, 0.2], [110.0, 90.0, 0.2]));
        // Passing above the wall still does not count as a crossing.
        assert!(!crosses_wall(&grid, [90.0, 120.0, 0.4], [110.0, 80.0, 0.4]));
    }

    #[test]
    fn segment_cells_stay_within_unit_interval_at_grid_corner_endpoints() {
        for (from, to) in [
            ([90.0, 120.0], [110.0, 80.0]),
            ([110.0, 80.0], [90.0, 120.0]),
        ] {
            let mut cells = Vec::new();
            let complete = for_segment_cells(from, to, 100, |key, t0, t1| {
                assert!((0.0..=1.0).contains(&t0), "{key:?} t0={t0}");
                assert!((0.0..=1.0).contains(&t1), "{key:?} t1={t1}");
                assert!(t0 <= t1, "{key:?} {t0}..{t1}");
                cells.push(key);
                true
            });
            assert!(complete);
            assert!(cells.contains(&cell(from[0], from[1])));
            assert!(cells.contains(&cell(to[0], to[1])));
            assert!(cells.contains(&(50, 50)));
        }
    }

    #[test]
    fn safety_flags_wall_endpoint_grid_corner_crossings_consistently() {
        let travels = [
            ([90.0, 120.0, 0.2], [110.0, 80.0, 0.2]),
            ([110.0, 80.0, 0.2], [90.0, 120.0, 0.2]),
            ([90.0, 80.0, 0.2], [110.0, 120.0, 0.2]),
            ([110.0, 120.0, 0.2], [90.0, 80.0, 0.2]),
            ([110.0, 90.0, 0.2], [90.0, 110.0, 0.2]),
            ([90.0, 110.0, 0.2], [110.0, 90.0, 0.2]),
            ([110.0, 100.0, 0.2], [90.0, 100.0, 0.2]),
            ([90.0, 100.0, 0.2], [110.0, 100.0, 0.2]),
            ([100.0, 110.0, 0.2], [100.0, 90.0, 0.2]),
            ([100.0, 90.0, 0.2], [100.0, 110.0, 0.2]),
        ];
        let walls = [
            line_seg(100.0, 100.0, 160.0, 160.0, 0.2),
            line_seg(160.0, 160.0, 100.0, 100.0, 0.2),
            line_seg(100.0, 100.0, 160.0, 100.0, 0.2),
            line_seg(160.0, 100.0, 100.0, 100.0, 0.2),
            line_seg(100.0, 100.0, 100.0, 160.0, 0.2),
            line_seg(100.0, 160.0, 100.0, 100.0, 0.2),
            line_seg(100.0, 100.0, 40.0, 40.0, 0.2),
            line_seg(40.0, 40.0, 100.0, 100.0, 0.2),
        ];
        for wall in walls {
            let job = job_with(vec![wall]);
            let grid = job.wall_grid(&never).unwrap().unwrap();
            assert!(grid.contains_key(&(50, 50)));
            for &(from, to) in &travels {
                assert!(
                    crosses_wall(&grid, from, to),
                    "wall grid missed grid-corner crossing {from:?} -> {to:?}"
                );
            }
        }
    }

    #[test]
    fn safety_flags_audit_grid_corner_travel_with_check_and_hop() {
        let mut job = job_with(vec![
            line_seg(100.0, 100.0, 160.0, 160.0, 0.2),
            line_seg(160.0, 150.0, 90.0, 120.0, 0.2),
            line_seg(110.0, 80.0, 110.0, 70.0, 0.2),
        ]);
        let issues = job.check(&never).unwrap();
        assert!(
            issues.iter().any(|i| i.text.contains("横切る")),
            "{issues:?}"
        );
        job.profile.hop_mm = 1.0;
        let issues = job.check(&never).unwrap();
        assert!(
            !issues.iter().any(|i| i.text.contains("横切る")),
            "{issues:?}"
        );
    }

    #[test]
    fn safety_ignores_travel_parallel_to_or_above_wall() {
        let wall = || line_seg(20.0, 40.0, 60.0, 40.0, 0.2);
        let parallel = job_with(vec![
            wall(),
            line_seg(20.0, 20.0, 30.0, 20.0, 0.2),
            line_seg(50.0, 20.0, 60.0, 20.0, 0.2),
        ]);
        let issues = parallel.check(&never).unwrap();
        assert!(
            !issues.iter().any(|i| i.text.contains("横切る")),
            "{issues:?}"
        );

        let above = job_with(vec![
            wall(),
            line_seg(50.0, 10.0, 50.0, 20.0, 0.4),
            line_seg(50.0, 60.0, 50.0, 70.0, 0.4),
        ]);
        let issues = above.check(&never).unwrap();
        assert!(
            !issues.iter().any(|i| i.text.contains("横切る")),
            "{issues:?}"
        );
    }

    #[test]
    fn retract_and_hop_are_written_for_long_travel() {
        let mut job = job_with(vec![
            square(0.2, 0, PathKind::Outer),
            PathSeg {
                pts: vec![[100.0, 100.0, 0.2], [110.0, 100.0, 0.2]],
                kind: PathKind::Outer,
                layer: 0,
                rank: 0,
                closed: false,
            },
        ]);
        job.profile.hop_mm = 0.4;
        let (text, stats) = job.render(&never).unwrap();
        assert!(text.contains("Z0.6000"));
        assert_eq!(stats.retractions, 1);
        assert!(
            text.lines()
                .any(|l| l.starts_with("G1 E") && l.contains("F1800"))
        );
    }

    #[test]
    fn split_limits_length_and_keeps_total_length() {
        let mut job = job_with(vec![square(0.2, 0, PathKind::Outer)]);
        job.apply_split(15.0, 0.0, &never).unwrap();
        assert!(job.paths.len() >= 6);
        let total: f64 = job.paths.iter().map(PathSeg::length).sum();
        assert!((total - 80.0).abs() < 1e-6, "{total}");
        assert!(job.paths.iter().all(|p| p.length() <= 15.0 + 1e-6));
        assert!(job.apply_split(0.1, 0.0, &never).is_err());
    }

    #[test]
    fn sort_nearest_starts_near_head_and_never_crosses_layers() {
        let far = PathSeg {
            pts: vec![[100.0, 100.0, 0.2], [110.0, 100.0, 0.2]],
            kind: PathKind::Outer,
            layer: 0,
            rank: 0,
            closed: false,
        };
        let near = PathSeg {
            pts: vec![[10.0, 10.0, 0.2], [20.0, 10.0, 0.2]],
            kind: PathKind::Outer,
            layer: 0,
            rank: 0,
            closed: false,
        };
        let upper = PathSeg {
            pts: vec![[0.0, 0.0, 0.4], [1.0, 0.0, 0.4]],
            kind: PathKind::Outer,
            layer: 1,
            rank: 0,
            closed: false,
        };
        let mut job = job_with(vec![far, upper.clone(), near]);
        job.sort_nearest(&never).unwrap();
        assert_eq!(job.paths.len(), 3);
        assert_eq!(job.paths[2].layer, upper.layer);
        // Layer 0 is two paths in some order; the second begins at the closest end.
        assert_eq!(job.paths[0].layer, 0);
        assert_eq!(job.paths[1].layer, 0);
    }

    #[test]
    fn sort_reverses_open_path_when_the_end_is_nearer() {
        let a = PathSeg {
            pts: vec![[0.0, 0.0, 0.2], [10.0, 0.0, 0.2]],
            kind: PathKind::Infill,
            layer: 0,
            rank: 0,
            closed: false,
        };
        let b = PathSeg {
            pts: vec![[50.0, 0.0, 0.2], [11.0, 0.0, 0.2]],
            kind: PathKind::Infill,
            layer: 0,
            rank: 0,
            closed: false,
        };
        let mut job = job_with(vec![a, b]);
        job.sort_nearest(&never).unwrap();
        assert_eq!(job.paths[1].pts.first().map(|p| p[0]), Some(11.0));
    }

    #[test]
    fn nonplanar_changes_z_after_start_layer_only() {
        let mut job = job_with(vec![
            square(0.2, 0, PathKind::Outer),
            square(0.4, 3, PathKind::Outer),
        ]);
        job.apply_nonplanar(
            Nonplanar {
                mode: 0,
                amplitude: 2.0,
                wavelength: 20.0,
                phase_deg: 0.0,
                start_layer: 3,
                fade_layers: 1,
            },
            &never,
        )
        .unwrap();
        assert!(job.paths[0].pts.iter().all(|p| (p[2] - 0.2).abs() < 1e-12));
        let zs: Vec<f64> = job.paths[1].pts.iter().map(|p| p[2]).collect();
        assert!(zs.iter().any(|z| (*z - 0.4).abs() > 0.5));
        assert!(zs.iter().all(|z| (*z - 0.4).abs() <= 2.0 + 1e-9));
    }

    #[test]
    fn texture_keeps_closed_wall_seamless_and_bounded() {
        let mut job = job_with(vec![square(0.2, 0, PathKind::Outer)]);
        job.apply_texture(
            Texture {
                mode: 0,
                amplitude: 1.0,
                wavelength: 10.0,
                z_wavelength: 0.0,
                twist_deg: 0.0,
            },
            &never,
        )
        .unwrap();
        let path = &job.paths[0];
        assert!(path.pts.len() > 40);
        // Outward only by at most the amplitude (plus corner slack).
        for p in &path.pts {
            assert!(p[0] > 20.0 - 2.5 && p[0] < 40.0 + 2.5);
        }
        assert!(path.pts.iter().all(|p| p.iter().all(|v| v.is_finite())));
    }

    fn nonplanar(amplitude: f64, wavelength: f64, phase_deg: f64) -> Nonplanar {
        Nonplanar {
            mode: 0,
            amplitude,
            wavelength,
            phase_deg,
            start_layer: 0,
            fade_layers: 1,
        }
    }

    fn texture(amplitude: f64, wavelength: f64, z_wavelength: f64, twist_deg: f64) -> Texture {
        Texture {
            mode: 0,
            amplitude,
            wavelength,
            z_wavelength,
            twist_deg,
        }
    }

    #[test]
    fn split_rejects_invalid_parameters_before_changing_paths() {
        for bad in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            0.0,
            -1.0,
            1000.5,
        ] {
            let mut job = job_with(vec![square(0.2, 0, PathKind::Outer)]);
            let before = job.paths.clone();
            let err = job.apply_split(bad, 0.0, &never).unwrap_err();
            assert!(err.contains("最大長"), "{bad}: {err}");
            assert!(err.contains("1〜1000"), "{bad}: {err}");
            assert_eq!(job.paths, before, "{bad}");
        }
        for bad in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            -0.5,
            179.5,
            180.0,
            360.0,
        ] {
            let mut job = job_with(vec![square(0.2, 0, PathKind::Outer)]);
            let before = job.paths.clone();
            let err = job.apply_split(10.0, bad, &never).unwrap_err();
            assert!(err.contains("角で分ける角度"), "{bad}: {err}");
            assert!(err.contains("0〜179"), "{bad}: {err}");
            assert_eq!(job.paths, before, "{bad}");
        }
        for (max_len, corner_deg) in [(1.0, 0.0), (1000.0, 179.0)] {
            let mut job = job_with(vec![square(0.2, 0, PathKind::Outer)]);
            job.apply_split(max_len, corner_deg, &never)
                .unwrap_or_else(|e| panic!("{max_len} {corner_deg}: {e}"));
        }
    }

    #[test]
    fn nonplanar_rejects_invalid_parameters_before_changing_paths() {
        let base = nonplanar(2.0, 20.0, 0.0);
        let mut cases: Vec<(Nonplanar, &str, &str)> = Vec::new();
        for mode in [NONPLANAR_MODE_MAX + 1, u8::MAX] {
            cases.push((Nonplanar { mode, ..base }, "モード", "0〜3"));
        }
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -20.1, 20.5] {
            cases.push((
                Nonplanar {
                    amplitude: bad,
                    ..base
                },
                "振幅",
                "-20〜20",
            ));
        }
        for bad in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            0.0,
            -3.0,
            0.99,
            1000.5,
        ] {
            cases.push((
                Nonplanar {
                    wavelength: bad,
                    ..base
                },
                "波長",
                "1〜1000",
            ));
        }
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -360.5, 360.5] {
            cases.push((
                Nonplanar {
                    phase_deg: bad,
                    ..base
                },
                "位相",
                "-360〜360",
            ));
        }
        cases.push((
            Nonplanar {
                start_layer: NONPLANAR_LAYER_MAX + 1,
                ..base
            },
            "開始する層",
            "0〜3000",
        ));
        cases.push((
            Nonplanar {
                fade_layers: 0,
                ..base
            },
            "フェード層数",
            "1〜3000",
        ));
        cases.push((
            Nonplanar {
                fade_layers: NONPLANAR_LAYER_MAX + 1,
                ..base
            },
            "フェード層数",
            "1〜3000",
        ));
        for (np, label, range) in cases {
            let mut job = job_with(vec![
                square(0.2, 0, PathKind::Outer),
                square(0.4, 1, PathKind::Outer),
            ]);
            let before = job.paths.clone();
            let err = job.apply_nonplanar(np, &never).unwrap_err();
            assert!(err.contains(label), "{np:?}: {err}");
            assert!(err.contains(range), "{np:?}: {err}");
            assert_eq!(job.paths, before, "{np:?}");
        }
        // Valid boundaries are accepted and keep every coordinate finite.
        let valid = [
            Nonplanar {
                mode: 0,
                amplitude: -20.0,
                wavelength: 1.0,
                phase_deg: -360.0,
                start_layer: 0,
                fade_layers: 1,
            },
            Nonplanar {
                mode: 1,
                amplitude: 20.0,
                wavelength: 1.0,
                phase_deg: 360.0,
                start_layer: 0,
                fade_layers: NONPLANAR_LAYER_MAX,
            },
            Nonplanar {
                mode: 2,
                amplitude: 0.0,
                wavelength: 1000.0,
                phase_deg: -360.0,
                start_layer: 0,
                fade_layers: 1,
            },
            Nonplanar {
                mode: NONPLANAR_MODE_MAX,
                amplitude: 20.0,
                wavelength: 1000.0,
                phase_deg: 360.0,
                start_layer: NONPLANAR_LAYER_MAX,
                fade_layers: NONPLANAR_LAYER_MAX,
            },
        ];
        for np in valid {
            let mut job = job_with(vec![
                square(0.2, 0, PathKind::Outer),
                square(0.4, 1, PathKind::Outer),
            ]);
            job.apply_nonplanar(np, &never)
                .unwrap_or_else(|e| panic!("{np:?}: {e}"));
            assert!(
                job.paths
                    .iter()
                    .flat_map(|p| p.pts.iter())
                    .all(|p| p.iter().all(|v| v.is_finite())),
                "{np:?}"
            );
        }
    }

    #[test]
    fn texture_rejects_invalid_parameters_before_changing_paths() {
        let base = texture(1.0, 10.0, 0.0, 0.0);
        let mut cases: Vec<(Texture, &str, &str)> = Vec::new();
        for mode in [TEXTURE_MODE_MAX + 1, u8::MAX] {
            cases.push((Texture { mode, ..base }, "モード", "0〜2"));
        }
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.1, 20.5] {
            cases.push((
                Texture {
                    amplitude: bad,
                    ..base
                },
                "振幅",
                "0〜20",
            ));
        }
        for bad in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            0.0,
            -1.0,
            0.5,
            200.5,
        ] {
            cases.push((
                Texture {
                    wavelength: bad,
                    ..base
                },
                "波長",
                "1〜200",
            ));
        }
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.1, 500.5] {
            cases.push((
                Texture {
                    z_wavelength: bad,
                    ..base
                },
                "縦の波長",
                "0〜500",
            ));
        }
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -360.5, 360.5] {
            cases.push((
                Texture {
                    twist_deg: bad,
                    ..base
                },
                "ねじり",
                "-360〜360",
            ));
        }
        for (tx, label, range) in cases {
            let mut job = job_with(vec![square(0.2, 0, PathKind::Outer)]);
            let before = job.paths.clone();
            let err = job.apply_texture(tx, &never).unwrap_err();
            assert!(err.contains(label), "{tx:?}: {err}");
            assert!(err.contains(range), "{tx:?}: {err}");
            assert_eq!(job.paths, before, "{tx:?}");
        }
        // Valid boundaries are accepted and keep every coordinate finite.
        let valid = [
            Texture {
                mode: 0,
                amplitude: 0.0,
                wavelength: 1.0,
                z_wavelength: 0.0,
                twist_deg: -360.0,
            },
            Texture {
                mode: 1,
                amplitude: 20.0,
                wavelength: 1.0,
                z_wavelength: 500.0,
                twist_deg: 0.0,
            },
            Texture {
                mode: 0,
                amplitude: 0.0,
                wavelength: 200.0,
                z_wavelength: 0.0,
                twist_deg: 360.0,
            },
            Texture {
                mode: TEXTURE_MODE_MAX,
                amplitude: 20.0,
                wavelength: 200.0,
                z_wavelength: 500.0,
                twist_deg: 360.0,
            },
        ];
        for tx in valid {
            let mut job = job_with(vec![square(0.2, 0, PathKind::Outer)]);
            job.apply_texture(tx, &never)
                .unwrap_or_else(|e| panic!("{tx:?}: {e}"));
            assert!(
                job.paths
                    .iter()
                    .flat_map(|p| p.pts.iter())
                    .all(|p| p.iter().all(|v| v.is_finite())),
                "{tx:?}"
            );
        }
    }

    #[test]
    fn script_validation_rejects_control_characters_and_long_text() {
        assert!(validate_script("G28\nM104 S200").is_ok());
        assert!(validate_script("G28\u{0}").is_err());
        assert!(validate_script(&"G".repeat(MAX_SCRIPT_BYTES + 1)).is_err());
        assert!(validate_script(&"G".repeat(400)).is_err());
    }

    #[test]
    fn preview_colours_by_speed_and_respects_the_limit() {
        let mut job = job_with(vec![
            square(0.2, 0, PathKind::Outer),
            square(0.4, 1, PathKind::Infill),
        ]);
        job.preview = Some(Preview {
            color_by: ColorBy::Speed,
            show_travel: true,
        });
        let all = job.preview_segments(1000);
        assert!(all.len() >= 8);
        assert!(
            all.iter()
                .map(|s| s.2)
                .collect::<std::collections::HashSet<_>>()
                .len()
                >= 2
        );
        let few = job.preview_segments(3);
        assert!(few.len() <= 5);
    }

    #[test]
    fn clay_job_has_no_heaters_or_fan() {
        let mut job = GcodeJob::new(Printer::from_preset(Preset::TronxyMoore1Clay));
        job.paths = vec![square(1.0, 0, PathKind::Outer)];
        let (text, _) = job.render(&never).unwrap();
        assert!(!text.contains("M104") && !text.contains("M140") && !text.contains("M106"));
        assert!(text.contains("M83") && text.contains("G92 E0"));
    }

    /// Value after a G-code word letter, e.g. `X12.5` gives 12.5.
    fn word(line: &str, key: char) -> Option<f64> {
        line.split_whitespace()
            .find_map(|w| w.strip_prefix(key).and_then(|v| v.parse().ok()))
    }

    #[test]
    fn every_table_entry_stays_in_bed_and_temperature_limits() {
        for spec in table::PRINTERS {
            let printer = Printer::from_spec(spec);
            let heated = printer.heated;
            let mut job = GcodeJob::new(printer);
            job.profile = Profile::for_printer(&job.printer);
            let z = job.profile.layer_h;
            job.paths = vec![square(z, 0, PathKind::Outer)];
            let (text, _) = job
                .render(&never)
                .unwrap_or_else(|e| panic!("{}: {e}", spec.id));
            let bed = job.printer.bed;
            let body = text.find(";BODY-START").unwrap_or(text.len());
            for line in text[..body].lines().chain(text[body..].lines()) {
                if line.starts_with("G0 ") || line.starts_with("G1 ") {
                    if let Some(x) = word(line, 'X') {
                        assert!((0.0..=bed[0]).contains(&x), "{}: {line}", spec.id);
                    }
                    if let Some(y) = word(line, 'Y') {
                        assert!((0.0..=bed[1]).contains(&y), "{}: {line}", spec.id);
                    }
                }
                if line.starts_with("M104 ") || line.starts_with("M109 ") {
                    let s = word(line, 'S').unwrap_or(0.0);
                    assert!(s <= spec.nozzle_c_max, "{}: {line}", spec.id);
                }
                if line.starts_with("M140 ") || line.starts_with("M190 ") {
                    let s = word(line, 'S').unwrap_or(0.0);
                    assert!(s <= spec.bed_c_max, "{}: {line}", spec.id);
                }
            }
            if heated {
                let line_of = |prefix: &str| text.lines().position(|l| l.starts_with(prefix));
                let heat = line_of("M109 ").unwrap_or(usize::MAX);
                let bed_wait = line_of("M190 ").unwrap_or(usize::MAX);
                let first_e = line_of("G1 ").unwrap_or(usize::MAX);
                assert!(
                    heat < first_e && bed_wait < first_e,
                    "{}: extrusion before heating finished",
                    spec.id
                );
            } else {
                assert!(
                    !text.contains("M109") && !text.contains("M104"),
                    "{}",
                    spec.id
                );
            }
        }
    }

    #[test]
    fn marlin_levels_after_homing_and_bambu_warns() {
        let mut spec = table::PRINTERS[4].clone();
        spec.has_auto_leveling = true;
        let spec: &'static PrinterSpec = Box::leak(Box::new(spec));
        let mut job = GcodeJob::new(Printer::from_spec(spec));
        job.profile = Profile::for_printer(&job.printer);
        job.paths = vec![square(0.2, 0, PathKind::Outer)];
        let (text, _) = job.render(&never).unwrap_or_else(|e| panic!("{e}"));
        let body = text.find(";BODY-START").unwrap_or(text.len());
        let head = &text[..body];
        let home = head.find("G28").unwrap_or(usize::MAX);
        let level = head.find("G29").unwrap_or(0);
        assert!(home < level && level != 0, "levelling must follow homing");
        assert!(head.find("M109").unwrap_or(0) < home, "heat before homing");
        let mut bambu = GcodeJob::new(Printer::from_preset(Preset::BambuA1MiniCorner));
        bambu.paths = vec![square(0.2, 0, PathKind::Outer)];
        let (bambu_text, _) = bambu.render(&never).unwrap_or_else(|e| panic!("{e}"));
        assert!(bambu_text.contains("警告"));
        assert!(!bambu_text.contains("G29"));
    }

    #[test]
    fn klipper_uses_macros_only_when_enabled() {
        let mut spec = table::PRINTERS[4].clone();
        spec.firmware = Firmware::Klipper;
        spec.has_auto_leveling = true;
        let spec: &'static PrinterSpec = Box::leak(Box::new(spec));
        let mut printer = Printer::from_spec(spec);
        printer.use_klipper_macros = true;
        let mut job = GcodeJob::new(printer.clone());
        job.profile = Profile::for_printer(&job.printer);
        job.paths = vec![square(0.2, 0, PathKind::Outer)];
        let (text, _) = job.render(&never).unwrap_or_else(|e| panic!("{e}"));
        assert!(text.contains("PRINT_START") && text.contains("PRINT_END"));
        assert!(!text.contains("G28 ") && !text.contains("BED_MESH_CALIBRATE"));

        printer.use_klipper_macros = false;
        job.printer = printer;
        let (text, _) = job.render(&never).unwrap_or_else(|e| panic!("{e}"));
        assert!(!text.contains("PRINT_START"));
        assert!(text.contains("G28 ") && text.contains("BED_MESH_CALIBRATE"));
        assert!(text.contains("M84"));
    }

    #[test]
    fn hostile_job_never_panics() {
        let mut job = job_with(vec![PathSeg {
            pts: vec![],
            kind: PathKind::Outer,
            layer: u32::MAX,
            rank: 0,
            closed: true,
        }]);
        assert!(job.check(&never).is_ok());
        assert!(job.stats(&never).is_ok());
        assert!(job.render(&never).is_err());
        job.paths.push(PathSeg {
            pts: vec![[1e300, 0.0, 0.0], [0.0, f64::INFINITY, 0.0]],
            kind: PathKind::Spiral,
            layer: 0,
            rank: 0,
            closed: true,
        });
        assert!(job.render(&never).is_err());
        let _ = job.preview_segments(10);
        let _ = job.summary();
    }

    #[test]
    fn preflight_rejects_generated_out_of_bounds_travel() {
        // With no hop, the first move stays at the path height and fits the 180 mm bed.
        let job = job_with(vec![square(179.0, 0, PathKind::Outer)]);
        assert!(!job.check(&never).unwrap().iter().any(|i| i.error));
        assert!(job.render(&never).is_ok());

        let mut job = job_with(vec![
            square(0.2, 0, PathKind::Outer),
            square(179.0, 1, PathKind::Outer),
        ]);
        job.profile.hop_mm = 3.0;
        assert!(job.render(&never).is_err());
        job.profile.hop_mm = 0.0;
        assert!(!job.check(&never).unwrap().iter().any(|i| i.error));
    }

    #[test]
    fn first_travel_uses_hop_height_and_respects_the_bed_limit() {
        let mut job = job_with(vec![square(179.0, 0, PathKind::Outer)]);
        let (text, stats) = job.render(&never).unwrap();
        let body = text.split(";BODY-START").nth(1).unwrap();
        let first_g0 = body.lines().find(|l| l.starts_with("G0 ")).unwrap();
        assert!(first_g0.contains("Z179.0000"), "{first_g0}");
        assert_eq!(stats.travel_mm, 0.0);

        // Z = 179 + 1.0 reaches exactly the top of the bed.
        job.profile.hop_mm = 1.0;
        let (text, _) = job.render(&never).unwrap();
        assert!(text.contains("Z180.0000"), "{text}");

        job.profile.hop_mm = 1.01;
        assert!(job.render(&never).is_err());
        assert!(
            job.check(&never)
                .unwrap()
                .iter()
                .any(|i| i.error && i.text.contains("ベッド範囲外"))
        );
    }

    #[test]
    fn preflight_rejects_degenerate_paths_and_bad_flow_limits() {
        let mut path = square(0.2, 0, PathKind::Outer);
        path.pts.fill([20.0, 20.0, 0.2]);
        let job = job_with(vec![path]);
        assert!(job.render(&never).is_err());

        let mut job = job_with(vec![square(0.2, 0, PathKind::Outer)]);
        for invalid in [f64::NAN, f64::INFINITY, -1.0] {
            job.profile.max_flow_mm3_s = invalid;
            assert!(job.render(&never).is_err());
        }
        job.profile.max_flow_mm3_s = 0.0;
        assert!(job.render(&never).is_ok());
        assert!(job.check(&|| true).is_err());
    }

    #[test]
    fn preflight_diagnostic_handles_max_layer() {
        let mut job = job_with(vec![square(0.2, u32::MAX, PathKind::Outer)]);
        job.paths[0].pts[0][0] = f64::NAN;
        let issues = job.check(&never).unwrap();
        assert!(
            issues
                .iter()
                .any(|i| i.error && i.text.contains("4294967296"))
        );
    }

    #[test]
    fn bridge_pieces_split_only_at_range_edges() {
        let ranges = [(2.0, 5.0), (7.0, 8.0)];
        let mut cursor = 0;
        let pieces = bridge_pieces(&ranges, &mut cursor, 0.0, 10.0);
        let flags: Vec<bool> = pieces.iter().map(|p| p.2).collect();
        assert_eq!(flags, [false, true, false, true, false]);
        assert!((pieces[0].1 - 0.2).abs() < 1e-12);
        assert!((pieces[3].0 - 0.7).abs() < 1e-12);
        // A later edge that starts past every range keeps the cursor and gets one piece.
        let after = bridge_pieces(&ranges, &mut cursor, 10.0, 12.0);
        assert_eq!(after, vec![(0.0, 1.0, false)]);
    }

    #[test]
    fn cancel_stops_the_walk() {
        let job = job_with(vec![square(0.2, 0, PathKind::Outer); 5000]);
        assert!(job.stats(&|| true).is_err());
    }
    fn line_at(x: f64) -> PathSeg {
        PathSeg {
            pts: vec![[x, 10.0, 0.2], [x + 1.0, 10.0, 0.2]],
            kind: PathKind::Outer,
            layer: 0,
            rank: 0,
            closed: false,
        }
    }

    #[test]
    fn two_opt_shortens_travel_on_a_sample_and_keeps_the_bed() {
        // Visited in this order the head zig-zags across the bed.
        let xs = [0.0, 100.0, 10.0, 90.0, 20.0, 80.0];
        let mut job = job_with(xs.iter().map(|&x| line_at(x)).collect());
        let before = job.stats(&never).unwrap().travel_mm;
        let reversals = job.two_opt(&never).unwrap();
        let after = job.stats(&never).unwrap().travel_mm;
        assert!(reversals > 0);
        assert!(after < before, "travel {after} should be below {before}");
        let (text, _) = job.render(&never).unwrap();
        let bed = job.printer.bed;
        for line in text.lines().filter(|l| l.starts_with("G")) {
            for word in line.split_whitespace() {
                let axis = |c: char| word.strip_prefix(c).and_then(|v| v.parse::<f64>().ok());
                if let Some(x) = axis('X') {
                    assert!((0.0..=bed[0]).contains(&x), "X out of bed: {line}");
                }
                if let Some(y) = axis('Y') {
                    assert!((0.0..=bed[1]).contains(&y), "Y out of bed: {line}");
                }
            }
        }
    }

    #[test]
    fn skip_retract_keeps_retraction_only_for_travel_across_a_wall() {
        let inside = PathSeg {
            pts: vec![[26.0, 26.0, 0.2], [34.0, 34.0, 0.2]],
            kind: PathKind::Infill,
            layer: 0,
            rank: 1,
            closed: false,
        };
        let outside = PathSeg {
            pts: vec![[60.0, 30.0, 0.2], [70.0, 30.0, 0.2]],
            kind: PathKind::Outer,
            layer: 0,
            rank: 2,
            closed: false,
        };
        let mut job = job_with(vec![square(0.2, 0, PathKind::Outer), inside, outside]);
        let (_, plain) = job.render(&never).unwrap();
        job.profile.skip_retract_inside = true;
        let (_, skipped) = job.render(&never).unwrap();
        assert_eq!(plain.retractions, 2);
        assert_eq!(skipped.retractions, 1);
    }

    #[test]
    fn arcs_stay_within_tolerance_and_write_g2_or_g3() {
        // A half circle of radius 15 mm, 60 chords.
        let pts: Vec<[f64; 3]> = (0..=60)
            .map(|k| {
                let t = PI * k as f64 / 60.0;
                [50.0 + 15.0 * t.cos(), 50.0 + 15.0 * t.sin(), 0.2]
            })
            .collect();
        let tol = 0.02;
        let pieces = fit_arcs(&pts, tol);
        let covered: usize = pieces
            .iter()
            .map(|p| match p {
                Piece::Arc { first, last, .. } => last - first,
                Piece::Line(_) => 1,
            })
            .sum();
        assert_eq!(covered, 60);
        let mut longest = 0;
        for piece in &pieces {
            if let Piece::Arc {
                first,
                last,
                center,
                ..
            } = *piece
            {
                longest = longest.max(last - first);
                let r = (pts[first][0] - center[0]).hypot(pts[first][1] - center[1]);
                for p in &pts[first..=last] {
                    let d = (p[0] - center[0]).hypot(p[1] - center[1]);
                    assert!(
                        (d - r).abs() <= tol + 1e-9,
                        "point off the arc by {}",
                        d - r
                    );
                }
            }
        }
        assert!(longest >= 10, "expected a long arc, got {longest} segments");

        let mut job = job_with(vec![PathSeg {
            pts: pts.clone(),
            kind: PathKind::Outer,
            layer: 0,
            rank: 0,
            closed: false,
        }]);
        let (plain, _) = job.render(&never).unwrap();
        job.profile.arc_tol_mm = tol;
        let (arcs, _) = job.render(&never).unwrap();
        let lines = |t: &str| t.lines().filter(|l| l.starts_with("G1 ")).count();
        assert!(
            arcs.lines()
                .any(|l| l.starts_with("G2 ") || l.starts_with("G3 "))
        );
        assert!(lines(arcs.as_str()) < lines(plain.as_str()));
    }

    #[test]
    fn arc_fitting_rejects_coarse_and_asymmetric_chords() {
        let pts = |degrees: &[f64]| -> Vec<[f64; 3]> {
            degrees
                .iter()
                .map(|&d| {
                    let t = d.to_radians();
                    [30.0 + 10.0 * t.cos(), 30.0 + 10.0 * t.sin(), 0.2]
                })
                .collect()
        };
        for degrees in [[0.0, 10.0, 20.0, 180.0], [0.0, 60.0, 120.0, 180.0]] {
            let pieces = fit_arcs(&pts(&degrees), 0.001);
            assert_eq!(pieces.len(), 3, "{pieces:?}");
            assert!(
                pieces.iter().all(|p| matches!(*p, Piece::Line(_))),
                "{degrees:?}: {pieces:?}"
            );
        }
        // A 60 degree chord of radius 10 has a 1.34 mm sagitta. It only fits
        // when the tolerance is at least that gap.
        let coarse = pts(&[0.0, 60.0, 120.0, 180.0]);
        assert!(
            fit_arcs(&coarse, 1.0)
                .iter()
                .all(|p| matches!(*p, Piece::Line(_)))
        );
        let pieces = fit_arcs(&coarse, 1.4);
        assert_eq!(pieces.len(), 1, "{pieces:?}");
        assert!(
            matches!(
                pieces[0],
                Piece::Arc {
                    first: 0,
                    last: 3,
                    ..
                }
            ),
            "{pieces:?}"
        );

        // The rendered job uses lines, not an arc that would round the corners.
        let mut job = job_with(vec![PathSeg {
            pts: pts(&[0.0, 10.0, 20.0, 180.0]),
            kind: PathKind::Outer,
            layer: 0,
            rank: 0,
            closed: false,
        }]);
        job.profile.arc_tol_mm = 0.001;
        let (text, _) = job.render(&never).unwrap();
        assert!(
            !text
                .lines()
                .any(|l| l.starts_with("G2 ") || l.starts_with("G3 ")),
            "{text}"
        );
    }

    #[test]
    fn arc_fitting_rejects_chords_sweeping_more_than_half_a_turn() {
        let pts = |radius: f64, degrees: &[f64]| -> Vec<[f64; 3]> {
            degrees
                .iter()
                .map(|&d| {
                    let t = d.to_radians();
                    [30.0 + radius * t.cos(), 30.0 + radius * t.sin(), 0.2]
                })
                .collect()
        };
        // Radius 10, tolerance 0.02: the minor-side gap of a 6 degree chord is
        // only 0.014 mm, but the swept 354 degree arc goes almost 20 mm away from
        // that chord. Leading and trailing major chords in both directions must
        // stay straight lines.
        for degrees in [
            &[0.0, 354.0, 356.0, 358.0][..],
            &[0.0, 2.0, 4.0, 358.0][..],
            &[0.0, -354.0, -356.0, -358.0][..],
            &[0.0, -2.0, -4.0, -358.0][..],
        ] {
            let window = pts(10.0, degrees);
            assert!(arc_through(&window, 0.02).is_none(), "{degrees:?}");
            let pieces = fit_arcs(&window, 0.02);
            assert_eq!(pieces.len(), degrees.len() - 1, "{degrees:?}: {pieces:?}");
            assert!(
                pieces.iter().all(|p| matches!(*p, Piece::Line(_))),
                "{degrees:?}: {pieces:?}"
            );
        }
        let mut job = job_with(vec![PathSeg {
            pts: pts(10.0, &[0.0, 354.0, 356.0, 358.0]),
            kind: PathKind::Outer,
            layer: 0,
            rank: 0,
            closed: false,
        }]);
        job.profile.arc_tol_mm = 0.02;
        let (text, _) = job.render(&never).unwrap();
        assert!(
            !text
                .lines()
                .any(|l| l.starts_with("G2 ") || l.starts_with("G3 ")),
            "{text}"
        );

        // A major arc whose individual chords each sweep no more than half a turn
        // is still valid: 240 degrees in 60 degree chords.
        let major = pts(2.0, &[0.0, 60.0, 120.0, 180.0, 240.0]);
        let pieces = fit_arcs(&major, 0.4);
        assert_eq!(pieces.len(), 1, "{pieces:?}");
        assert!(
            matches!(
                pieces[0],
                Piece::Arc {
                    first: 0,
                    last: 4,
                    ccw: true,
                    ..
                }
            ),
            "{pieces:?}"
        );
        let mut job = job_with(vec![PathSeg {
            pts: major,
            kind: PathKind::Outer,
            layer: 0,
            rank: 0,
            closed: false,
        }]);
        job.profile.arc_tol_mm = 0.4;
        let (text, _) = job.render(&never).unwrap();
        assert!(text.lines().any(|l| l.starts_with("G3 ")), "{text}");
    }

    #[test]
    fn arc_extrusion_uses_arc_length_not_chord_sum() {
        let pts: Vec<[f64; 3]> = (0..=6)
            .map(|k| {
                let t = PI * k as f64 / 6.0;
                [50.0 + 10.0 * t.cos(), 50.0 + 10.0 * t.sin(), 0.2]
            })
            .collect();
        let arc_len = PI * 10.0;
        let chord_len = 6.0 * 2.0 * 10.0 * (PI / 12.0).sin();
        assert!(
            (arc_len - chord_len).abs() > 0.1,
            "{arc_len} vs {chord_len}"
        );
        for relative in [false, true] {
            let mut job = job_with(vec![PathSeg {
                pts: pts.clone(),
                kind: PathKind::Outer,
                layer: 0,
                rank: 0,
                closed: false,
            }]);
            job.profile.relative_e = relative;
            job.profile.arc_tol_mm = 0.5;
            let e_per_mm = extrusion_e(
                1.0,
                job.profile.width,
                job.profile.layer_h,
                job.printer.filament_d,
            ) * job.profile.flow_pct
                / 100.0;
            let (text, _) = job.render(&never).unwrap();
            let arcs: Vec<&str> = text
                .lines()
                .filter(|l| l.starts_with("G2 ") || l.starts_with("G3 "))
                .collect();
            assert_eq!(arcs.len(), 1, "{text}");
            assert!(arcs[0].starts_with("G3 "), "{}", arcs[0]);
            let e: f64 = arcs[0]
                .split_ascii_whitespace()
                .find_map(|w| w.strip_prefix('E'))
                .unwrap()
                .parse()
                .unwrap();
            let expected = arc_len * e_per_mm;
            assert!(
                (e - expected).abs() < 0.002,
                "relative={relative}: arc E {e}, expected {expected}"
            );
            assert!(
                (e - chord_len * e_per_mm).abs() > 0.005,
                "relative={relative}: arc E {e} still matches chord sum {}",
                chord_len * e_per_mm
            );
        }
    }

    #[test]
    fn compact_output_drops_repeated_words_and_keeps_stats() {
        let mut job = job_with(vec![square(0.2, 0, PathKind::Outer)]);
        let (plain, plain_stats) = job.render(&never).unwrap();
        job.profile.compact = true;
        let (compact, compact_stats) = job.render(&never).unwrap();
        assert!(compact.len() < plain.len());
        assert_eq!(plain_stats.print_mm, compact_stats.print_mm);
        assert_eq!(plain_stats.filament_mm, compact_stats.filament_mm);
    }
}

#[cfg(test)]
mod explicit_m600_guard_tests {
    use super::*;

    #[test]
    fn numbered_commands_and_comments() {
        assert!(contains_m600("N12 m0600 E5*42"));
        assert!(contains_m600("N12M600"));
        assert!(contains_m600("M 600"));
        assert!(contains_m600("; comment\rM600\r"));
        assert!(contains_m600("; comment\r\nM600\r\n"));
        assert!(!contains_m600("; M600\rG90\r"));
        assert!(!contains_m600("; M600\n(M600) G90\nM6000"));
    }

    #[test]
    fn klipper_macro_commands_ignore_comments_and_longer_names() {
        assert!(contains_klipper_macro("PRINT_END"));
        assert!(contains_klipper_macro("  print_start X0"));
        assert!(contains_klipper_macro("(PRINT_END) PRINT_END ; comment"));
        assert!(!contains_klipper_macro("; PRINT_END\nM84"));
        assert!(!contains_klipper_macro("(PRINT_END) G90\nM84"));
        assert!(!contains_klipper_macro("PRINT_END_X\nM84"));
    }

    #[test]
    fn scripts_do_not_bypass_the_firmware_gate() {
        let mut job = GcodeJob::new(Printer::from_preset(Preset::BambuA1MiniCorner));
        job.paths.push(PathSeg {
            pts: vec![[20.0, 20.0, 0.2], [30.0, 20.0, 0.2]],
            kind: PathKind::Outer,
            layer: 0,
            rank: 0,
            closed: false,
        });
        job.start = Script {
            mode: ScriptMode::AutoPlus,
            text: "N1 m600".into(),
        };
        assert!(job.render(&|| false).unwrap_err().contains("M600"));
        job.start.text = "; M600".into();
        assert!(
            !job.check(&|| false)
                .unwrap()
                .iter()
                .any(|i| i.error && i.text.contains("M600"))
        );
    }
}
