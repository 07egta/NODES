//! Bounded 3MF Core mesh import. Geometry only, not a slicer project reader.
use crate::engine::{cancelled, validate_mesh};
use crate::model::{MAX_TRIANGLES, MAX_VERTICES, Mesh};
use crate::stl_export::crc32;
use std::collections::{HashMap, HashSet};
use xml::attribute::OwnedAttribute;
use xml::reader::{EventReader, XmlEvent};

const CORE: &str = "http://schemas.microsoft.com/3dmanufacturing/core/2015/02";
const TRIANGLE_SETS: &str = "http://schemas.microsoft.com/3dmanufacturing/trianglesets/2021/07";
const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const MODEL_REL: &str = "http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel";
const MODEL_PATH: &str = "3D/3dmodel.model";
const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_RELS: usize = 256 * 1024;
const MAX_ENTRIES: usize = 4096;
pub(crate) const MAX_RESOURCES: usize = 4096;
const MAX_COMPONENTS: usize = 100_000;
const MAX_INSTANCE_VISITS: usize = 100_000;
const MAX_COMPONENT_DEPTH: usize = 64;
const BAD_ZIP: &str = "3MF の ZIP 構造が不正か、未対応の形式です。";
const BAD_XML: &str = "3MF の XML 構造または数値が不正です。";
const LIMIT: &str = "3MF の読み込み上限を超えています。";
const UNSUPPORTED: &str =
    "未対応の 3MF 構造です。単純なメッシュの 3MF または STL を使用してください。";

type Res<T> = Result<T, String>;

fn bytes_at(b: &[u8], at: usize, len: usize) -> Res<&[u8]> {
    b.get(at..at.checked_add(len).ok_or(BAD_ZIP)?)
        .ok_or_else(|| BAD_ZIP.into())
}
fn u16_at(b: &[u8], at: usize) -> Res<usize> {
    let raw = bytes_at(b, at, 2)?.try_into().map_err(|_| BAD_ZIP)?;
    Ok(usize::from(u16::from_le_bytes(raw)))
}
fn u32_at(b: &[u8], at: usize) -> Res<usize> {
    let raw = bytes_at(b, at, 4)?.try_into().map_err(|_| BAD_ZIP)?;
    usize::try_from(u32::from_le_bytes(raw)).map_err(|_| BAD_ZIP.into())
}

// ZIP names are never used as filesystem paths. Reject ambiguous or unsafe
// spellings even on ignored entries; directory markers may end in one slash.
fn safe_zip_name(name: &[u8]) -> bool {
    let path = name.strip_suffix(b"/").unwrap_or(name);
    !path.is_empty()
        && !path
            .iter()
            .any(|&c| c.is_ascii_control() || matches!(c, b'\\' | b':'))
        && path
            .split(|&c| c == b'/')
            .all(|part| !part.is_empty() && part != b"." && part != b"..")
}

