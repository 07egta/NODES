//! Limited IFC4 semantic inspection using the existing Part 21 parser.
//! Original text is retained; this is not an IFC writer or schema validator.
use crate::step_in::p21::{self, Entity, Exchange, Param};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_IFC_BYTES: usize = 8 * 1024 * 1024;
const MAX_ENTITIES: usize = 100_000;
const MAX_CHAIN: usize = 64;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Frame {
    pub origin_mm: [f64; 3],
    /// Right-handed basis vectors in X/Y/Z order.
    pub axes: [[f64; 3]; 3],
}

impl Frame {
    fn identity() -> Self {
        Self { origin_mm: [0.; 3], axes: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]] }
    }

    fn vector(&self, v: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|i| self.axes[0][i] * v[0] + self.axes[1][i] * v[1] + self.axes[2][i] * v[2])
    }

    fn point(&self, p: [f64; 3]) -> [f64; 3] {
        let v = self.vector(p);
        std::array::from_fn(|i| self.origin_mm[i] + v[i])
    }

    fn compose(&self, child: Self) -> Self {
        Self { origin_mm: self.point(child.origin_mm), axes: child.axes.map(|v| self.vector(v)) }
    }
}

#[derive(Debug, Serialize)]
pub struct RectangularExtrusion {
    pub dimensions_mm: [f64; 3],
    /// Bottom four corners, then top four corners, in placement-chain coordinates.
    /// Not georeferenced and not a kernel B-rep.
    pub corners_mm: [[f64; 3]; 8],
    pub solid_ref: u64,
    pub profile_ref: u64,
    pub context_ref: u64,
    pub world_coordinate_system_ref: u64,
}

#[derive(Debug, Serialize)]
pub struct IfcObject {
    pub class: String,
    pub global_id: String,
    pub name: Option<String>,
    pub description: Option<String>,
    pub parent: Option<u64>,
    pub placement_ref: Option<u64>,
    pub representation_ref: Option<u64>,
    /// Source type identity; mapped geometry and inherited properties are not expanded.
    pub type_ref: Option<u64>,
    /// Relationship IDs for unsupported Boolean feature modifications.
    pub geometry_modifier_refs: Vec<u64>,
    pub frame: Option<Frame>,
    pub rectangular_extrusion: Option<RectangularExtrusion>,
    pub property_sets: Vec<u64>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", content = "value")]
pub enum PropertyValue {
    Text(String),
    Integer(i64),
    Real(f64),
    Enumeration(String),
    Typed(String, Box<PropertyValue>),
    Null,
}

#[derive(Debug, Serialize)]
pub struct Property {
    pub name: String,
    pub nominal: Option<PropertyValue>,
    /// Explicit property unit reference, not a converted quantity.
    pub unit_ref: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct PropertySet {
    pub name: Option<String>,
    pub properties: BTreeMap<u64, Property>,
}

#[derive(Debug, Serialize)]
pub struct IfcDocument {
    pub schema: String,
    pub length_unit_mm: Option<f64>,
    pub objects: BTreeMap<u64, IfcObject>,
    pub property_sets: BTreeMap<u64, PropertySet>,
    pub entity_types: BTreeMap<String, usize>,
    /// All records outside the limited object-class list, including auxiliary records.
    pub other_entity_types: BTreeMap<String, usize>,
    pub diagnostics: Vec<String>,
    #[serde(skip)]
    source: String,
}

impl IfcDocument {
    /// Exact original text, including unsupported records. Does not serialize edits.
    pub fn original_source(&self) -> &str {
        &self.source
    }
}

fn cancelled() -> Result<(), String> {
    if crate::watch::current().is_some_and(|w| w.cancelled()) {
        return Err("IFC 読み込みを停止しました。".into());
    }
    Ok(())
}

fn entity<'a>(ex: &'a Exchange, id: u64, class: &str) -> Result<&'a Entity, String> {
    ex.get(id).filter(|e| !e.is_complex() && e.name() == class).ok_or_else(|| format!("#{id}: {class} が必要です。"))
}

