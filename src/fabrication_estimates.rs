//! Versioned manufacturing estimates. All quantities use explicitly named SI/mm units.
//! Missing values and unpublished uncertainty remain unknown; no quotation or LCA certification.
use crate::{gcode_job::Stats, mesh_fabrication, model::Mesh};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const MAX_RECORDS: usize = 4096;
const MAX_JSON_BYTES: usize = 8 * 1024 * 1024;
type R<T> = Result<T, String>;

/// A nonnegative nominal and optional enclosing interval, not a confidence interval.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Estimate {
    pub nominal: f64,
    pub bounds: Option<[f64; 2]>,
}

impl Estimate {
    pub fn exact(nominal: f64) -> R<Self> {
        Self::new(nominal, Some([nominal, nominal]))
    }

    pub fn new(nominal: f64, bounds: Option<[f64; 2]>) -> R<Self> {
        if !nominal.is_finite()
            || nominal < 0.0
            || bounds.is_some_and(|[lo, hi]| {
                !lo.is_finite() || !hi.is_finite() || lo < 0.0 || lo > nominal || hi < nominal
            })
        {
            return Err("推定値または誤差範囲が無効です。".into());
        }
        Ok(Self { nominal, bounds })
    }

    fn checked(self) -> R<Self> {
        Self::new(self.nominal, self.bounds)
    }

    fn fraction(self) -> R<Self> {
        let value = self.checked()?;
        if value.nominal > 1.0 || value.bounds.is_some_and(|b| b[1] > 1.0) {
            return Err("割合は0〜1で指定してください。".into());
        }
        Ok(value)
    }

    fn add(self, other: Self) -> R<Self> {
        Self::new(
            self.nominal + other.nominal,
            self.bounds
                .zip(other.bounds)
                .map(|(a, b)| [a[0] + b[0], a[1] + b[1]]),
        )
    }

    fn mul(self, other: Self) -> R<Self> {
        Self::new(
            self.nominal * other.nominal,
            self.bounds
                .zip(other.bounds)
                .map(|(a, b)| [a[0] * b[0], a[1] * b[1]]),
        )
    }

    fn div(self, other: Self) -> R<Self> {
        if other.nominal <= 0.0 || other.bounds.is_some_and(|b| b[0] <= 0.0) {
            return Err("除数または下限が0以下です。".into());
        }
        Self::new(
            self.nominal / other.nominal,
            self.bounds
                .zip(other.bounds)
                .map(|(a, b)| [a[0] / b[1], a[1] / b[0]]),
        )
    }

    fn complement(self) -> R<Self> {
        let f = self.fraction()?;
        Self::new(1.0 - f.nominal, f.bounds.map(|[a, b]| [1.0 - b, 1.0 - a]))
    }

    fn scale(self, factor: f64) -> R<Self> {
        self.checked()?.mul(Self::exact(factor)?)
    }

    pub fn density_from_g_cm3(self) -> R<Self> {
        self.scale(1000.0)
    }