/// Read a single named part using the central directory (including archives with
/// data descriptors). Never extract files or resolve external relationships.
/// ZIP64, multidisk, encryption, and non-store/non-deflate methods are unsupported.
pub(crate) fn zip_part(
    b: &[u8],
    wanted: &str,
    limit: usize,
    stop: &dyn Fn() -> bool,
) -> Res<Vec<u8>> {
    let last = b.len().checked_sub(22).ok_or(BAD_ZIP)?;
    let first = last.saturating_sub(65_535);
    let end = (first..=last)
        .rev()
        .find(|&i| {
            b.get(i..i + 4) == Some(b"PK\x05\x06".as_slice())
                && u16_at(b, i + 20).is_ok_and(|n| i + 22 + n == b.len())
        })
        .ok_or(BAD_ZIP)?;
    let count = u16_at(b, end + 10)?;
    let cd_len = u32_at(b, end + 12)?;
    let cd_start = u32_at(b, end + 16)?;
    if u16_at(b, end + 4)? != 0
        || u16_at(b, end + 6)? != 0
        || u16_at(b, end + 8)? != count
        || count > MAX_ENTRIES
        || cd_start.checked_add(cd_len) != Some(end)
    {
        return Err(BAD_ZIP.into());
    }
    let mut at = cd_start;
    let mut found = None;
    let mut names = HashSet::new();
    for _ in 0..count {
        cancelled(stop)?;
        if bytes_at(b, at, 4)? != b"PK\x01\x02" || at + 46 > end {
            return Err(BAD_ZIP.into());
        }
        let flags = u16_at(b, at + 8)?;
        let method = u16_at(b, at + 10)?;
        let crc = u32_at(b, at + 16)? as u32;
        let packed = u32_at(b, at + 20)?;
        let size = u32_at(b, at + 24)?;
        let name_len = u16_at(b, at + 28)?;
        let extra_len = u16_at(b, at + 30)?;
        let comment_len = u16_at(b, at + 32)?;
        let disk = u16_at(b, at + 34)?;
        let offset = u32_at(b, at + 42)?;
        let name = bytes_at(b, at + 46, name_len)?;
        at += 46 + name_len + extra_len + comment_len;
        if at > end || disk != 0 || !safe_zip_name(name) || !names.insert(name) {
            return Err(BAD_ZIP.into());
        }
        if name != wanted.as_bytes() {
            continue;
        }
        if found.is_some() || flags & !0x080e != 0 || !matches!(method, 0 | 8) {
            return Err(BAD_ZIP.into());
        }
        if size > limit || packed > MAX_BYTES {
            return Err(LIMIT.into());
        }
        if offset >= cd_start || bytes_at(b, offset, 4)? != b"PK\x03\x04" {
            return Err(BAD_ZIP.into());
        }
        let local_flags = u16_at(b, offset + 6)?;
        let local_method = u16_at(b, offset + 8)?;
        let local_name_len = u16_at(b, offset + 26)?;
        let local_extra_len = u16_at(b, offset + 28)?;
        if local_flags != flags
            || local_method != method
            || bytes_at(b, offset + 30, local_name_len)? != name
        {
            return Err(BAD_ZIP.into());
        }
        if flags & 8 == 0
            && (u32_at(b, offset + 14)? as u32 != crc
                || u32_at(b, offset + 18)? != packed
                || u32_at(b, offset + 22)? != size)
        {
            return Err(BAD_ZIP.into());
        }
        let data_at = offset + 30 + local_name_len + local_extra_len;
        if data_at.checked_add(packed).is_none_or(|e| e > cd_start) {
            return Err(BAD_ZIP.into());
        }
        let input = bytes_at(b, data_at, packed)?;
        cancelled(stop)?;
        let data = if method == 0 {
            if packed != size {
                return Err(BAD_ZIP.into());
            }
            input.to_vec()
        } else {
            miniz_oxide::inflate::decompress_to_vec_with_limit(input, size).map_err(|_| BAD_ZIP)?
        };
        cancelled(stop)?;
        if data.len() != size || crc32(&data) != crc {
            return Err(BAD_ZIP.into());
        }
        found = Some(data);
    }
    if at != end {
        return Err(BAD_ZIP.into());
    }
    found.ok_or_else(|| format!("3MF に {wanted} がありません。"))
}

