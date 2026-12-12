//! Read-only selected-value quality report. Existing geometry algorithms are reused;
//! no result here certifies printability or exact B-rep validity.
use crate::gh_nodes::overhang;
use crate::kernel_bridge::{self, BrepValue, tol};
use crate::mesh_fabrication::{audit, signed_volume, topology_summary};
use crate::mesh_geometry_checks::{nonadjacent_contacts, sampled_thickness};
use crate::model::{Mesh, Value};
use crate::print_info;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::fmt::Write as _;

const PENDING: &str = "前提検査が未完了です。";

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub bed_mm: [f64; 3],
    pub min_wall_mm: f64,
    pub overhang_deg: f64,
    pub samples: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            bed_mm: [180.; 3],
            min_wall_mm: 0.8,
            overhang_deg: 45.,
            samples: 128,
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<(), String> {
        if !self
            .bed_mm
            .iter()
            .chain(std::iter::once(&self.min_wall_mm))
            .all(|v| v.is_finite() && *v > 0. && *v <= 1e9)
            || !self.overhang_deg.is_finite()
            || !(0. ..=90.).contains(&self.overhang_deg)
            || !(1..=512).contains(&self.samples)
        {
            return Err("造形域・肉厚・角度・サンプル数の設定が無効です。".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Mesh,
    MeshBackedBrep,
    NativeBrep,
    LegacySolid,
    Surface,
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Check {
    MeshValidity,
    MeshClosure,
    LocalNormals,
    OutwardOrientation,
    SelfContact,
    Thickness,
    Tolerance,
    Dimensions,
    BedFit,
    Volume,
    Weight,
    Overhang,
    Colors,
    Units,
    NativeStructure,
    NativeClosure,
    Manufacturing,
}

impl Check {
    pub const ALL: [Self; 17] = [
        Self::MeshValidity,
        Self::MeshClosure,
        Self::LocalNormals,
        Self::OutwardOrientation,
        Self::SelfContact,
        Self::Thickness,
        Self::Tolerance,
        Self::Dimensions,
        Self::BedFit,
        Self::Volume,
        Self::Weight,
        Self::Overhang,
        Self::Colors,
        Self::Units,
        Self::NativeStructure,
        Self::NativeClosure,
        Self::Manufacturing,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::MeshValidity => "メッシュ構造・退化",
            Self::MeshClosure => "メッシュ閉殻性",
            Self::LocalNormals => "隣接面の法線整合",
            Self::OutwardOrientation => "外向き法線",
            Self::SelfContact => "自己接触・交差候補",
            Self::Thickness => "サンプル肉厚",
            Self::Tolerance => "許容誤差",
            Self::Dimensions => "寸法",
            Self::BedFit => "造形域",
            Self::Volume => "体積",
            Self::Weight => "重量",
            Self::Overhang => "張り出し",
            Self::Colors => "印刷色数",
            Self::Units => "出力単位",
            Self::NativeStructure => "ネイティブ B-rep 構造",
            Self::NativeClosure => "ネイティブ閉殻フラグ",
            Self::Manufacturing => "総合製造適合性",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

impl Severity {
    fn label(self) -> &'static str {
        match self {
            Self::Error => "エラー",
            Self::Warning => "警告",
            Self::Info => "情報",
        }
    }
}

/// Checked means a limited check was performed, not that the part passed all tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Checked,
    Defect,
    Approximate,
    Unchecked,
    Failed,
    Cancelled,
    NotApplicable,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Self::Checked => "限定検査済み",
            Self::Defect => "不適合検出",
            Self::Approximate => "近似・推定",
            Self::Unchecked => "未判定",
            Self::Failed => "検査失敗",
            Self::Cancelled => "中断",
            Self::NotApplicable => "対象外",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub check: Check,
    pub severity: Severity,
    pub status: Status,
    pub message: String,
    pub metrics: Json,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub schema_version: u32,
    pub source: Source,
    pub units: String,
    pub settings: Settings,
    pub cancelled: bool,
    pub printability_verified: bool,
    pub findings: Vec<Finding>,
}

impl Report {
    fn new(source: Source, settings: Settings) -> Self {
        Self {
            schema_version: 1,
            source,
            units: "mm".into(),
            settings,
            cancelled: false,
            printability_verified: false,
            findings: Check::ALL
                .iter()
                .map(|&check| Finding {
                    check,
                    severity: Severity::Warning,
                    status: Status::Unchecked,
                    message: PENDING.into(),
                    metrics: Json::Null,
                })
                .collect(),
        }
    }

    fn set(
        &mut self,
        check: Check,
        status: Status,
        severity: Severity,
        message: impl Into<String>,
        metrics: Json,
    ) {
        if let Some(f) = self.findings.iter_mut().find(|f| f.check == check) {
            *f = Finding {
                check,
                status,
                severity,
                message: message.into(),
                metrics,
            };
        }
    }

    fn checked(&mut self, check: Check, good: bool, message: &str, metrics: Json) {
        let (status, severity) = if good {
            (Status::Checked, Severity::Info)
        } else {
            (Status::Defect, Severity::Error)
        };
        self.set(check, status, severity, message, metrics);
    }

    fn approx(&mut self, check: Check, risk: bool, message: &str, metrics: Json) {
        let severity = if risk {
            Severity::Warning
        } else {
            Severity::Info
        };
        self.set(check, Status::Approximate, severity, message, metrics);
    }

    fn unknown(&mut self, check: Check, message: &str, metrics: Json) {
        self.set(
            check,
            Status::Unchecked,
            Severity::Warning,
            message,
            metrics,
        );
    }

    fn failed(&mut self, check: Check, reason: String, stop: &dyn Fn() -> bool) {
        let (status, severity) = if stop() {
            (Status::Cancelled, Severity::Warning)
        } else {
            (Status::Failed, Severity::Error)
        };
        self.set(check, status, severity, reason, Json::Null);
    }

    fn finish(mut self, stop: &dyn Fn() -> bool) -> Self {
        self.cancelled = stop() || self.findings.iter().any(|f| f.status == Status::Cancelled);
        if self.cancelled {
            for f in &mut self.findings {
                if f.status == Status::Unchecked && f.message == PENDING {
                    f.status = Status::Cancelled;
                    f.message = "中断のため未実行です。".into();
                }
            }
        }
        self.findings.sort_by_key(|f| f.severity);
        self
    }

    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "形状・製造品質診断 v{}", self.schema_version);
        let _ = writeln!(out, "対象: {:?} / モデル単位: {}", self.source, self.units);
        let _ = writeln!(
            out,
            "造形域 {:?} mm / 肉厚目標 {} mm / 張り出し角 {}° / 最大サンプル {}",
            self.settings.bed_mm,
            self.settings.min_wall_mm,
            self.settings.overhang_deg,
            self.settings.samples
        );
        out.push_str("注意: 製造適合性を保証しません。B-rep と表示三角形の結果は別です。\n");
        if self.cancelled {
            out.push_str("中断: 一部の検査は未完了です。\n");
        }
        for severity in [Severity::Error, Severity::Warning, Severity::Info] {
            let _ = writeln!(out, "\n【{}】", severity.label());
            for f in self.findings.iter().filter(|f| f.severity == severity) {
                let _ = writeln!(
                    out,
                    "{} [{}]: {}",
                    f.check.label(),
                    f.status.label(),
                    f.message
                );
                if !f.metrics.is_null() {
                    let _ = writeln!(out, "  {}", f.metrics);
                }
            }
        }
        out
    }
}

/// One evaluated value, not an assembly. No repairs, no geometry mutation.
pub fn inspect(
    value: &Value,
    settings: Settings,
    stop: &dyn Fn() -> bool,
) -> Result<Report, String> {
    settings.validate()?;
    let (source, mesh) = match value {
        Value::Mesh(m) => (Source::Mesh, Some(m.as_ref())),
        Value::Brep(b) if b.body().is_mesh() => {
            (Source::MeshBackedBrep, Some(b.preview().as_ref()))
        }
        Value::Brep(b) => (Source::NativeBrep, Some(b.preview().as_ref())),
        Value::Solid(s) => (Source::LegacySolid, Some(s.preview().as_ref())),
        Value::Surface(s) => (Source::Surface, Some(s.preview().as_ref())),
        _ => (Source::Unsupported, None),
    };
    let mut r = Report::new(source, settings);
    r.unknown(
        Check::Manufacturing,
        "スライス・実機・材料・支持・配置・部品間干渉は未検証です。",
        Json::Null,
    );
    r.unknown(
        Check::Colors,
        "単一の形状値から印刷色・材料の割当数は確定できません。",
        Json::Null,
    );
    r.unknown(
        Check::Units,
        "NODES の mm 規約で換算します。外部元単位は未検証です。",
        json!({"assumed_model_unit": "mm"}),
    );
    r.unknown(
        Check::Tolerance,
        "既存 API の閾値を使用します。境界残差は未計測です。",
        Json::Null,
    );
    if source != Source::NativeBrep {
        for check in [Check::NativeStructure, Check::NativeClosure] {
            r.set(
                check,
                Status::NotApplicable,
                Severity::Info,
                "ネイティブ B-rep ではありません。",
                Json::Null,
            );
        }
    }
    if let Some(mesh) = mesh {
        if !stop() {
            inspect_mesh(mesh, &mut r, stop);
        }
        if source == Source::NativeBrep
            && let Value::Brep(b) = value
            && !stop()
        {
            inspect_native(b, &mut r, stop);
        }
    } else {
        r.unknown(Check::MeshValidity, "この値の型は未対応です。", Json::Null);
    }
    Ok(r.finish(stop))
}

fn inspect_native(b: &BrepValue, r: &mut Report, stop: &dyn Fn() -> bool) {
    let closed = b.native_is_closed();
    r.set(
        Check::NativeClosure,
        Status::Unchecked,
        Severity::Warning,
        "キャッシュされたネイティブ閉殻フラグ。現在の厳密な閉鎖・向きは未検証です。",
        json!({"cached_native_closed": closed}),
    );
    if b.face_count() > 256 || b.edge_count() > 2048 {
        r.unknown(
            Check::NativeStructure,
            "構造検査のサイズ上限を超えました。",
            json!({"faces": b.face_count(), "edges": b.edge_count()}),
        );
        return;
    }
    // Existing inspector API; native call itself is not interruptible.
    match kernel_bridge::kernel("品質診断", stop, || b.body().inspection_topology()) {
        Ok((topology, declared)) => {
            match topology.validate() {
                Ok(()) => r.checked(
                    Check::NativeStructure,
                    true,
                    "ポータブル構造のみ。曲面・トリム一致、交差、向きは未判定です。",
                    json!({"shell_count": topology.shells.len()}),
                ),
                Err(e) => r.set(
                    Check::NativeStructure,
                    Status::Defect,
                    Severity::Error,
                    format!("ポータブル構造が不正です: {e:?}"),
                    Json::Null,
                ),
            }
            r.unknown(
                Check::Tolerance,
                "宣言許容差とモデル・表示ポリシー。実測残差ではありません。",
                json!({
                    "declared_boundary_tolerance_mm": declared,
                    "model_absolute_mm": tol::ABS,
                    "stitch_mm": tol::STITCH,
                    "preview_chord_policy_mm": tol::chord(b.body().size())
                }),
            );
        }
        Err(reason) => r.failed(Check::NativeStructure, reason, stop),
    }
}

fn inspect_mesh(mesh: &Mesh, r: &mut Report, stop: &dyn Fn() -> bool) {
    let a = match audit(mesh, stop) {
        Ok(a) => a,
        Err(reason) => {
            r.failed(Check::MeshValidity, reason, stop);
            return;
        }
    };
    let nonempty = !mesh.triangles.is_empty();
    let clean = nonempty && a.degenerate_faces == 0 && a.duplicate_faces == 0;
    let valid = clean && a.non_manifold_edges == 0 && a.non_manifold_vertices == 0;
    let (status, severity) = if !valid {
        (Status::Defect, Severity::Error)
    } else if a.isolated_vertices != 0 || a.duplicate_vertices != 0 {
        (Status::Checked, Severity::Warning)
    } else {
        (Status::Checked, Severity::Info)
    };
    r.set(
        Check::MeshValidity,
        status,
        severity,
        "インデックス・退化・重複面・非多様体の限定監査。幾何妥当性全体は保証しません。",
        json!({
            "vertices": mesh.vertices.len(),
            "faces": mesh.triangles.len(),
            "degenerate_faces": a.degenerate_faces,
            "duplicate_faces": a.duplicate_faces,
            "duplicate_vertices": a.duplicate_vertices,
            "isolated_vertices": a.isolated_vertices,
            "non_manifold_edges": a.non_manifold_edges,
            "non_manifold_vertices": a.non_manifold_vertices
        }),
    );
    let closed = valid && a.boundary_edges == 0;
    r.checked(
        Check::MeshClosure,
        closed,
        "入力または表示三角形のインデックス閉殻性。曲面の閉鎖とは別です。",
        json!({"indexed_closed": closed, "boundary_edges": a.boundary_edges}),
    );
    if valid {
        r.checked(
            Check::LocalNormals,
            a.orientation_conflicts == 0,
            "共有辺を挟む面の向き。外向きとは限りません。",
            json!({"orientation_conflicts": a.orientation_conflicts}),
        );
    }
    if stop() || !nonempty {
        return;
    }
    if a.isolated_vertices == 0 {
        inspect_dimensions(mesh, r, stop);
    } else {
        r.unknown(
            Check::Dimensions,
            "孤立頂点があるため寸法未判定です。",
            Json::Null,
        );
        r.unknown(
            Check::Overhang,
            "孤立頂点が造形面の最低 Z を変えるため張り出し未判定です。",
            Json::Null,
        );
    }
    if !clean || stop() {
        return;
    }
    let contact_free = match nonadjacent_contacts(mesh, stop) {
        Ok(count) => {
            r.approx(
                Check::SelfContact,
                count != 0,
                "非隣接三角形の近似接触数。共有頂点を持つ面・厳密交差・包含は保証しません。",
                json!({"candidate_pairs": count}),
            );
            count == 0
        }
        Err(reason) => {
            r.failed(Check::SelfContact, reason, stop);
            false
        }
    };
    if !closed || !a.closed_oriented() || stop() {
        return;
    }
    let single = match topology_summary(mesh, stop) {
        Ok(s) => s.edge_components == 1,
        Err(reason) => {
            r.failed(Check::OutwardOrientation, reason, stop);
            false
        }
    };
    if stop() {
        return;
    }
    let signed = match signed_volume(mesh, stop) {
        Ok(v) => v,
        Err(reason) => {
            r.failed(Check::Volume, reason, stop);
            return;
        }
    };
    if !single || !contact_free {
        r.unknown(
            Check::Volume,
            "複数殻または接触未確定。符号付き積分を実体積・重量と見なしません。",
            json!({"signed_surface_integral_mm3": signed}),
        );
        return;
    }
    let positive = signed > 0.;
    r.approx(
        Check::OutwardOrientation,
        !positive,
        "単一閉殻の符号付き積分による向きの推定。厳密な無交差は証明していません。",
        json!({"positive_signed_integral": positive, "signed_surface_integral_mm3": signed}),
    );
    if !positive {
        r.unknown(
            Check::Volume,
            "符号付き積分が正ではないため実体積・重量を確定しません。",
            json!({"signed_surface_integral_mm3": signed}),
        );
        return;
    }
    r.approx(
        Check::Volume,
        false,
        "三角形積分による推定。厳密 B-rep 求積ではありません。",
        json!({"estimated_volume_mm3": signed}),
    );
    let grams = print_info::pla_weight_g(print_info::mm3_to_cm3(signed));
    if grams.is_finite() {
        r.approx(
            Check::Weight,
            false,
            "中実 PLA 仮定の重量。実材料・充填率・支持材は未反映です。",
            json!({"estimated_solid_pla_g": grams}),
        );
    }
    if !stop() {
        inspect_risks(mesh, r, a.isolated_vertices == 0, stop);
    }
}

fn inspect_dimensions(mesh: &Mesh, r: &mut Report, stop: &dyn Fn() -> bool) {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for chunk in mesh.vertices.chunks(512) {
        if stop() {
            return;
        }
        for p in chunk {
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
    }
    let size = print_info::size_of(lo, hi);
    if !size.iter().all(|v| v.is_finite() && *v >= 0.) {
        r.failed(
            Check::Dimensions,
            "有限な寸法を取得できません。".into(),
            stop,
        );
        return;
    }
    r.checked(
        Check::Dimensions,
        true,
        "三角形頂点の軸平行境界箱。曲面の厳密な極値ではありません。",
        json!({"size_mm": size}),
    );
    let exceeds = print_info::exceeding_axes(size, r.settings.bed_mm);
    let fits = !exceeds.iter().any(|&v| v);
    r.checked(
        Check::BedFit,
        fits,
        "現在の姿勢の三角形境界箱。回転最適化や余白は未検証です。",
        json!({"fits_aabb": fits, "exceeding_axes": exceeds}),
    );
}

fn inspect_risks(mesh: &Mesh, r: &mut Report, check_overhang: bool, stop: &dyn Fn() -> bool) {
    match sampled_thickness(mesh, r.settings.samples, stop) {
        Ok((minimum, samples)) if minimum.is_finite() && minimum > 0. => {
            let below = minimum < r.settings.min_wall_mm;
            r.approx(
                Check::Thickness,
                below,
                "有限サンプルの最小値。真の最小肉厚や薄肉の不存在は保証しません。",
                json!({"sampled_minimum_mm": minimum, "samples": samples, "below_target": below}),
            );
        }
        Ok(_) => r.failed(
            Check::Thickness,
            "有効な肉厚を取得できません。".into(),
            stop,
        ),
        Err(reason) => r.failed(Check::Thickness, reason, stop),
    }
    if stop() || !check_overhang {
        return;
    }
    match overhang(mesh, r.settings.overhang_deg, stop) {
        Ok([area, count, angle]) if [area, count, angle].iter().all(|v| v.is_finite()) => {
            r.approx(
                Check::Overhang,
                count > 0.,
                "+Z 造形方向の近似。最低 Z の面を除外し、支持材は計算しません。",
                json!({"area_percent": area, "face_count": count, "steepest_deg": angle}),
            );
        }
        Ok(_) => r.failed(
            Check::Overhang,
            "有効な張り出し値を取得できません。".into(),
            stop,
        ),
        Err(reason) => r.failed(Check::Overhang, reason, stop),
    }
}