    pub fn modulus_from_gpa(self) -> R<Self> {
        self.scale(1e9)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceKind {
    ManufacturerTypical,
    UserEstimate,
    Measured,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub citation: String,
    pub version: String,
    pub conditions: String,
    pub kind: SourceKind,
}

fn label(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 2048 && !value.chars().any(char::is_control)
}

impl Source {
    fn validate(&self) -> R<()> {
        if !label(&self.citation) || !label(&self.version) || !label(&self.conditions) {
            return Err("出典・版・測定条件を明記してください。".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sourced {
    pub value: Estimate,
    pub source: Source,
}

impl Sourced {
    fn validate(&self) -> R<()> {
        self.source.validate()?;
        self.value.checked()?;
        Ok(())
    }
}

/// Positive or negative Poisson ratio for an isotropic model; do not infer from PLA modulus.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Poisson {
    pub nominal: f64,
    pub bounds: Option<[f64; 2]>,
    pub source: Source,
}

impl Poisson {
    fn validate(&self) -> R<()> {
        self.source.validate()?;
        let valid = |x: f64| x.is_finite() && x > -1.0 && x < 0.5;
        if !valid(self.nominal)
            || self.bounds.is_some_and(|[lo, hi]| {
                !valid(lo) || !valid(hi) || lo > self.nominal || hi < self.nominal
            })
        {
            return Err("等方性ポアソン比の範囲が無効です。".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PriceBasis {
    pub currency: String,
    /// Explicit price reference date, YYYY-MM-DD. No FX conversion is implied.
    pub date: String,
}

impl PriceBasis {
    fn validate(&self) -> R<()> {
        let b = self.date.as_bytes();
        let digits = |s: &[u8]| s.iter().all(u8::is_ascii_digit);
        if self.currency.len() != 3
            || !self.currency.bytes().all(|x| x.is_ascii_uppercase())
            || b.len() != 10
            || b[4] != b'-'
            || b[7] != b'-'
            || !digits(&b[..4])
            || !digits(&b[5..7])
            || !digits(&b[8..])
        {
            return Err("通貨3文字と価格基準日YYYY-MM-DDが必要です。".into());
        }
        let year: u32 = self.date[..4].parse().map_err(|_| "年が無効です。")?;
        let month: u32 = self.date[5..7].parse().map_err(|_| "月が無効です。")?;
        let day: u32 = self.date[8..].parse().map_err(|_| "日が無効です。")?;
        let leap =
            year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let max_day = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => 0,
        };
        if year == 0 || day == 0 || day > max_day {
            return Err("価格基準日が無効です。".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rate {
    pub amount: Sourced,
    pub basis: PriceBasis,
}

impl Rate {
    fn validate(&self) -> R<()> {
        self.amount.validate()?;
        self.basis.validate()
    }

    fn at(&self, basis: &PriceBasis) -> R<Estimate> {
        self.validate()?;
        if &self.basis != basis {
            return Err("通貨または価格基準日が一致しません。換算は手動で行ってください。".into());
        }
        Ok(self.amount.value)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Material {
    pub id: String,
    pub revision: String,
    pub name: String,
    pub built_in: bool,
    pub density_kg_m3: Option<Sourced>,
    /// Direction-dependent tensile modulus: horizontal and vertical xz, respectively.
    pub tensile_modulus_pa: [Option<Sourced>; 2],
    pub poisson: Option<Poisson>,
    pub conductivity_w_m_k: Option<Sourced>,
    pub specific_heat_j_kg_k: Option<Sourced>,
    pub price_per_kg: Option<Rate>,
}

impl Material {
    pub fn validate(&self) -> R<()> {
        if !label(&self.id) || !label(&self.revision) || !label(&self.name) {
            return Err("材料ID・版・名前が無効です。".into());
        }
        for p in [
            &self.density_kg_m3,
            &self.tensile_modulus_pa[0],
            &self.tensile_modulus_pa[1],
            &self.conductivity_w_m_k,
            &self.specific_heat_j_kg_k,
        ]
        .into_iter()
        .flatten()
        {
            p.validate()?;
            if p.value.nominal <= 0.0 || p.value.bounds.is_some_and(|b| b[0] <= 0.0) {
                return Err("物性値は正である必要があります。".into());
            }
        }
        if let Some(p) = &self.poisson {
            p.validate()?;
        }
        if let Some(p) = &self.price_per_kg {
            p.validate()?;
        }
        Ok(())
    }

    /// Solid material mass, not an infill estimate. mm³ -> m³.
    pub fn mass_kg(&self, volume_mm3: Estimate) -> R<Option<Estimate>> {
        self.validate()?;
        let volume = volume_mm3.scale(1e-9)?;
        self.density_kg_m3
            .as_ref()
            .map(|d| volume.mul(d.value))
            .transpose()
    }

    /// One-dimensional steady conduction through a homogeneous slab (K/W).
    pub fn thermal_resistance_k_w(
        &self,
        thickness_mm: Estimate,
        area_mm2: Estimate,
    ) -> R<Option<Estimate>> {
        self.validate()?;
        let thickness = thickness_mm.scale(1e-3)?;
        let area = area_mm2.scale(1e-6)?;
        if area.nominal <= 0.0 || area.bounds.is_some_and(|b| b[0] <= 0.0) {
            return Err("断面積は正である必要があります。".into());
        }
        self.conductivity_w_m_k
            .as_ref()
            .map(|k| thickness.div(area.mul(k.value)?))
            .transpose()
    }
}

/// Manufacturer typical data; published +/- values are reported bounds, not a design guarantee.
pub fn prusament_pla() -> Material {
    let source = |conditions: &str| Source {
        citation:
            "https://prusament.com/wp-content/uploads/2022/10/PLA_Prusament_TDS_2021_10_EN.pdf"
                .into(),
        version: "TDS 1.1 (2022-02-16)".into(),
        conditions: conditions.into(),
        kind: SourceKind::ManufacturerTypical,
    };
    let printed = |direction: &str, nominal, bounds| Sourced {
        value: Estimate {
            nominal,
            bounds: Some(bounds),
        },
        source: source(&format!(
            "ISO 527-1; {direction}; MK3, 0.20 mm, 100% rectilinear, 215 C nozzle, 60 C bed; TDS pp.2-3"
        )),
    };
    Material {
        id: "prusament-pla".into(),
        revision: "tds-1.1-2022-02-16".into(),
        name: "Prusament PLA".into(),
        built_in: true,
        density_kg_m3: Some(Sourced {
            value: Estimate {
                nominal: 1240.0,
                bounds: None,
            },
            source: source("ISO 1183, TDS p.2; uncertainty not published"),
        }),
        tensile_modulus_pa: [
            Some(printed("horizontal", 2.3e9, [2.2e9, 2.4e9])),
            Some(printed("vertical xz", 2.4e9, [2.3e9, 2.5e9])),
        ],
        poisson: None,
        conductivity_w_m_k: None,
        specific_heat_j_kg_k: None,
        price_per_kg: None,
    }
}

/// Manufacturer typical data for standard Prusament PETG, not modified grades.
pub fn prusament_petg() -> Material {
    let source = |conditions: &str| Source {
        citation:
            "https://prusament.com/wp-content/uploads/2022/10/PETG_Prusament_TDS_2021_10_EN.pdf"
                .into(),
        version: "TDS 1.1 (2022-02-16)".into(),
        conditions: conditions.into(),
        kind: SourceKind::ManufacturerTypical,
    };
    let printed = |direction: &str, nominal, bounds| Sourced {
        value: Estimate {
            nominal,
            bounds: Some(bounds),
        },
        source: source(&format!(
            "ISO 527-1; {direction}; MK3, 0.20 mm, 100% rectilinear, 250 C nozzle, 80 C bed; TDS pp.2-3"
        )),
    };
    Material {
        id: "prusament-petg".into(),
        revision: "tds-1.1-2022-02-16".into(),
        name: "Prusament PETG".into(),
        built_in: true,
        density_kg_m3: Some(Sourced {
            value: Estimate {
                nominal: 1270.0,
                bounds: None,
            },
            source: source("ISO 1183, TDS p.2; uncertainty not published"),
        }),
        tensile_modulus_pa: [
            Some(printed("horizontal", 1.5e9, [1.4e9, 1.6e9])),
            Some(printed("vertical xz", 1.6e9, [1.5e9, 1.7e9])),
        ],
        poisson: None,
        conductivity_w_m_k: None,
        specific_heat_j_kg_k: None,
        price_per_kg: None,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    pub schema: u32,
    pub materials: Vec<Material>,
}

impl Catalog {
    pub fn validate(&self) -> R<()> {
        if self.schema != 1 || self.materials.len() > MAX_RECORDS {
            return Err("材料カタログの版または件数が無効です。".into());
        }
        let mut ids = BTreeSet::new();
        for material in &self.materials {
            material.validate()?;
            if !ids.insert((&material.id, &material.revision)) {
                return Err("材料IDと版が重複しています。".into());
            }
        }
        Ok(())
    }

    pub fn from_json(json: &str) -> R<Self> {
        if json.len() > MAX_JSON_BYTES {
            return Err("材料カタログが大きすぎます。".into());
        }
        let catalog: Self = serde_json::from_str(json).map_err(|e| e.to_string())?;
        catalog.validate()?;
        Ok(catalog)
    }

    pub fn to_json(&self) -> R<String> {
        self.validate()?;
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        if json.len() > MAX_JSON_BYTES {
            return Err("材料カタログが大きすぎます。".into());
        }
        Ok(json)
    }

    pub fn find(&self, id: &str, revision: &str) -> Option<&Material> {
        self.materials
            .iter()
            .find(|m| m.id == id && m.revision == revision)
    }
}

/// Reuse the indexed topology/volume audit; not a self-intersection or nesting certificate.
pub fn solid_volume_mm3(mesh: &Mesh, stop: &dyn Fn() -> bool) -> R<Estimate> {
    let v = mesh_fabrication::signed_volume(mesh, stop)?;
    if v <= 0.0 {
        return Err("正の符号付き体積が必要です。".into());
    }
    Estimate::new(v, None)
}

/// Existing extrusion volume and movement time; excludes unknown heating and manual overhead.
/// Extrusion volume is consumed material, not necessarily the net part volume: use a yield
/// of one for that volume or subtract independently known waste before applying a yield.
/// Do not reuse Stats::grams (fixed PLA density).
pub fn gcode_inputs(stats: &Stats) -> R<(Estimate, Estimate)> {
    Ok((
        Estimate::new(stats.volume_cm3 * 1000.0, None)?,
        Estimate::new(stats.seconds / 3600.0, None)?,
    ))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Environment {
    pub boundary: String,
    pub recycled_fraction: Option<Sourced>,
    pub virgin_kg_co2e_per_kg: Option<Sourced>,
    pub recycled_kg_co2e_per_kg: Option<Sourced>,
    pub electricity_kg_co2e_per_kwh: Option<Sourced>,
    pub energy_kwh_per_unit: Option<Sourced>,
}

impl Environment {
    fn validate(&self) -> R<()> {
        if !label(&self.boundary) {
            return Err("環境評価のシステム境界を指定してください。".into());
        }
        for s in [
            &self.recycled_fraction,
            &self.virgin_kg_co2e_per_kg,
            &self.recycled_kg_co2e_per_kg,
            &self.electricity_kg_co2e_per_kwh,
            &self.energy_kwh_per_unit,
        ]
        .into_iter()
        .flatten()
        {
            s.validate()?;
        }
        if let Some(f) = &self.recycled_fraction {
            f.value.fraction()?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub id: String,
    pub material_id: String,
    pub material_revision: String,
    pub quantity: u32,
    pub net_volume_mm3_per_unit: Estimate,
    /// Net material / purchased material; excludes recovered scrap credits.
    pub yield_fraction: Estimate,
    pub machine_hours_per_unit: Option<Estimate>,
    pub machine_rate_per_hour: Option<Rate>,
    /// Applied once to this line, not per unit. Explicit zero means none.
    pub fixed_cost: Option<Rate>,
    pub environment: Environment,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Amounts {
    pub net_kg: Option<Estimate>,
    pub purchased_kg: Option<Estimate>,
    pub waste_kg: Option<Estimate>,
    pub machine_hours: Option<Estimate>,
    pub material_cost: Option<Estimate>,
    pub machine_cost: Option<Estimate>,
    pub fixed_cost: Option<Estimate>,
    pub total_cost: Option<Estimate>,
    pub energy_kwh: Option<Estimate>,
    pub material_kg_co2e: Option<Estimate>,
    pub process_kg_co2e: Option<Estimate>,
    pub total_kg_co2e: Option<Estimate>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub input: Part,
    pub material: Material,
    pub amounts: Amounts,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub schema: u32,
    pub basis: PriceBasis,
    pub lines: Vec<Line>,
    pub totals: Amounts,
}

fn mul(a: Option<Estimate>, b: Option<Estimate>) -> R<Option<Estimate>> {
    a.zip(b).map(|(a, b)| a.mul(b)).transpose()
}

fn add(a: Option<Estimate>, b: Option<Estimate>) -> R<Option<Estimate>> {
    a.zip(b).map(|(a, b)| a.add(b)).transpose()
}

fn value(s: &Option<Sourced>) -> Option<Estimate> {
    s.as_ref().map(|s| s.value)
}

fn rate(r: &Option<Rate>, basis: &PriceBasis) -> R<Option<Estimate>> {
    r.as_ref().map(|r| r.at(basis)).transpose()
}

fn weighted_factor(fraction: Estimate, factor: Option<Estimate>) -> R<Option<Estimate>> {
    if fraction.bounds == Some([0.0, 0.0]) {
        return Ok(Some(Estimate::exact(0.0)?));
    }
    mul(Some(fraction), factor)
}

fn amounts(part: &Part, material: &Material, basis: &PriceBasis) -> R<Amounts> {
    if !label(&part.id) || part.quantity == 0 {
        return Err("部品IDまたは数量が無効です。".into());
    }
    let qty = f64::from(part.quantity);
    let y = part.yield_fraction.fraction()?;
    if y.nominal <= 0.0 || y.bounds.is_some_and(|b| b[0] <= 0.0) {
        return Err("歩留まりは正である必要があります。".into());
    }
    part.environment.validate()?;
    let net = material.mass_kg(part.net_volume_mm3_per_unit.scale(qty)?)?;
    let purchased = net.map(|n| n.div(y)).transpose()?;
    let waste = mul(purchased, Some(y.complement()?))?;
    let hours = part
        .machine_hours_per_unit
        .map(|h| h.scale(qty))
        .transpose()?;
    let material_cost = mul(purchased, rate(&material.price_per_kg, basis)?)?;
    let machine_cost = mul(hours, rate(&part.machine_rate_per_hour, basis)?)?;
    let fixed_cost = rate(&part.fixed_cost, basis)?;
    let total_cost = add(add(material_cost, machine_cost)?, fixed_cost)?;
    let e = &part.environment;
    let energy = value(&e.energy_kwh_per_unit)
        .map(|v| v.scale(qty))
        .transpose()?;
    let factor = match value(&e.recycled_fraction) {
        Some(f) => add(
            weighted_factor(f.complement()?, value(&e.virgin_kg_co2e_per_kg))?,
            weighted_factor(f, value(&e.recycled_kg_co2e_per_kg))?,
        )?,
        None => None,
    };
    let material_co2e = mul(purchased, factor)?;
    let process_co2e = mul(energy, value(&e.electricity_kg_co2e_per_kwh))?;
    Ok(Amounts {
        net_kg: net,
        purchased_kg: purchased,
        waste_kg: waste,
        machine_hours: hours,
        material_cost,
        machine_cost,
        fixed_cost,
        total_cost,
        energy_kwh: energy,
        material_kg_co2e: material_co2e,
        process_kg_co2e: process_co2e,
        total_kg_co2e: add(material_co2e, process_co2e)?,
    })
}

impl Amounts {
    fn fields(&self) -> [Option<Estimate>; 12] {
        [
            self.net_kg,
            self.purchased_kg,
            self.waste_kg,
            self.machine_hours,
            self.material_cost,
            self.machine_cost,
            self.fixed_cost,
            self.total_cost,
            self.energy_kwh,
            self.material_kg_co2e,
            self.process_kg_co2e,
            self.total_kg_co2e,
        ]
    }

    fn from_fields(v: [Option<Estimate>; 12]) -> Self {
        let [
            net_kg,
            purchased_kg,
            waste_kg,
            machine_hours,
            material_cost,
            machine_cost,
            fixed_cost,
            total_cost,
            energy_kwh,
            material_kg_co2e,
            process_kg_co2e,
            total_kg_co2e,
        ] = v;
        Self {
            net_kg,
            purchased_kg,
            waste_kg,
            machine_hours,
            material_cost,
            machine_cost,
            fixed_cost,
            total_cost,
            energy_kwh,
            material_kg_co2e,
            process_kg_co2e,
            total_kg_co2e,
        }
    }
}

pub fn report(
    catalog: &Catalog,
    parts: &[Part],
    basis: &PriceBasis,
    stop: &dyn Fn() -> bool,
) -> R<Report> {
    catalog.validate()?;
    basis.validate()?;
    if parts.is_empty() || parts.len() > MAX_RECORDS {
        return Err("部品数が無効です。".into());
    }
    let boundary = &parts[0].environment.boundary;
    let mut ids = BTreeSet::new();
    let mut lines = Vec::with_capacity(parts.len());
    let mut totals = [Some(Estimate::exact(0.0)?); 12];
    for part in parts {
        if stop() {
            return Err("キャンセルされました。".into());
        }
        if !ids.insert(&part.id) || &part.environment.boundary != boundary {
            return Err("部品IDが重複、または環境評価境界が一致しません。".into());
        }
        let material = catalog
            .find(&part.material_id, &part.material_revision)
            .ok_or("指定された材料版がありません。")?;
        let line = amounts(part, material, basis)?;
        for (total, field) in totals.iter_mut().zip(line.fields()) {
            *total = add(*total, field)?;
        }
        lines.push(Line {
            input: part.clone(),
            material: material.clone(),
            amounts: line,
        });
    }
    Ok(Report {
        schema: 1,
        basis: basis.clone(),
        lines,
        totals: Amounts::from_fields(totals),
    })
}

/// Numeric CSV summary; JSON retains full conditions, source and interval data.
/// Empty cells indicate unknown. Prefix spreadsheet formulas in user-defined text.
impl Report {
    pub fn to_csv(&self) -> String {
        fn cell(s: &str) -> String {
            let prefix = if s.trim_start().starts_with(['=', '+', '-', '@']) {
                "'"
            } else {
                ""
            };
            format!("\"{}{}\"", prefix, s.replace('"', "\"\""))
        }
        let mut out = String::from(
            "part,material,revision,currency,date,net_kg,purchased_kg,waste_kg,machine_hours,material_cost,machine_cost,fixed_cost,total_cost,energy_kwh,material_kg_co2e,process_kg_co2e,total_kg_co2e\n",
        );
        let mut row = |id: &str, material: &str, revision: &str, a: &Amounts| {
            out.push_str(
                &[
                    cell(id),
                    cell(material),
                    cell(revision),
                    cell(&self.basis.currency),
                    cell(&self.basis.date),
                ]
                .join(","),
            );
            for field in a.fields() {
                out.push(',');
                if let Some(v) = field {
                    out.push_str(&v.nominal.to_string());
                }
            }
            out.push('\n');
        };
        for line in &self.lines {
            row(
                &line.input.id,
                &line.material.id,
                &line.material.revision,
                &line.amounts,
            );
        }
        row("TOTAL", "", "", &self.totals);
        out
    }
}

/// Signed after-minus-before change. Bounds are conservative endpoint differences,
/// not a probability or a claim that two environmental inventories are certified.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Difference {
    pub nominal: f64,
    pub bounds: Option<[f64; 2]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScenarioDelta {
    pub purchased_kg: Option<Difference>,
    pub waste_kg: Option<Difference>,
    pub machine_hours: Option<Difference>,
    pub total_cost: Option<Difference>,
    pub energy_kwh: Option<Difference>,
    pub material_kg_co2e: Option<Difference>,
    pub process_kg_co2e: Option<Difference>,
    pub total_kg_co2e: Option<Difference>,
}

fn difference(before: Option<Estimate>, after: Option<Estimate>) -> R<Option<Difference>> {
    let Some((before, after)) = before.zip(after) else {
        return Ok(None);
    };
    let before = before.checked()?;
    let after = after.checked()?;
    let nominal = after.nominal - before.nominal;
    let bounds = before
        .bounds
        .zip(after.bounds)
        .map(|(a, b)| [b[0] - a[1], b[1] - a[0]]);
    if !nominal.is_finite() || bounds.is_some_and(|b| b.iter().any(|x| !x.is_finite())) {
        return Err("比較の差分が有限ではありません。".into());
    }
    Ok(Some(Difference { nominal, bounds }))
}

fn report_boundary(report: &Report) -> R<&str> {
    if report.schema != 1 {
        return Err("報告の版が不明です。".into());
    }
    report.basis.validate()?;
    let first = report.lines.first().ok_or("報告に部品がありません。")?;
    let boundary = &first.input.environment.boundary;
    if !label(boundary)
        || report
            .lines
            .iter()
            .any(|line| &line.input.environment.boundary != boundary)
    {
        return Err("報告の環境評価境界が一致しません。".into());
    }
    Ok(boundary)
}

/// Compare reports generated by report(). Currency, reference date and declared
/// system boundary must match. Unknown values remain unknown.
pub fn compare_reports(before: &Report, after: &Report) -> R<ScenarioDelta> {
    if report_boundary(before)? != report_boundary(after)? || before.basis != after.basis {
        return Err("比較する報告の通貨・基準日・環境評価境界が一致しません。".into());
    }
    let a = &before.totals;
    let b = &after.totals;
    Ok(ScenarioDelta {
        purchased_kg: difference(a.purchased_kg, b.purchased_kg)?,
        waste_kg: difference(a.waste_kg, b.waste_kg)?,
        machine_hours: difference(a.machine_hours, b.machine_hours)?,
        total_cost: difference(a.total_cost, b.total_cost)?,
        energy_kwh: difference(a.energy_kwh, b.energy_kwh)?,
        material_kg_co2e: difference(a.material_kg_co2e, b.material_kg_co2e)?,
        process_kg_co2e: difference(a.process_kg_co2e, b.process_kg_co2e)?,
        total_kg_co2e: difference(a.total_kg_co2e, b.total_kg_co2e)?,
    })
}