fn xml_guard(bytes: &[u8]) -> Res<()> {
    let text = std::str::from_utf8(bytes).map_err(|_| BAD_XML)?;
    if text.contains('\0') || text.contains("<!DOCTYPE") || text.contains("<!ENTITY") {
        return Err(BAD_XML.into());
    }
    Ok(())
}
fn attr<'a>(attrs: &'a [OwnedAttribute], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|a| a.name.namespace.is_none() && a.name.local_name == name)
        .map(|a| a.value.as_str())
}
fn required<'a>(attrs: &'a [OwnedAttribute], name: &str) -> Res<&'a str> {
    attr(attrs, name).ok_or_else(|| BAD_XML.into())
}
// XSD numeric types collapse XML whitespace. For single tokens, only
// trimming the edges is needed; interior or non-XML whitespace is not valid.
fn trim_xml_whitespace(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n', '\r'])
}
fn number(text: &str) -> Res<f64> {
    let n = trim_xml_whitespace(text)
        .parse::<f64>()
        .map_err(|_| BAD_XML)?;
    if !n.is_finite() {
        return Err(BAD_XML.into());
    }
    Ok(n)
}
fn id(attrs: &[OwnedAttribute], key: &str) -> Res<u32> {
    trim_xml_whitespace(required(attrs, key)?)
        .parse::<u32>()
        .map_err(|_| BAD_XML.into())
}
/// Accept the original canonical spelling, including its legacy relative form,
/// or a simple named Core model in /3D/. Return an exact, archive-local ZIP
/// name: no URI decoding, path normalization or lookup outside the archive.
fn core_model_entry(target: &str) -> Res<&str> {
    if target.strip_prefix('/').unwrap_or(target) == MODEL_PATH {
        return Ok(MODEL_PATH);
    }
    let name = target.strip_prefix("/3D/").ok_or(UNSUPPORTED)?;
    let stem = name.strip_suffix(".model").ok_or(UNSUPPORTED)?;
    if name.len() > 255
        || !stem
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        || !stem
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return Err(UNSUPPORTED.into());
    }
    Ok(&target[1..])
}

fn start_part(bytes: &[u8], stop: &dyn Fn() -> bool) -> Res<String> {
    xml_guard(bytes)?;
    let mut depth = 0usize;
    let mut found = None;
    for event in EventReader::new(bytes) {
        cancelled(stop)?;
        match event.map_err(|_| BAD_XML)? {
            XmlEvent::StartDocument { encoding, .. } => {
                if !encoding.eq_ignore_ascii_case("utf-8") {
                    return Err(UNSUPPORTED.into());
                }
            }
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                if name.namespace.as_deref() != Some(REL_NS) || attributes.len() > 32 {
                    return Err(BAD_XML.into());
                }
                match (depth, name.local_name.as_str()) {
                    (0, "Relationships") => {}
                    (1, "Relationship") => {
                        if required(&attributes, "Type")? == MODEL_REL {
                            let target = required(&attributes, "Target")?;
                            if found.is_some()
                                || attr(&attributes, "TargetMode").unwrap_or("Internal")
                                    != "Internal"
                            {
                                return Err(UNSUPPORTED.into());
                            }
                            found = Some(core_model_entry(target)?.to_owned());
                        }
                    }
                    _ => return Err(BAD_XML.into()),
                }
                depth += 1;
            }
            XmlEvent::EndElement { .. } => depth = depth.checked_sub(1).ok_or(BAD_XML)?,
            XmlEvent::Characters(s) | XmlEvent::Whitespace(s) | XmlEvent::CData(s) => {
                if !s.trim().is_empty() {
                    return Err(BAD_XML.into());
                }
            }
            XmlEvent::Comment(_) | XmlEvent::EndDocument => {}
            #[allow(unreachable_patterns)]
            _ => return Err(BAD_XML.into()),
        }
    }
    if depth != 0 {
        return Err(BAD_XML.into());
    }
    found.ok_or_else(|| BAD_XML.into())
}

fn unit_mm(attrs: &[OwnedAttribute]) -> Res<f64> {
    match attr(attrs, "unit").unwrap_or("millimeter") {
        "micron" => Ok(0.001),
        "millimeter" => Ok(1.0),
        "centimeter" => Ok(10.0),
        "inch" => Ok(25.4),
        "foot" => Ok(304.8),
        "meter" => Ok(1000.0),
        _ => Err(BAD_XML.into()),
    }
}