fn reference(p: Option<&Param>) -> Result<u64, String> {
    p.and_then(Param::as_ref_id).ok_or_else(|| "参照が必要です。".into())
}

fn refs(p: Option<&Param>) -> Result<Vec<u64>, String> {
    p.and_then(Param::as_list).ok_or("参照リストが必要です。")?.iter().map(|p| reference(Some(p))).collect()
}

fn number(p: Option<&Param>) -> Result<f64, String> {
    p.and_then(Param::as_f64).filter(|x| x.is_finite()).ok_or_else(|| "有限の数値が必要です。".into())
}

fn text(p: Option<&Param>) -> Option<String> {
    p.and_then(Param::as_str).map(str::to_owned)
}

fn supported_object(class: &str) -> bool {
    matches!(
        class,
        "IFCPROJECT"
            | "IFCSITE"
            | "IFCBUILDING"
            | "IFCBUILDINGSTOREY"
            | "IFCSPACE"
            | "IFCWALL"
            | "IFCWALLSTANDARDCASE"
            | "IFCCOLUMN"
            | "IFCBEAM"
            | "IFCSLAB"
    )
}

fn units(ex: &Exchange, project: &Entity) -> Result<f64, String> {
    let assignment = entity(ex, reference(project.params().get(8))?, "IFCUNITASSIGNMENT")?;
    let mut factor = None;
    for id in refs(assignment.params().first())? {
        let unit = ex.get(id).ok_or_else(|| format!("単位参照 #{id} がありません。"))?;
        let p = unit.params();
        if p.get(1).and_then(Param::as_enum) != Some("LENGTHUNIT") {
            continue;
        }
        if unit.name() != "IFCSIUNIT" || p.get(3).and_then(Param::as_enum) != Some("METRE") || factor.is_some() {
            return Err("単一の SI 長さ単位以外は未対応です。".into());
        }
        let multiplier = match p.get(2) {
            Some(Param::Null) => 1.0,
            Some(Param::Enum(prefix)) => match prefix.as_str() {
                "MICRO" => 1e-6,
                "MILLI" => 1e-3,
                "CENTI" => 1e-2,
                "DECI" => 1e-1,
                "DECA" => 1e1,
                "HECTO" => 1e2,
                "KILO" => 1e3,
                _ => return Err(format!("SI 接頭辞 {prefix} は未対応です。")),
            },
            _ => return Err("SI 接頭辞が不正です。".into()),
        };
        factor = Some(multiplier * 1000.);
    }
    factor.ok_or_else(|| "長さ単位がありません。mm と仮定しません。".into())
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn normalize(v: [f64; 3]) -> Result<[f64; 3], String> {
    let len = v[0].hypot(v[1]).hypot(v[2]);
    if !len.is_finite() || len <= 1e-12 {
        return Err("方向が退化しています。".into());
    }
    Ok(v.map(|x| x / len))
}

fn coordinates(ex: &Exchange, id: u64, class: &str, dim: usize) -> Result<[f64; 3], String> {
    let values = entity(ex, id, class)?.params().first().and_then(Param::as_list).ok_or("座標リストがありません。")?;
    if values.len() != dim {
        return Err("座標の次元が一致しません。".into());
    }
    let mut out = [0.; 3];
    for (dst, src) in out.iter_mut().zip(values) {
        *dst = number(Some(src))?;
    }
    Ok(out)
}

fn optional_direction(ex: &Exchange, p: Option<&Param>, dim: usize, default: [f64; 3]) -> Result<[f64; 3], String> {
    match p {
        Some(Param::Null) => Ok(default),
        _ => normalize(coordinates(ex, reference(p)?, "IFCDIRECTION", dim)?),
    }
}

fn axis(ex: &Exchange, id: u64, factor: f64, dim: usize) -> Result<Frame, String> {
    let class = if dim == 2 { "IFCAXIS2PLACEMENT2D" } else { "IFCAXIS2PLACEMENT3D" };
    let p = entity(ex, id, class)?.params();
    let origin_mm = coordinates(ex, reference(p.first())?, "IFCCARTESIANPOINT", dim)?.map(|x| x * factor);
    if dim == 3 && (matches!(p.get(1), Some(Param::Null)) != matches!(p.get(2), Some(Param::Null))) {
        return Err("IFC4 の Axis と RefDirection は両方指定するか両方省略してください。".into());
    }
    let z = if dim == 2 { [0., 0., 1.] } else { optional_direction(ex, p.get(1), 3, [0., 0., 1.])? };
    let direction = if dim == 2 { p.get(1) } else { p.get(2) };
    let x_hint = optional_direction(ex, direction, dim, [1., 0., 0.])?;
    let y = normalize(cross(z, x_hint))?;
    let x = normalize(cross(y, z))?;
    if !origin_mm.iter().all(|x| x.is_finite()) {
        return Err("配置の座標が有限ではありません。".into());
    }
    Ok(Frame { origin_mm, axes: [x, y, z] })
}

fn local_frame(ex: &Exchange, id: u64, factor: f64, depth: usize) -> Result<Frame, String> {
    if depth >= MAX_CHAIN {
        return Err("配置の循環または深さ上限です。".into());
    }
    cancelled()?;
    let p = entity(ex, id, "IFCLOCALPLACEMENT")?.params();
    let local = axis(ex, reference(p.get(1))?, factor, 3)?;
    let frame = match p.first() {
        Some(Param::Null) => local,
        parent => local_frame(ex, reference(parent)?, factor, depth + 1)?.compose(local),
    };
    if !frame.origin_mm.iter().all(|x| x.is_finite()) {
        return Err("配置の累積座標が有限ではありません。".into());
    }
    Ok(frame)
}

fn optional_axis(ex: &Exchange, p: Option<&Param>, factor: f64, dim: usize) -> Result<Frame, String> {
    match p {
        Some(Param::Null) => Ok(Frame::identity()),
        _ => axis(ex, reference(p)?, factor, dim),
    }
}

fn rectangle(ex: &Exchange, rep: u64, frame: Frame, factor: f64) -> Result<RectangularExtrusion, String> {
    let shape = entity(ex, rep, "IFCPRODUCTDEFINITIONSHAPE")?;
    let representations = refs(shape.params().get(2))?;
    let [rep] = representations.as_slice() else {
        return Err("複数の形状表現は未対応です。".into());
    };
    let p = entity(ex, *rep, "IFCSHAPEREPRESENTATION")?.params();
    if p.get(1).and_then(Param::as_str) != Some("Body") || p.get(2).and_then(Param::as_str) != Some("SweptSolid") {
        return Err("Body/SweptSolid 以外の形状表現は未対応です。".into());
    }
    let context_ref = reference(p.first())?;
    let context = entity(ex, context_ref, "IFCGEOMETRICREPRESENTATIONCONTEXT")?;
    if context.params().get(2).and_then(Param::as_i64) != Some(3) {
        return Err("3D 表現コンテキスト以外は未対応です。".into());
    }
    let world_coordinate_system_ref = reference(context.params().get(4))?;
    // Coordinates remain relative to this context; do not apply a map conversion.
    axis(ex, world_coordinate_system_ref, factor, 3)?;
    let items = refs(p.get(3))?;
    let [solid_ref] = items.as_slice() else {
        return Err("複数の形状項目は未対応です。".into());
    };
    let p = entity(ex, *solid_ref, "IFCEXTRUDEDAREASOLID")?.params();
    let profile_ref = reference(p.first())?;
    let profile = entity(ex, profile_ref, "IFCRECTANGLEPROFILEDEF")?.params();
    if profile.first().and_then(Param::as_enum) != Some("AREA") {
        return Err("面積を持たないプロファイルは未対応です。".into());
    }
    let width = number(profile.get(3))? * factor;
    let height = number(profile.get(4))? * factor;
    let depth = number(p.get(3))? * factor;
    let dimensions_mm = [width, height, depth];
    if !dimensions_mm.iter().all(|x| x.is_finite() && *x > 0.) {
        return Err("押し出し寸法が不正です。".into());
    }
    let direction = normalize(coordinates(ex, reference(p.get(2))?, "IFCDIRECTION", 3)?)?;
    if direction != [0., 0., 1.] {
        return Err("正の Z 方向以外の押し出しは未対応です。".into());
    }
    let solid_frame = frame.compose(optional_axis(ex, p.get(1), factor, 3)?);
    let profile_frame = optional_axis(ex, profile.get(2), factor, 2)?;
    let half_x = width / 2.;
    let half_y = height / 2.;
    let bottom = [[-half_x, -half_y, 0.], [half_x, -half_y, 0.], [half_x, half_y, 0.], [-half_x, half_y, 0.]];
    let corners_mm = std::array::from_fn(|i| {
        let mut p = profile_frame.point(bottom[i % 4]);
        if i >= 4 {
            p[2] += depth;
        }
        solid_frame.point(p)
    });
    if !corners_mm.iter().flatten().all(|x| x.is_finite()) {
        return Err("押し出し座標が有限ではありません。".into());
    }
    // Extremely small geometry at a large translation may collapse in f64.
    for (a, b) in [(0, 1), (0, 3), (0, 4)] {
        if corners_mm[a] == corners_mm[b] {
            return Err("押し出しの頂点が数値精度で潰れています。".into());
        }
    }
    Ok(RectangularExtrusion { dimensions_mm, corners_mm, solid_ref: *solid_ref, profile_ref, context_ref, world_coordinate_system_ref })
}

fn property_value(p: &Param) -> Option<PropertyValue> {
    match p {
        Param::Str(s) => Some(PropertyValue::Text(s.clone())),
        Param::Int(n) => Some(PropertyValue::Integer(*n)),
        Param::Real(n) if n.is_finite() => Some(PropertyValue::Real(*n)),
        Param::Enum(s) => Some(PropertyValue::Enumeration(s.clone())),
        Param::Null => Some(PropertyValue::Null),
        Param::Typed(kind, args) if args.len() == 1 => Some(PropertyValue::Typed(kind.clone(), Box::new(property_value(args.first()?)?))),
        _ => None,
    }
}

fn property_set(ex: &Exchange, e: &Entity, diagnostics: &mut Vec<String>) -> Result<PropertySet, String> {
    let mut properties = BTreeMap::new();
    for id in refs(e.params().get(4))? {
        cancelled()?;
        let Ok(prop) = entity(ex, id, "IFCPROPERTYSINGLEVALUE") else {
            diagnostics.push(format!("#{id}: 単一値以外のプロパティは元データに保持します。"));
            continue;
        };
        let p = prop.params();
        let name = text(p.first()).ok_or("プロパティ名がありません。")?;
        let nominal = p.get(2).and_then(property_value);
        if nominal.is_none() {
            diagnostics.push(format!("#{id}: プロパティ値は未対応です。元データに保持します。"));
        }
        properties.insert(id, Property { name, nominal, unit_ref: p.get(3).and_then(Param::as_ref_id) });
    }
    Ok(PropertySet { name: text(e.params().get(2)), properties })
}

fn link(objects: &mut BTreeMap<u64, IfcObject>, parent: u64, children: Vec<u64>) -> Result<(), String> {
    for child in children {
        cancelled()?;
        if let Some(o) = objects.get_mut(&child) {
            if o.parent.is_some_and(|old| old != parent) || child == parent {
                return Err(format!("#{child}: 空間階層の親が競合または自己参照です。"));
            }
            o.parent = Some(parent);
        }
    }
    Ok(())
}

fn validate_hierarchy(objects: &BTreeMap<u64, IfcObject>) -> Result<(), String> {
    for id in objects.keys() {
        cancelled()?;
        let mut next = Some(*id);
        let mut seen = BTreeSet::new();
        while let Some(id) = next {
            if seen.len() >= MAX_CHAIN || !seen.insert(id) {
                return Err(format!("#{id}: 空間階層の循環または深さ上限です。"));
            }
            next = objects.get(&id).and_then(|o| o.parent);
        }
    }
    Ok(())
}

/// Parse the IFC4 simple-entity subset, with the shared cooperative kernel watch.
pub fn parse_ifc4(input: &str) -> Result<IfcDocument, String> {
    cancelled()?;
    if input.len() > MAX_IFC_BYTES {
        return Err("IFC ファイルは 8 MiB 以下に分割してください。".into());
    }
    if !input.trim_end().ends_with("END-ISO-10303-21;") {
        return Err("IFC ファイルの終端がありません。".into());
    }
    let ex = p21::parse(input).map_err(|e| format!("IFC 構文: {e}"))?;
    cancelled()?;
    if ex.schemas.as_slice() != ["IFC4"] || !ex.duplicates.is_empty() || ex.entities.len() > MAX_ENTITIES {
        return Err("IFC4 の単一スキーマ、重複なし、10万エンティティ以下が必要です。".into());
    }
    let mut ids: Vec<_> = ex.entities.keys().copied().collect();
    ids.sort_unstable();
    let mut document = IfcDocument {
        schema: "IFC4".into(),
        length_unit_mm: None,
        objects: BTreeMap::new(),
        property_sets: BTreeMap::new(),
        entity_types: BTreeMap::new(),
        other_entity_types: BTreeMap::new(),
        diagnostics: vec![
            "限定 IFC4 読み込み: 未対応の形状・属性・型・関係は元テキストに保持します。B-rep、地理座標、IFC 書出しは未対応です。".into(),
        ],
        source: input.into(),
    };
    let mut globals = BTreeSet::new();
    let mut project = None;
    for &id in &ids {
        cancelled()?;
        let e = ex.get(id).ok_or("エンティティがありません。")?;
        let class = e.name();
        *document.entity_types.entry(class.to_owned()).or_default() += 1;
        if e.is_complex() || !supported_object(class) {
            *document.other_entity_types.entry(class.to_owned()).or_default() += 1;
            if !e.is_complex() && class == "IFCPROPERTYSET" {
                document.property_sets.insert(id, property_set(&ex, e, &mut document.diagnostics)?);
            }
            continue;
        }
        let p = e.params();
        let global_id = text(p.first()).ok_or("GlobalId がありません。")?;
        if global_id.len() != 22
            || !global_id.starts_with(['0', '1', '2', '3'])
            || !global_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'$')
            || !globals.insert(global_id.clone())
        {
            return Err(format!("#{id}: GlobalId が不正または重複しています。"));
        }
        if class == "IFCPROJECT" && project.replace(id).is_some() {
            return Err("複数の IFC プロジェクトは未対応です。".into());
        }
        let (placement_ref, representation_ref) =
            if class == "IFCPROJECT" { (None, None) } else { (p.get(5).and_then(Param::as_ref_id), p.get(6).and_then(Param::as_ref_id)) };
        document.objects.insert(
            id,
            IfcObject {
                class: class.into(),
                global_id,
                name: text(p.get(2)),
                description: text(p.get(3)),
                parent: None,
                placement_ref,
                representation_ref,
                type_ref: None,
                geometry_modifier_refs: Vec::new(),
                frame: None,
                rectangular_extrusion: None,
                property_sets: Vec::new(),
            },
        );
    }
    let project = ex.get(project.ok_or("IfcProject がありません。")?).ok_or("IfcProject がありません。")?;
    match units(&ex, project) {
        Ok(factor) => document.length_unit_mm = Some(factor),
        Err(error) => document.diagnostics.push(error),
    }
    for &id in &ids {
        cancelled()?;
        let e = ex.get(id).ok_or("エンティティがありません。")?;
        if e.is_complex() {
            continue;
        }
        let p = e.params();
        match e.name() {
            "IFCRELAGGREGATES" | "IFCRELCONTAINEDINSPATIALSTRUCTURE" => {
                let (parent, children) =
                    if e.name() == "IFCRELAGGREGATES" { (reference(p.get(4))?, refs(p.get(5))?) } else { (reference(p.get(5))?, refs(p.get(4))?) };
                if ex.get(parent).is_none() || children.iter().any(|id| ex.get(*id).is_none()) {
                    return Err(format!("#{id}: 階層関係の参照先がありません。"));
                }
                if !document.objects.contains_key(&parent) || children.iter().any(|id| !document.objects.contains_key(id)) {
                    document.diagnostics.push(format!("#{id}: 未対応の階層要素は元データに保持します。"));
                }
                link(&mut document.objects, parent, children)?;
            }
            "IFCRELDEFINESBYTYPE" => {
                let type_ref = reference(p.get(5))?;
                if ex.get(type_ref).is_none() {
                    return Err(format!("#{id}: 型参照先がありません。"));
                }
                for object in refs(p.get(4))? {
                    cancelled()?;
                    if let Some(o) = document.objects.get_mut(&object) {
                        if o.type_ref.is_some_and(|old| old != type_ref) {
                            return Err(format!("#{object}: 型参照が競合しています。"));
                        }
                        o.type_ref = Some(type_ref);
                    }
                }
                document.diagnostics.push(format!("#{id}: 型参照を保持します。型の継承属性とマップ形状は未展開です。"));
            }
            "IFCRELVOIDSELEMENT" | "IFCRELPROJECTSELEMENT" => {
                let object = reference(p.get(4))?;
                let feature = reference(p.get(5))?;
                if ex.get(object).is_none() || ex.get(feature).is_none() {
                    return Err(format!("#{id}: 形状修飾関係の参照先がありません。"));
                }
                if let Some(o) = document.objects.get_mut(&object) {
                    o.geometry_modifier_refs.push(id);
                }
                document.diagnostics.push(format!("#{id}: 開口または付加形状は未対応です。元関係を保持します。"));
            }
            "IFCRELDEFINESBYPROPERTIES" => {
                let Some(set) = p.get(5).and_then(Param::as_ref_id).filter(|id| document.property_sets.contains_key(id)) else {
                    document.diagnostics.push(format!("#{id}: 未対応プロパティ定義を元データに保持します。"));
                    continue;
                };
                for object in refs(p.get(4))? {
                    cancelled()?;
                    if let Some(o) = document.objects.get_mut(&object) {
                        o.property_sets.push(set);
                    } else {
                        document.diagnostics.push(format!("#{id}: プロパティの対象 #{object} は未対応です。"));
                    }
                }
            }
            _ => {}
        }
    }
    validate_hierarchy(&document.objects)?;
    for (&id, object) in &mut document.objects {
        cancelled()?;
        object.property_sets.sort_unstable();
        object.property_sets.dedup();
        if let Some(placement) = object.placement_ref
            && let Some(factor) = document.length_unit_mm
        {
            match local_frame(&ex, placement, factor, 0) {
                Ok(frame) => object.frame = Some(frame),
                Err(error) => document.diagnostics.push(format!("#{id}: {error}")),
            }
        }
        if let Some(rep) = object.representation_ref {
            if !object.geometry_modifier_refs.is_empty() {
                document.diagnostics.push(format!("#{id}: 修飾後の形状を再現できないため矩形押し出しに置換しません。"));
                continue;
            }
            match object.frame.zip(document.length_unit_mm) {
                Some((frame, factor)) => match rectangle(&ex, rep, frame, factor) {
                    Ok(shape) => object.rectangular_extrusion = Some(shape),
                    Err(error) => document.diagnostics.push(format!("#{id}: {error} 元形状を保持します。")),
                },
                None => document.diagnostics.push(format!("#{id}: 配置または単位が未解決のため形状を変換しません。")),
            }
        }
    }
    cancelled()?;
    Ok(document)
}