fn empty_mesh() -> Mesh {
    Mesh {
        vertices: Vec::new(),
        triangles: Vec::new(),
    }
}

type Transform = [f64; 12];

struct Component {
    object: u32,
    transform: Transform,
}

enum Object {
    Mesh(Mesh),
    Components(Vec<Component>),
}

fn determinant(m: &Transform) -> f64 {
    m[0] * (m[4] * m[8] - m[5] * m[7]) - m[1] * (m[3] * m[8] - m[5] * m[6])
        + m[2] * (m[3] * m[7] - m[4] * m[6])
}

fn checked_transform(m: Transform) -> Res<Transform> {
    let det = determinant(&m);
    if m.iter().any(|v| !v.is_finite()) || !det.is_finite() || det == 0.0 {
        return Err(BAD_XML.into());
    }
    Ok(m)
}

fn parse_transform(attrs: &[OwnedAttribute]) -> Res<Transform> {
    let mut m = [1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0.];
    if let Some(text) = attr(attrs, "transform") {
        let mut words = text.split_whitespace();
        for slot in &mut m {
            *slot = number(words.next().ok_or(BAD_XML)?)?;
        }
        if words.next().is_some() {
            return Err(BAD_XML.into());
        }
    }
    checked_transform(m)
}

// Row vectors apply the component-local matrix first and its parent second.
// Keep all translations in model units until the final mesh is emitted.
fn compose_transform(local: &Transform, parent: &Transform) -> Res<Transform> {
    checked_transform(std::array::from_fn(|i| {
        let row = i / 3;
        let col = i % 3;
        let v = local[row * 3] * parent[col]
            + local[row * 3 + 1] * parent[3 + col]
            + local[row * 3 + 2] * parent[6 + col];
        if row == 3 { v + parent[9 + col] } else { v }
    }))
}

/// Apply the row-vector affine transform specified by 3MF, then convert to mm.
/// Mirrored instances reverse their triangle winding to preserve orientation.
fn append_instance(
    out: &mut Mesh,
    mesh: &Mesh,
    m: &Transform,
    unit: f64,
    stop: &dyn Fn() -> bool,
) -> Res<()> {
    if out.vertices.len() + mesh.vertices.len() > MAX_VERTICES
        || out.triangles.len() + mesh.triangles.len() > MAX_TRIANGLES
    {
        return Err(LIMIT.into());
    }
    let det = determinant(m);
    let offset = out.vertices.len() as u32;
    for (i, p) in mesh.vertices.iter().enumerate() {
        if i % 4096 == 0 {
            cancelled(stop)?;
        }
        let q = std::array::from_fn(|a| {
            (p[0] * m[a] + p[1] * m[3 + a] + p[2] * m[6 + a] + m[9 + a]) * unit
        });
        if q.iter().any(|v| !v.is_finite() || v.abs() > 1.0e9) {
            return Err(BAD_XML.into());
        }
        out.vertices.push(q);
    }
    for (i, t) in mesh.triangles.iter().enumerate() {
        if i % 4096 == 0 {
            cancelled(stop)?;
        }
        let mut face = t.map(|v| v + offset);
        if det < 0.0 {
            face.swap(1, 2);
        }
        out.triangles.push(face);
    }
    Ok(())
}

// Expand only objects reachable from build items. Each component reference
// points to an earlier resource, so the graph is acyclic. Bound total visits
// across all build items as well as pending work, depth and output geometry.
fn append_object(
    out: &mut Mesh,
    objects: &HashMap<u32, Option<Object>>,
    object: u32,
    transform: Transform,
    unit: f64,
    stop: &dyn Fn() -> bool,
    visits: &mut usize,
) -> Res<()> {
    let mut pending = vec![(object, transform, 0usize)];
    while let Some((object, transform, depth)) = pending.pop() {
        cancelled(stop)?;
        if *visits >= MAX_INSTANCE_VISITS {
            return Err(LIMIT.into());
        }
        *visits += 1;
        match objects
            .get(&object)
            .ok_or(BAD_XML)?
            .as_ref()
            .ok_or(UNSUPPORTED)?
        {
            Object::Mesh(mesh) => append_instance(out, mesh, &transform, unit, stop)?,
            Object::Components(children) => {
                if depth >= MAX_COMPONENT_DEPTH
                    || pending.len() + children.len() > MAX_INSTANCE_VISITS - *visits
                {
                    return Err(LIMIT.into());
                }
                // LIFO: reverse scheduling retains XML component order.
                for child in children.iter().rev() {
                    cancelled(stop)?;
                    pending.push((
                        child.object,
                        compose_transform(&child.transform, &transform)?,
                        depth + 1,
                    ));
                }
            }
        }
    }
    Ok(())
}

// Optional Core triangle sets describe editor selections, not surface
// geometry. Check the known structure and references without expanding a range
// or treating an arbitrary namespaced subtree as harmless.
fn triangle_set_attrs(element: &str, attrs: &[OwnedAttribute], triangle_count: usize) -> Res<()> {
    let allowed: &[&str] = match element {
        "trianglesets" => &[],
        "triangleset" => &["name", "identifier"],
        "ref" => &["index"],
        "refrange" => &["startindex", "endindex"],
        _ => return Err(UNSUPPORTED.into()),
    };
    if attrs.len() != allowed.len()
        || attrs
            .iter()
            .any(|a| a.name.namespace.is_some() || !allowed.contains(&a.name.local_name.as_str()))
    {
        return Err(UNSUPPORTED.into());
    }
    match element {
        "triangleset" => {
            if required(attrs, "name")?.trim().is_empty()
                || required(attrs, "identifier")?.trim().is_empty()
            {
                return Err(BAD_XML.into());
            }
        }
        "ref" => {
            if id(attrs, "index")? as usize >= triangle_count {
                return Err(BAD_XML.into());
            }
        }
        "refrange" => {
            let start = id(attrs, "startindex")? as usize;
            let end = id(attrs, "endindex")? as usize;
            if start > end || end >= triangle_count {
                return Err(BAD_XML.into());
            }
        }
        _ => {}
    }
    Ok(())
}

fn parse_model(bytes: &[u8], stop: &dyn Fn() -> bool) -> Res<Mesh> {
    xml_guard(bytes)?;
    let mut stack: Vec<String> = Vec::new();
    let mut triangle_sets_seen = false;
    let mut ids = HashSet::new();
    let mut objects: HashMap<u32, Option<Object>> = HashMap::new();
    let mut current: Option<(u32, Mesh, bool)> = None;
    let mut out = empty_mesh();
    let mut unit = 1.0;
    let mut resources = false;
    let mut build = false;
    let mut mesh_seen = false;
    let mut components_seen = false;
    let mut object_has_properties = false;
    let mut components = Vec::new();
    let mut raw_components = 0usize;
    let mut visits = 0usize;
    let mut vertices_seen = false;
    let mut triangles_seen = false;
    let mut metadata_group_seen = false;
    let mut metadata_entry_seen = false;
    let mut raw_vertices = 0usize;
    let mut raw_triangles = 0usize;
    for (i, event) in EventReader::new(bytes).into_iter().enumerate() {
        if i % 4096 == 0 {
            cancelled(stop)?;
        }
        if i > 2_000_000 {
            return Err(LIMIT.into());
        }
        match event.map_err(|_| BAD_XML)? {
            XmlEvent::StartDocument { encoding, .. } => {
                if !encoding.eq_ignore_ascii_case("utf-8") {
                    return Err(UNSUPPORTED.into());
                }
            }
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                let namespace = name.namespace.as_deref();
                if stack.len() >= 8 || attributes.len() > 32 {
                    return Err(UNSUPPORTED.into());
                }
                let parent = stack.last().map(String::as_str).unwrap_or("");
                if namespace == Some(TRIANGLE_SETS) {
                    match (parent, name.local_name.as_str()) {
                        ("mesh", "trianglesets") if triangles_seen && !triangle_sets_seen => {
                            triangle_sets_seen = true
                        }
                        ("trianglesets", "triangleset") | ("triangleset", "ref" | "refrange") => {}
                        _ => return Err(UNSUPPORTED.into()),
                    }
                    let count = current.as_ref().ok_or(BAD_XML)?.1.triangles.len();
                    triangle_set_attrs(&name.local_name, &attributes, count)?;
                    stack.push(name.local_name);
                    continue;
                }
                if namespace != Some(CORE)
                    || attributes.iter().any(|a| {
                        a.name.namespace.is_some()
                            && !(a.name.namespace.as_deref()
                                == Some("http://www.w3.org/XML/1998/namespace")
                                && a.name.local_name == "lang")
                    })
                {
                    return Err(UNSUPPORTED.into());
                }
                match (parent, name.local_name.as_str()) {
                    ("", "model") => {
                        if !attr(&attributes, "requiredextensions")
                            .unwrap_or("")
                            .trim()
                            .is_empty()
                        {
                            return Err(UNSUPPORTED.into());
                        }
                        unit = unit_mm(&attributes)?;
                    }
                    ("model", "resources") if !resources && !build => resources = true,
                    ("model", "build") if resources && !build => build = true,
                    ("resources", "object") | ("resources", "basematerials") => {
                        let resource = id(&attributes, "id")?;
                        if resource == 0 || ids.len() >= MAX_RESOURCES || !ids.insert(resource) {
                            return Err(BAD_XML.into());
                        }
                        if name.local_name == "object" {
                            let is_model = match attr(&attributes, "type").unwrap_or("model") {
                                "model" => true,
                                "support" | "solidsupport" | "surface" | "other" => false,
                                _ => return Err(UNSUPPORTED.into()),
                            };
                            current = Some((resource, empty_mesh(), is_model));
                            mesh_seen = false;
                            components_seen = false;
                            object_has_properties = attr(&attributes, "pid").is_some()
                                || attr(&attributes, "pindex").is_some();
                            vertices_seen = false;
                            triangles_seen = false;
                            metadata_group_seen = false;
                        }
                    }
                    ("basematerials", "base") | ("model" | "object", "metadata") => {}
                    // Optional Core metadata may annotate objects and build items;
                    // it carries no geometry. Do not skip arbitrary subtrees.
                    ("object" | "item", "metadatagroup")
                        if !metadata_group_seen
                            && (parent == "item" || (!mesh_seen && !components_seen)) =>
                    {
                        metadata_group_seen = true;
                        metadata_entry_seen = false;
                    }
                    ("metadatagroup", "metadata") => {
                        if trim_xml_whitespace(required(&attributes, "name")?).is_empty() {
                            return Err(BAD_XML.into());
                        }
                        metadata_entry_seen = true;
                    }
                    ("object", "mesh") if !mesh_seen && !components_seen => mesh_seen = true,
                    ("object", "components")
                        if !mesh_seen && !components_seen && !object_has_properties =>
                    {
                        components_seen = true;
                    }
                    ("components", "component") => {
                        let object = id(&attributes, "objectid")?;
                        // Core resources must be defined before they are referenced.
                        if !objects.contains_key(&object) {
                            return Err(BAD_XML.into());
                        }
                        if raw_components >= MAX_COMPONENTS {
                            return Err(LIMIT.into());
                        }
                        raw_components += 1;
                        components.push(Component {
                            object,
                            transform: parse_transform(&attributes)?,
                        });
                    }
                    ("mesh", "vertices") if !vertices_seen && !triangles_seen => {
                        vertices_seen = true
                    }
                    ("mesh", "triangles") if vertices_seen && !triangles_seen => {
                        triangles_seen = true;
                        triangle_sets_seen = false;
                    }
                    ("vertices", "vertex") => {
                        raw_vertices += 1;
                        if raw_vertices > MAX_VERTICES {
                            return Err(LIMIT.into());
                        }
                        let (_, mesh, _) = current.as_mut().ok_or(BAD_XML)?;
                        mesh.vertices.push([
                            number(required(&attributes, "x")?)?,
                            number(required(&attributes, "y")?)?,
                            number(required(&attributes, "z")?)?,
                        ]);
                    }
                    ("triangles", "triangle") => {
                        raw_triangles += 1;
                        if raw_triangles > MAX_TRIANGLES {
                            return Err(LIMIT.into());
                        }
                        let (_, mesh, _) = current.as_mut().ok_or(BAD_XML)?;
                        let face = [
                            id(&attributes, "v1")?,
                            id(&attributes, "v2")?,
                            id(&attributes, "v3")?,
                        ];
                        if face.iter().any(|&v| v as usize >= mesh.vertices.len())
                            || face[0] == face[1]
                            || face[1] == face[2]
                            || face[2] == face[0]
                        {
                            return Err(BAD_XML.into());
                        }
                        mesh.triangles.push(face);
                    }
                    ("build", "item") => {
                        metadata_group_seen = false;
                        let object = id(&attributes, "objectid")?;
                        append_object(
                            &mut out,
                            &objects,
                            object,
                            parse_transform(&attributes)?,
                            unit,
                            stop,
                            &mut visits,
                        )?;
                    }
                    _ => return Err(UNSUPPORTED.into()),
                }
                stack.push(name.local_name);
            }
            XmlEvent::EndElement { .. } => match stack.pop().ok_or(BAD_XML)?.as_str() {
                "object" => {
                    let (id, mesh, is_model) = current.take().ok_or(BAD_XML)?;
                    let object = if mesh_seen && !components_seen {
                        if mesh.vertices.is_empty() || mesh.triangles.is_empty() {
                            return Err(BAD_XML.into());
                        }
                        Object::Mesh(mesh)
                    } else if components_seen && !mesh_seen && !components.is_empty() {
                        Object::Components(std::mem::take(&mut components))
                    } else {
                        return Err(BAD_XML.into());
                    };
                    objects.insert(id, is_model.then_some(object));
                }
                "metadatagroup" if !metadata_entry_seen => return Err(BAD_XML.into()),
                _ => {}
            },
            XmlEvent::Characters(s) | XmlEvent::Whitespace(s) | XmlEvent::CData(s) => {
                if !s.trim().is_empty() && stack.last().map(String::as_str) != Some("metadata") {
                    return Err(BAD_XML.into());
                }
            }
            XmlEvent::Comment(_) | XmlEvent::EndDocument => {}
            #[allow(unreachable_patterns)]
            _ => return Err(BAD_XML.into()),
        }
    }
    if !resources || !build || !stack.is_empty() || out.triangles.is_empty() {
        return Err(BAD_XML.into());
    }
    validate_mesh(&out, stop)?;
    Ok(out)
}

/// Import a simple core 3MF archive into one indexed mesh in millimetres.
/// Build instances of model objects remain separate index ranges. Unused
/// non-model mesh resources are validated structurally and not imported; a build
/// that references one is unsupported. Names, colours, materials,
/// Component objects are expanded only when a build item references them.
/// print settings and other non-geometry metadata are not retained.
pub fn parse_3mf(bytes: &[u8], stop: &dyn Fn() -> bool) -> Res<Mesh> {
    if bytes.len() > MAX_BYTES {
        return Err(LIMIT.into());
    }
    cancelled(stop)?;
    let rels = zip_part(bytes, "_rels/.rels", MAX_RELS, stop)?;
    let entry = start_part(&rels, stop)?;
    let model = zip_part(bytes, &entry, MAX_BYTES, stop)?;
    parse_model(&model, stop)
}
