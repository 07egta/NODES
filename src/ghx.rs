//! Read-only Grasshopper XML inspection and deliberately narrow, explicit conversion.
//! No Rhino SDK, script execution, network access or plugin loading.

pub mod endpoint_migration;

use crate::model::{Graph, MAX_NODES, NodeId, NodeKind};
use crate::persistence::{self, Project};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::File;
use std::io::{Read, Write};
use std::ops::Deref;
use std::path::Path;
use std::sync::Arc;
use xml::reader::{EventReader, XmlEvent};

pub const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_DEPTH: usize = 64;
const MAX_ELEMENTS: usize = 100_000;
const MAX_WIRES: usize = 32_768;
const SLIDER: &str = "57da07bd-ecab-415d-9d86-af36d7073abc";
const POINT: &str = "3581f42a-9592-4549-bd6b-1c0fc39d067b";
const ADD: &str = "a0d62394-a118-422d-abb3-6af115c75b25";
// The ParameterData type ID used in the validated modern Addition fixture.
const ADD_PARAMETER_TYPE: &str = "8ec86459-bf01-4409-baee-174d0d2b13d0";
const OLD_ADD: &str = "d18db32b-7099-4eea-85c4-8ba675ee8ec3";
const OLD_SUBTRACT: &str = "2c56ab33-c7cc-4129-886c-d5856b714010";
const OLD_MULTIPLY: &str = "b8963bb1-aa57-476e-a20e-ed6cf635a49c";
type Res<T> = Result<T, String>;

// The parsed tree is immutable once an element closes. Object and port
// details must still serialize in full, but they can share the same subtree.
#[derive(Clone, Debug, Serialize)]
#[serde(transparent)]
struct Element(Arc<ElementData>);

#[derive(Debug, Serialize)]
struct ElementData {
    tag: String,
    attributes: BTreeMap<String, String>,
    text: String,
    children: Vec<Element>,
}

impl Deref for Element {
    type Target = ElementData;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Element {
    fn named<'a>(
        &'a self,
        wrapper: &'static str,
        tag: &'static str,
    ) -> impl Iterator<Item = &'a Element> + 'a {
        self.children
            .iter()
            .filter(move |e| e.tag == wrapper)
            .flat_map(|e| &e.children)
            .filter(move |e| e.tag == tag)
    }

    fn chunks(&self) -> impl Iterator<Item = &Element> {
        self.named("chunks", "chunk")
    }

    fn items(&self) -> impl Iterator<Item = &Element> {
        self.named("items", "item")
    }

    fn name(&self) -> &str {
        self.attributes
            .get("name")
            .map(String::as_str)
            .unwrap_or("")
    }

    fn index(&self) -> Res<usize> {
        self.attributes
            .get("index")
            .ok_or_else(|| format!("missing index: {}", self.name()))?
            .parse()
            .map_err(|_| format!("invalid index: {}", self.name()))
    }

    fn chunk(&self, name: &str) -> Res<Option<&Element>> {
        unique(self.chunks().filter(|e| e.name() == name), name)
    }

    fn item(&self, name: &str) -> Res<Option<&Element>> {
        unique(self.items().filter(|e| e.name() == name), name)
    }

    fn field(&self, name: &str) -> Res<Option<&str>> {
        match self.item(name)? {
            Some(e) if e.children.is_empty() => Ok(Some(e.text.trim())),
            Some(_) => Err(format!("expected scalar item {name}")),
            None => Ok(None),
        }
    }

    fn required(&self, name: &str) -> Res<&str> {
        self.field(name)?
            .ok_or_else(|| format!("missing item {name}"))
    }
}

fn unique<'a>(
    mut entries: impl Iterator<Item = &'a Element>,
    name: &str,
) -> Res<Option<&'a Element>> {
    let first = entries.next();
    if entries.next().is_some() {
        return Err(format!("duplicate field {name}"));
    }
    Ok(first)
}

fn xml_tree(bytes: &[u8]) -> Res<Element> {
    if bytes.len() > MAX_BYTES {
        return Err("GHX exceeds 8 MiB".into());
    }
    let source = std::str::from_utf8(bytes).map_err(|_| "GHX must be UTF-8")?;
    // Reject declarations before the XML reader sees them, including internal DTDs.
    // A literal occurrence in a comment/CDATA is also rejected (fail closed).
    if source.contains('\0') || source.contains("<!DOCTYPE") || source.contains("<!ENTITY") {
        return Err("NUL, DTD and entity declarations are forbidden".into());
    }
    let mut stack: Vec<ElementData> = Vec::new();
    let mut root = None;
    let mut count = 0usize;
    for event in EventReader::new(bytes) {
        match event.map_err(|e| format!("invalid GHX XML: {e}"))? {
            XmlEvent::StartDocument { encoding, .. } => {
                if !encoding.eq_ignore_ascii_case("utf-8") {
                    return Err("only UTF-8 GHX is supported".into());
                }
            }
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                count += 1;
                if count > MAX_ELEMENTS || stack.len() >= MAX_DEPTH || attributes.len() > 32 {
                    return Err("GHX XML complexity limit exceeded".into());
                }
                if name.prefix.is_some() || name.namespace.is_some() {
                    return Err("namespaced GHX elements are not supported".into());
                }
                let mut attrs = BTreeMap::new();
                for a in attributes {
                    if a.name.prefix.is_some()
                        || a.name.namespace.is_some()
                        || attrs.insert(a.name.local_name, a.value).is_some()
                    {
                        return Err("invalid or duplicate XML attribute".into());
                    }
                }
                stack.push(ElementData {
                    tag: name.local_name,
                    attributes: attrs,
                    text: String::new(),
                    children: Vec::new(),
                });
            }
            XmlEvent::EndElement { .. } => {
                let elem = Element(Arc::new(stack.pop().ok_or("unbalanced XML")?));
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(elem);
                } else if root.replace(elem).is_some() {
                    return Err("multiple XML roots".into());
                }
            }
            XmlEvent::Characters(s) | XmlEvent::CData(s) | XmlEvent::Whitespace(s) => {
                if let Some(e) = stack.last_mut() {
                    // Reuse the parser's owned buffer for the first text event.
                    if e.text.is_empty() {
                        e.text = s;
                    } else {
                        e.text.push_str(&s);
                    }
                } else if !s.trim().is_empty() {
                    return Err("text outside archive".into());
                }
            }
            XmlEvent::ProcessingInstruction { .. } => {
                return Err("XML processing instructions are forbidden".into());
            }
            XmlEvent::EndDocument => break,
            XmlEvent::Comment(_) => {}
            // xml-rs versions with additional declaration events: reject them.
            #[allow(unreachable_patterns)]
            _ => return Err("unsupported XML event".into()),
        }
    }
    if !stack.is_empty() {
        return Err("truncated GHX XML".into());
    }
    let root = root.ok_or("empty GHX XML")?;
    if root.tag != "Archive" {
        return Err("expected a GHX Archive".into());
    }
    Ok(root)
}

fn guid(s: &str) -> Res<String> {
    let s = s.trim();
    if s.len() != 36
        || !s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
    {
        return Err("invalid GHX GUID".into());
    }
    Ok(s.to_ascii_lowercase())
}

fn finite(s: &str) -> Res<f64> {
    let v: f64 = s.trim().parse().map_err(|_| "invalid GHX number")?;
    if !v.is_finite() {
        return Err("non-finite GHX number".into());
    }
    Ok(v)
}

fn bool_field(e: &Element, name: &str) -> Res<Option<bool>> {
    e.field(name)?
        .map(|s| match s.to_ascii_lowercase().as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(format!("invalid Boolean {name}")),
        })
        .transpose()
}

fn position(e: &Element) -> Res<Option<[f32; 2]>> {
    let Some(attr) = e.chunk("Attributes")? else {
        return Ok(None);
    };
    let Some(pivot) = attr.item("Pivot")?.or(attr.item("Bounds")?) else {
        return Ok(None);
    };
    let coord = |tag| -> Res<f32> {
        let v = finite(
            &unique(pivot.children.iter().filter(|v| v.tag == tag), tag)?
                .ok_or("missing pivot coordinate")?
                .text,
        )?;
        if v.abs() > 1_000_000.0 {
            return Err("pivot out of range".into());
        }
        Ok(v as f32)
    };
    Ok(Some([coord("X")?, coord("Y")?]))
}

fn indexed<'a>(entries: impl Iterator<Item = &'a Element>) -> Res<Vec<&'a Element>> {
    let mut ordered = BTreeMap::new();
    for entry in entries {
        if ordered.insert(entry.index()?, entry).is_some() {
            return Err(format!("duplicate index: {}", entry.name()));
        }
    }
    if !ordered.keys().copied().eq(0..ordered.len()) {
        return Err("non-contiguous GHX indices".into());
    }
    Ok(ordered.into_values().collect())
}

fn refs(e: &Element, name: &str, count_name: &str) -> Res<Vec<String>> {
    let entries = indexed(e.items().filter(|item| item.name() == name))?;
    if let Some(count) = e.field(count_name)?
        && count.parse::<usize>().ok() != Some(entries.len())
    {
        return Err(format!("inconsistent {count_name}"));
    }
    entries
        .into_iter()
        .map(|item| {
            if !item.children.is_empty() {
                return Err("invalid GUID item".into());
            }
            guid(&item.text)
        })
        .collect()
}

#[derive(Debug, Serialize)]
pub struct Port {
    pub index: Option<usize>,
    pub instance_guid: String,
    pub name: String,
    pub nickname: String,
    pub sources: Vec<String>,
    // Serialized GHX settings and persistent data; no deserialization into executable values.
    details: Element,
}

fn port(e: &Element, index: Option<usize>) -> Res<Port> {
    Ok(Port {
        index,
        instance_guid: guid(e.required("InstanceGuid")?)?,
        name: e.field("Name")?.unwrap_or("").into(),
        nickname: e.field("NickName")?.unwrap_or("").into(),
        sources: refs(e, "Source", "SourceCount")?,
        details: e.clone(),
    })
}

#[derive(Debug, Serialize)]
pub struct Object {
    pub index: usize,
    pub component_guid: String,
    pub library_guid: Option<String>,
    pub instance_guid: String,
    pub name: String,
    pub nickname: String,
    pub position: Option<[f32; 2]>,
    pub preview: Option<bool>,
    pub slider_value: Option<f64>,
    pub toggle_value: Option<bool>,
    pub panel_text: Option<String>,
    pub group_members: Vec<String>,
    pub inputs: Vec<Port>,
    pub outputs: Vec<Port>,
    pub candidate_node: Option<NodeKind>,
    details: Element,
}

#[derive(Debug, Serialize)]
pub struct Connection {
    pub source_guid: String,
    pub source_object: Option<usize>,
    pub source_port: Option<usize>,
    pub target_object: usize,
    pub target_port: Option<usize>,
    pub source_order: usize,
}

/// Structural inspection counts, not a numerical compatibility certificate.
#[derive(Debug, Serialize)]
pub struct Summary {
    pub objects: usize,
    pub mapped_candidates: usize,
    pub unmapped_objects: usize,
    pub nonzero_library_ids: usize,
    pub connections: usize,
    pub resolved_connections: usize,
    pub unresolved_connections: usize,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub format: &'static str,
    pub summary: Summary,
    pub objects: Vec<Object>,
    pub connections: Vec<Connection>,
    pub diagnostics: Vec<String>,
    // Preserve the exact source, including unfamiliar component or script payloads.
    // This is inert text; it is never used by the evaluator.
    pub source_xml: String,
}

fn candidate(guid: &str) -> Option<NodeKind> {
    match guid {
        SLIDER => Some(NodeKind::Number),
        POINT => Some(NodeKind::Point),
        ADD | OLD_ADD => Some(NodeKind::Add),
        OLD_SUBTRACT => Some(NodeKind::Subtract),
        OLD_MULTIPLY => Some(NodeKind::Multiply),
        _ => None,
    }
}

// Both layouts are observed in public GHX examples. Do not guess when mixed.
fn component_ports(c: &Element) -> Res<(Vec<Port>, Vec<Port>, bool)> {
    let (parent, input, output) = if let Some(data) = c.chunk("ParameterData")? {
        if c.chunks()
            .any(|e| matches!(e.name(), "param_input" | "param_output"))
        {
            return Err("mixed GHX port layouts".into());
        }
        (data, "InputParam", "OutputParam")
    } else {
        (c, "param_input", "param_output")
    };
    let collect_ports = |tag| -> Res<Vec<Port>> {
        indexed(parent.chunks().filter(|e| e.name() == tag))?
            .into_iter()
            .enumerate()
            .map(|(i, e)| port(e, Some(i)))
            .collect()
    };
    let inputs = collect_ports(input)?;
    let outputs = collect_ports(output)?;
    let has_component_layout = input == "InputParam" || !inputs.is_empty() || !outputs.is_empty();
    if input == "InputParam" {
        for (key, len) in [("InputCount", inputs.len()), ("OutputCount", outputs.len())] {
            if let Some(value) = parent.field(key)?
                && value.parse::<usize>().ok() != Some(len)
            {
                return Err(format!("inconsistent {key}"));
            }
        }
    }
    Ok((inputs, outputs, has_component_layout))
}

fn numeric_source(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::Number | NodeKind::Add | NodeKind::Subtract | NodeKind::Multiply
    )
}

fn input_keys(kind: NodeKind) -> &'static [&'static str] {
    match kind {
        NodeKind::Point => &["x", "y", "z"],
        NodeKind::Add | NodeKind::Subtract | NodeKind::Multiply => &["a", "b"],
        _ => &[],
    }
}

pub fn inspect(bytes: &[u8]) -> Res<Report> {
    let root = xml_tree(bytes)?;
    let definition = root.chunk("Definition")?.ok_or("missing Definition")?;
    let direct = definition.chunk("DefinitionObjects")?;
    let nested = match definition.chunk("DefinitionProperties")? {
        Some(p) => p.chunk("DefinitionObjects")?,
        None => None,
    };
    let collection = match (direct, nested) {
        (Some(e), None) | (None, Some(e)) => e,
        _ => return Err("missing or ambiguous DefinitionObjects".into()),
    };
    if collection.chunks().any(|e| e.name() != "Object") {
        return Err("unrecognized DefinitionObjects structure".into());
    }
    let entries = indexed(collection.chunks())?;
    if entries.len() > MAX_NODES {
        return Err("too many GHX objects".into());
    }
    if let Some(count) = collection.field("ObjectCount")?
        && count.parse::<usize>().ok() != Some(entries.len())
    {
        return Err("inconsistent ObjectCount".into());
    }
    allowed(collection, &["ObjectCount"], &["Object"])?;
    let mut objects = Vec::with_capacity(entries.len());
    let mut diagnostics = Vec::new();
    for (index, obj) in entries.into_iter().enumerate() {
        let c = obj.chunk("Container")?.ok_or("missing object Container")?;
        let component_guid = guid(obj.required("GUID")?)?;
        let library_guid = obj.field("Lib")?.map(guid).transpose()?;
        let instance_guid = guid(c.required("InstanceGuid")?)?;
        let name = obj
            .field("Name")?
            .or(c.field("Name")?)
            .unwrap_or("")
            .to_string();
        let nickname = c.field("NickName")?.unwrap_or("").to_string();
        let (mut inputs, mut outputs, has_component_layout) = component_ports(c)?;
        let group_members = refs(c, "ID", "ID_Count")?;
        // Stand-alone parameter objects identify their sources/outputs by their own GUID.
        let direct_sources = refs(c, "Source", "SourceCount")?;
        if !direct_sources.is_empty() {
            inputs.push(port(c, None)?);
        }
        // A component layout (modern ParameterData or indexed legacy ports)
        // cannot acquire an implicit standalone output merely because none
        // was archived. Only the standalone representation has that fallback.
        if outputs.is_empty() && !has_component_layout && name != "Group" {
            let mut standalone = port(c, None)?;
            standalone.sources.clear();
            outputs.push(standalone);
        }
        let slider_value = match c.chunk("Slider")? {
            Some(slider) => slider.field("Value")?.map(finite).transpose()?,
            None => None,
        };
        let candidate_node = candidate(&component_guid);
        if candidate_node.is_none() {
            diagnostics.push(format!(
                "unsupported object #{index} {name} ({component_guid})"
            ));
        }
        objects.push(Object {
            index,
            component_guid,
            library_guid,
            instance_guid,
            name,
            nickname,
            position: position(c)?,
            preview: bool_field(c, "Hidden")?.map(|b| !b),
            slider_value,
            toggle_value: bool_field(c, "ToggleValue")?,
            panel_text: c.item("UserText")?.map(|e| e.text.clone()),
            group_members,
            inputs,
            outputs,
            candidate_node,
            details: obj.clone(),
        });
    }
    // Reports retain only the object subtrees, not archive-level metadata.
    // Port details share the same allocations as their parent object.
    drop(root);
    let mut all_ids = BTreeSet::new();
    let mut output_owner = BTreeMap::new();
    for object in &objects {
        if !all_ids.insert(object.instance_guid.as_str()) {
            return Err("duplicate object GUID".into());
        }
        for p in object.inputs.iter().chain(&object.outputs) {
            if p.index.is_some() && !all_ids.insert(p.instance_guid.as_str()) {
                return Err("duplicate port GUID".into());
            }
        }
        for p in &object.outputs {
            if output_owner
                .insert(p.instance_guid.as_str(), (object.index, p.index))
                .is_some()
            {
                return Err("duplicate output GUID".into());
            }
        }
    }
    drop(all_ids);
    let mut connections = Vec::new();
    let mut parents: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); objects.len()];
    for obj in &objects {
        for p in &obj.inputs {
            for (source_order, source_guid) in p.sources.iter().enumerate() {
                if connections.len() >= MAX_WIRES {
                    return Err("too many GHX wires".into());
                }
                let owner = output_owner.get(source_guid.as_str()).copied();
                if let Some((i, _)) = owner {
                    parents[obj.index].insert(i);
                } else {
                    diagnostics.push(format!(
                        "unresolved source {source_guid} for object #{}",
                        obj.index
                    ));
                }
                connections.push(Connection {
                    source_guid: source_guid.clone(),
                    source_object: owner.map(|p| p.0),
                    source_port: owner.and_then(|p| p.1),
                    target_object: obj.index,
                    target_port: p.index,
                    source_order,
                });
            }
        }
    }
    drop(output_owner);
    // Iterative cycle detection, including unsupported nodes where wires are known.
    let mut indegree: Vec<_> = parents.iter().map(BTreeSet::len).collect();
    let mut after = vec![Vec::new(); objects.len()];
    for (child, sources) in parents.iter().enumerate() {
        for &source in sources {
            after[source].push(child);
        }
    }
    drop(parents);
    let mut queue: VecDeque<_> = indegree
        .iter()
        .enumerate()
        .filter(|(_, d)| **d == 0)
        .map(|(i, _)| i)
        .collect();
    let mut seen = 0;
    while let Some(i) = queue.pop_front() {
        seen += 1;
        for &child in &after[i] {
            indegree[child] -= 1;
            if indegree[child] == 0 {
                queue.push_back(child);
            }
        }
    }
    if seen != objects.len() {
        diagnostics.push("cyclic GHX graph; conversion forbidden".into());
    }
    let mapped_candidates = objects
        .iter()
        .filter(|o| o.candidate_node.is_some())
        .count();
    let resolved_connections = connections
        .iter()
        .filter(|c| c.source_object.is_some())
        .count();
    let summary = Summary {
        objects: objects.len(),
        mapped_candidates,
        unmapped_objects: objects.len() - mapped_candidates,
        nonzero_library_ids: objects
            .iter()
            .filter(|o| {
                o.library_guid
                    .as_deref()
                    .is_some_and(|g| g != "00000000-0000-0000-0000-000000000000")
            })
            .count(),
        connections: connections.len(),
        resolved_connections,
        unresolved_connections: connections.len() - resolved_connections,
    };
    Ok(Report {
        format: "nodes-ghx-inspection-v1",
        summary,
        objects,
        connections,
        diagnostics,
        source_xml: std::str::from_utf8(bytes)
            .map_err(|_| "invalid UTF-8")?
            .to_owned(),
    })
}

fn allowed(e: &Element, items: &[&str], chunks: &[&str]) -> Res<()> {
    if let Some(i) = e.items().find(|i| !items.contains(&i.name())) {
        return Err(format!("unmapped setting {}", i.name()));
    }
    if let Some(c) = e.chunks().find(|c| !chunks.contains(&c.name())) {
        return Err(format!("unmapped chunk {}", c.name()));
    }
    if e.children
        .iter()
        .any(|c| c.tag != "items" && c.tag != "chunks")
        || e.children.iter().filter(|c| c.tag == "items").count() > 1
        || e.children.iter().filter(|c| c.tag == "chunks").count() > 1
        || e.children.iter().any(|c| {
            c.children.iter().any(|v| {
                (c.tag == "items" && v.tag != "item") || (c.tag == "chunks" && v.tag != "chunk")
            })
        })
    {
        return Err("unmapped XML structure".into());
    }
    Ok(())
}

/// Explicit identity modifiers have the same semantics as absent modifiers.
/// Active or malformed modifiers require manual migration; never ignore them.
fn validate_identity_modifiers(e: &Element) -> Res<()> {
    // GH_DataMapping::None = 0, Flatten = 1, Graft = 2.
    // https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.gh-datamapping/
    // Anything else stays an unmapped setting, as before identity values were
    // accepted, so callers keep one diagnostic vocabulary for these keys.
    if !matches!(e.field("DataMapping")?, None | Some("0")) {
        return Err(
            "unmapped setting DataMapping: active or invalid GHX DataMapping requires manual migration"
                .into(),
        );
    }
    for key in ["Reverse", "Simplify"] {
        if bool_field(e, key)?.unwrap_or(false) {
            return Err(format!(
                "unmapped setting {key}: active GHX {key} requires manual migration"
            ));
        }
    }
    Ok(())
}

fn scalar_default(e: &Element) -> Res<Option<f64>> {
    let Some(p) = e.chunk("PersistentData")? else {
        return Ok(None);
    };
    allowed(p, &["Count"], &["Branch"])?;
    let branches = indexed(p.chunks())?;
    if branches.is_empty() && p.required("Count")? == "0" {
        return Ok(None);
    }
    if branches.len() != 1 || p.required("Count")? != "1" {
        return Err("non-scalar persistent data".into());
    }
    let b = branches[0];
    allowed(b, &["Count", "Path"], &["Item"])?;
    if b.required("Path")? != "{0}" || b.required("Count")? != "1" {
        return Err("non-scalar persistent path".into());
    }
    let items = indexed(b.chunks())?;
    if items.len() != 1 {
        return Err("non-scalar persistent data".into());
    }
    allowed(items[0], &["number"], &[])?;
    let number = items[0].item("number")?.ok_or("missing numeric data")?;
    let text = items[0].required("number")?;
    let type_name = number.attributes.get("type_name").map(String::as_str);
    // GH_IO.Types.GH_Types: the numeric code and name describe the same
    // serialized type. An omitted pair remains supported for legacy fixtures.
    let code_name = match number.attributes.get("type_code").map(String::as_str) {
        None => None,
        Some("3") => Some("gh_int32"),
        Some("4") => Some("gh_int64"),
        Some("5") => Some("gh_single"),
        Some("6") => Some("gh_double"),
        Some("7") => Some("gh_decimal"),
        Some(_) => return Err("unsupported persistent numeric type_code".into()),
    };
    if let (Some(name), Some(code)) = (type_name, code_name)
        && name != code
    {
        return Err("conflicting persistent numeric type_name and type_code".into());
    }
    let value = match type_name.or(code_name) {
        None | Some("gh_double") => finite(text)?,
        Some("gh_single") => {
            let single: f32 = text.parse().map_err(|_| "invalid GHX single")?;
            if !single.is_finite() {
                return Err("non-finite GHX single".into());
            }
            f64::from(single)
        }
        Some("gh_int32") => {
            let integer: i32 = text.parse().map_err(|_| "invalid GHX int32")?;
            f64::from(integer)
        }
        Some("gh_int64") => {
            let integer: i64 = text.parse().map_err(|_| "invalid GHX int64")?;
            let converted = integer as f64;
            // Compare in i128 so the saturating f64 -> i64 boundary cannot
            // mistake i64::MAX rounded to 2^63 for an exact conversion.
            if converted as i128 != i128::from(integer) {
                return Err("GHX int64 cannot be represented exactly as a NODES3D number".into());
            }
            converted
        }
        Some("gh_decimal") => {
            return Err(
                "GHX decimal requires manual migration; exact decimal type unavailable".into(),
            );
        }
        Some(_) => return Err("persistent data is not a numeric scalar".into()),
    };
    Ok(Some(value))
}

fn set_number(graph: &mut Graph, id: NodeId, key: &str, value: f64) -> Res<()> {
    let n = graph.node_mut(id).ok_or("missing imported node")?;
    let spec = n
        .kind
        .spec()
        .inputs
        .iter()
        .find(|s| s.key == key && s.default.is_some())
        .ok_or("missing numeric input")?;
    if !value.is_finite()
        || value < spec.min
        || value > spec.max
        || (spec.integer && value.fract() != 0.0)
    {
        return Err(format!("numeric value out of NODES3D range: {key}"));
    }
    n.params.insert(key.into(), value);
    Ok(())
}

/// The first multi-source slice is deliberately limited to the familiar modern
/// Addition layout. Unproven parameter types and imported modifiers must not
/// silently acquire the native merge semantics.
fn supports_slider_pair(object: &Object, c: &Element) -> Res<bool> {
    if object.component_guid != ADD
        || object.inputs.iter().filter(|p| p.sources.len() > 1).count() != 1
    {
        return Ok(false);
    }
    let Some(data) = c.chunk("ParameterData")? else {
        return Ok(false);
    };
    let inputs = refs(data, "InputId", "InputCount")?;
    let outputs = refs(data, "OutputId", "OutputCount")?;
    Ok(inputs.len() == 2
        && outputs.len() == 1
        && inputs
            .iter()
            .chain(&outputs)
            .all(|id| id == ADD_PARAMETER_TYPE))
}

fn wire_source(report: &Report, wire: &Connection, order: usize) -> Res<(usize, NodeKind)> {
    let source = wire.source_object.ok_or("unresolved source")?;
    let object = &report.objects[source];
    if object.inputs.iter().any(|p| p.sources.len() > 1) {
        return Err("downstream use of a merged GHX input requires manual migration".into());
    }
    let kind = object.candidate_node.ok_or("unknown source")?;
    let expected_port = if kind == NodeKind::Number {
        None
    } else {
        Some(0)
    };
    if !numeric_source(kind) || wire.source_port != expected_port || wire.source_order != order {
        return Err("unsupported wire mapping".into());
    }
    Ok((source, kind))
}

/// Strict, all-or-nothing scalar conversion. Unsupported objects are never dropped or executed.
/// Inspect first to retain information that cannot be represented by the one-output native graph.
pub fn convert(bytes: &[u8]) -> Res<Project> {
    convert_report(&inspect(bytes)?)
}

fn convert_report(report: &Report) -> Res<Project> {
    if !report.diagnostics.is_empty() {
        return Err(format!(
            "conversion refused; run --inspect-ghx: {}",
            report.diagnostics[0]
        ));
    }
    if report.objects.is_empty() {
        return Err("empty GHX graph".into());
    }
    let mut graph = Graph::default();
    let mut ids = Vec::new();
    for object in &report.objects {
        let kind = object.candidate_node.ok_or("unsupported component")?;
        let c = object
            .details
            .chunk("Container")?
            .ok_or("missing Container")?;
        allowed(&object.details, &["GUID", "Name", "Lib"], &["Container"])?;
        if let Some(lib) = object.details.field("Lib")?
            && guid(lib)? != "00000000-0000-0000-0000-000000000000"
        {
            return Err("external component library is not convertible".into());
        }
        if let Some(attributes) = c.chunk("Attributes")? {
            allowed(attributes, &["Bounds", "Pivot", "Selected"], &[])?;
        }
        allowed(
            c,
            &[
                "Description",
                "InstanceGuid",
                "Name",
                "NickName",
                "Optional",
                "SourceCount",
                "Hidden",
                "Locked",
            ],
            &[
                "Attributes",
                "Slider",
                "param_input",
                "param_output",
                "ParameterData",
            ],
        )?;
        if let Some(data) = c.chunk("ParameterData")? {
            allowed(
                data,
                &["InputCount", "OutputCount", "InputId", "OutputId"],
                &["InputParam", "OutputParam"],
            )?;
            for (key, count, len) in [
                ("InputId", "InputCount", object.inputs.len()),
                ("OutputId", "OutputCount", object.outputs.len()),
            ] {
                let type_ids = refs(data, key, count)?;
                if type_ids.len() != len {
                    return Err("inconsistent ParameterData port types".into());
                }
                // Modern arithmetic has only been validated with this parameter
                // type. A familiar component GUID does not prove port semantics.
                if matches!(
                    kind,
                    NodeKind::Add | NodeKind::Subtract | NodeKind::Multiply
                ) && type_ids.iter().any(|id| id != ADD_PARAMETER_TYPE)
                {
                    return Err(format!("unverified arithmetic ParameterData type: {key}"));
                }
            }
        }
        if bool_field(c, "Locked")?.unwrap_or(false) {
            return Err("locked node requires manual migration".into());
        }
        let id = graph.add(kind, object.position.ok_or("missing object pivot")?)?;
        let n = graph.node_mut(id).ok_or("missing imported node")?;
        n.name = if object.nickname.is_empty() {
            object.name.clone()
        } else {
            object.nickname.clone()
        };
        n.preview = object.preview.unwrap_or(true);
        if kind == NodeKind::Number {
            if !object.inputs.is_empty()
                || object.outputs.len() != 1
                || object.outputs[0].index.is_some()
                || c.chunks()
                    .any(|e| matches!(e.name(), "param_input" | "param_output" | "ParameterData"))
            {
                return Err("unexpected slider port structure".into());
            }
            let slider = c.chunk("Slider")?.ok_or("missing Slider")?;
            allowed(
                slider,
                &[
                    "Digits",
                    "GripDisplay",
                    "Interval",
                    "Max",
                    "Min",
                    "SnapCount",
                    "Value",
                ],
                &[],
            )?;
            let value = object.slider_value.ok_or("missing slider value")?;
            let min = finite(slider.required("Min")?)?;
            let max = finite(slider.required("Max")?)?;
            if min > max || value < min || value > max {
                return Err("invalid slider range".into());
            }
            set_number(&mut graph, id, "value", value)?;
        } else {
            let keys = input_keys(kind);
            if c.chunk("Slider")?.is_some()
                || object.inputs.len() != keys.len()
                || object.outputs.len() != 1
                || object.outputs[0].index != Some(0)
                || !object.outputs[0].sources.is_empty()
            {
                return Err("unexpected scalar component port structure".into());
            }
            allowed(
                &object.outputs[0].details,
                &[
                    "Description",
                    "InstanceGuid",
                    "Name",
                    "NickName",
                    "Optional",
                    "SourceCount",
                    "DataMapping",
                    "Reverse",
                    "Simplify",
                ],
                &["Attributes"],
            )?;
            validate_identity_modifiers(&object.outputs[0].details)?;
            for (i, p) in object.inputs.iter().enumerate() {
                let name_ok = if kind == NodeKind::Point {
                    p.name == ["X", "Y", "Z"][i]
                        || p.name == ["X coordinate", "Y coordinate", "Z coordinate"][i]
                } else {
                    p.name == ["A", "B"][i]
                };
                if p.index != Some(i)
                    || !name_ok
                    || match p.sources.as_slice() {
                        [] | [_] => false,
                        [a, b] => {
                            a == b
                                || !supports_slider_pair(object, c)?
                                || p.details.chunk("PersistentData")?.is_some()
                        }
                        _ => true,
                    }
                {
                    return Err("unsupported scalar input layout".into());
                }
                allowed(
                    &p.details,
                    &[
                        "Description",
                        "InstanceGuid",
                        "Name",
                        "NickName",
                        "Optional",
                        "Source",
                        "SourceCount",
                        "DataMapping",
                        "Reverse",
                        "Simplify",
                    ],
                    &["Attributes", "PersistentData"],
                )?;
                validate_identity_modifiers(&p.details)?;
                if let Some(value) = scalar_default(&p.details)? {
                    set_number(&mut graph, id, keys[i], value)?;
                } else if p.sources.is_empty() {
                    return Err("missing explicit scalar default".into());
                }
            }
        }
        ids.push(id);
    }
    for wires in report
        .connections
        .chunk_by(|a, b| a.target_object == b.target_object && a.target_port == b.target_port)
    {
        let wire = &wires[0];
        let target_port = wire
            .target_port
            .ok_or("stand-alone parameter input not convertible")?;
        let target = &report.objects[wire.target_object];
        let target_kind = target.candidate_node.ok_or("unknown target")?;
        let key = *input_keys(target_kind)
            .get(target_port)
            .ok_or("unsupported wire mapping")?;
        let (first, kind) = wire_source(report, wire, 0)?;
        if kind != NodeKind::Number && target.inputs.iter().any(|p| p.sources.len() > 1) {
            return Err("only Number Slider sources can feed this GHX Addition".into());
        }
        let source_id = match wires {
            [_] => ids[first],
            [_, second] => {
                let (second, second_kind) = wire_source(report, second, 1)?;
                if kind != NodeKind::Number || second_kind != NodeKind::Number || first == second {
                    return Err("only two distinct Number Sliders can share this GHX input".into());
                }
                // Two validated Number Sliders each produce one item on {0}.
                // MergeTree appends one branch in the archived wire order,
                // without changing the native one-wire-per-input graph.
                let [x, y] = target.position.ok_or("missing object pivot")?;
                let helper = graph.add(
                    NodeKind::MergeTree,
                    [
                        (x - 140.).max(-1_000_000.),
                        (y + 80. * target_port as f32).min(1_000_000.),
                    ],
                )?;
                let node = graph.node_mut(helper).ok_or("missing GHX merge node")?;
                node.name = format!("GHX 接続順 ({})", target.inputs[target_port].name);
                node.preview = false;
                graph.connect(ids[first], helper, "a")?;
                graph.connect(ids[second], helper, "b")?;
                helper
            }
            _ => return Err("unsupported GHX source count".into()),
        };
        graph.connect(source_id, ids[wire.target_object], key)?;
    }
    let project = Project::new("Imported GHX (scalar subset)", graph);
    project.validate()?;
    Ok(project)
}

fn extension(path: &Path, expected: &str) -> bool {
    path.extension()
        .and_then(|v| v.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case(expected))
}

fn read_ghx(path: &Path) -> Res<Vec<u8>> {
    if !extension(path, "ghx") {
        return Err("only .ghx is supported; save .gh as GHX first".into());
    }
    if !std::fs::metadata(path)
        .map_err(|e| e.to_string())?
        .is_file()
    {
        return Err("GHX source must be a regular file".into());
    }
    let file = File::open(path).map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("GHX source must be a regular file".into());
    }
    let mut bytes = Vec::new();
    file.take((MAX_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_BYTES {
        return Err("GHX exceeds 8 MiB".into());
    }
    Ok(bytes)
}

pub fn inspect_file(input: &Path, output: &Path) -> Res<()> {
    if !extension(output, "json") {
        return Err("inspection output must be .json".into());
    }
    let report = inspect(&read_ghx(input)?)?;
    // Bound serialized output independently of the input; keep the old destination on failure.
    persistence::atomic_write(output, |file| {
        let mut writer = BoundedWriter {
            inner: file,
            remaining: 64 * 1024 * 1024,
        };
        serde_json::to_writer(&mut writer, &report).map_err(std::io::Error::other)?;
        writer.write_all(b"\n")
    })
}

struct BoundedWriter<W> {
    inner: W,
    remaining: usize,
}
impl<W: Write> Write for BoundedWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.remaining {
            return Err(std::io::Error::other("GHX report exceeds 64 MiB"));
        }
        let n = self.inner.write(bytes)?;
        self.remaining -= n;
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// Parse once and return the inert report even if strict conversion is refused.
/// A caller must not treat mapped candidates as successfully converted nodes.
pub fn prepare_import(path: &Path) -> Res<(Report, Res<Project>)> {
    let report = inspect(&read_ghx(path)?)?;
    let conversion = convert_report(&report);
    Ok((report, conversion))
}

/// Load and convert a GHX file without writing or evaluating the native project.
pub fn convert_path(input: &Path) -> Res<Project> {
    convert(&read_ghx(input)?)
}

pub fn convert_file(input: &Path, output: &Path) -> Res<()> {
    if !extension(output, "morph") {
        return Err("conversion output must be .morph".into());
    }
    let project = convert_path(input)?;
    persistence::save(output, &project)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine::Evaluator, model::Value};
    const SAMPLE: &[u8] = include_bytes!("../examples/interop/scalar-point.ghx");

    #[test]
    fn report_details_share_immutable_xml_subtrees() {
        let report = inspect(SAMPLE).unwrap();
        let slider = &report.objects[0];
        let container = slider.details.chunk("Container").unwrap().unwrap();
        assert!(Arc::ptr_eq(&container.0, &slider.outputs[0].details.0));

        let component = &report.objects[1];
        let container = component.details.chunk("Container").unwrap().unwrap();
        let (inputs, outputs, _) = component_ports(container).unwrap();
        assert!(!inputs.is_empty());
        assert!(!outputs.is_empty());
        assert_eq!(inputs.len(), component.inputs.len());
        assert_eq!(outputs.len(), component.outputs.len());
        for (archived, retained) in inputs
            .iter()
            .chain(&outputs)
            .zip(component.inputs.iter().chain(&component.outputs))
        {
            assert!(Arc::ptr_eq(&archived.details.0, &retained.details.0));
            assert_eq!(
                serde_json::to_value(&archived.details).unwrap(),
                serde_json::to_value(&retained.details).unwrap()
            );
        }
    }

    #[test]
    fn source_and_port_identity_and_scalar_evaluation() {
        let report = inspect(SAMPLE).unwrap();
        assert_eq!(report.objects.len(), 2);
        assert_eq!(report.connections.len(), 1);
        assert_eq!(report.connections[0].source_object, Some(0));
        assert_eq!(report.connections[0].target_port, Some(0));
        assert_eq!(report.source_xml.as_bytes(), SAMPLE);
        let project = convert(SAMPLE).unwrap();
        let evaluation = Evaluator::default().evaluate(&project.graph, &|| false);
        let point = evaluation.outputs[&project.graph.nodes[1].id]
            .as_ref()
            .unwrap();
        assert_eq!(
            point.branches.values().flatten().next(),
            Some(&Value::Point([7., 2., 3.]))
        );
    }

    #[test]
    fn modern_parameter_data_numeric_arithmetic() {
        let sample = include_str!("../examples/interop/scalar-add.ghx");
        for (guid, expected) in [
            (ADD, 14.0),
            (OLD_ADD, 14.0),
            (OLD_SUBTRACT, 0.0),
            (OLD_MULTIPLY, 49.0),
        ] {
            let xml = sample.replace(ADD, guid);
            let report = inspect(xml.as_bytes()).unwrap();
            assert_eq!(report.summary.mapped_candidates, 2);
            assert_eq!(report.summary.resolved_connections, 2);
            assert_eq!(report.summary.unmapped_objects, 0);
            let p = convert(xml.as_bytes()).unwrap();
            let result = Evaluator::default().evaluate(&p.graph, &|| false);
            assert_eq!(
                result.outputs[&p.graph.nodes[1].id]
                    .as_ref()
                    .unwrap()
                    .branches
                    .values()
                    .flatten()
                    .next(),
                Some(&Value::Number(expected))
            );
        }
    }

    #[test]
    fn rejects_ambiguous_parameter_data() {
        let sample = include_str!("../examples/interop/scalar-add.ghx");
        let mixed = sample.replace(
            "<chunk name=\"ParameterData\">",
            "<chunk name=\"param_input\" index=\"0\"/><chunk name=\"ParameterData\">",
        );
        assert!(inspect(mixed.as_bytes()).is_err());
        let wrong_count = sample.replace(
            "<item name=\"InputCount\">2</item>",
            "<item name=\"InputCount\">3</item>",
        );
        assert!(inspect(wrong_count.as_bytes()).is_err());
        let bad_types = sample.replace(
            "name=\"InputId\" index=\"1\"",
            "name=\"InputId\" index=\"2\"",
        );
        assert!(inspect(bad_types.as_bytes()).is_ok());
        assert!(convert(bad_types.as_bytes()).is_err());
    }

    #[test]
    fn explicit_zero_output_count_does_not_resolve_an_instance_guid_as_a_wire() {
        let xml = include_bytes!("../tests/fixtures/ghx-explicit-zero-output.ghx");
        let report = inspect(xml).unwrap();
        assert_eq!(report.source_xml.as_bytes(), xml);
        assert_eq!(report.objects.len(), 2);
        assert!(report.objects[0].outputs.is_empty());
        assert_eq!(report.connections.len(), 1);
        let wire = &report.connections[0];
        assert_eq!(wire.source_guid, report.objects[0].instance_guid);
        assert_eq!(wire.source_object, None);
        assert_eq!(wire.target_object, 1);
        assert_eq!(wire.target_port, Some(0));
        assert_eq!(report.summary.resolved_connections, 0);
        assert_eq!(report.summary.unresolved_connections, 1);
        assert!(convert(xml).is_err());

        // The existing stand-alone slider is still a real instance-GUID port.
        let standalone = inspect(SAMPLE).unwrap();
        assert_eq!(standalone.objects[0].outputs.len(), 1);
        assert_eq!(
            standalone.objects[0].outputs[0].instance_guid,
            standalone.objects[0].instance_guid
        );
        assert_eq!(standalone.summary.resolved_connections, 1);
    }

    #[test]
    fn component_layout_without_outputs_does_not_invent_a_source() {
        // A Windows checkout may contain CRLF even though the source literal uses LF.
        // Normalize only fixture construction, then exercise both input byte layouts.
        let sample =
            include_str!("../tests/fixtures/ghx-explicit-zero-output.ghx").replace("\r\n", "\n");
        let modern = sample.replace("<item name=\"OutputCount\">0</item>", "");
        let legacy = sample.replace(
            r#"<chunk name="ParameterData">
                      <items count="2">
                        <item name="InputCount">0</item>
                        <item name="OutputCount">0</item>
                      </items>
                      <chunks count="0" />
                    </chunk>"#,
            r#"<chunk name="param_input" index="0">
                      <items count="2">
                        <item name="InstanceGuid">abcdef01-9217-4af0-b120-000000000099</item>
                        <item name="SourceCount">0</item>
                      </items>
                      <chunks count="0" />
                    </chunk>"#,
        );
        assert_ne!(modern, sample);
        assert_ne!(legacy, sample);
        assert!(legacy.contains("<chunk name=\"param_input\" index=\"0\">"));
        for lf in [modern, legacy] {
            let crlf = lf.replace('\n', "\r\n");
            assert_ne!(
                lf, crlf,
                "test fixture must contain distinct LF and CRLF forms"
            );
            for xml in [lf, crlf] {
                let report = inspect(xml.as_bytes()).unwrap();
                assert_eq!(report.source_xml, xml);
                assert!(report.objects[0].outputs.is_empty());
                assert_eq!(report.summary.connections, 1);
                assert_eq!(report.summary.resolved_connections, 0);
                assert_eq!(report.summary.unresolved_connections, 1);
                assert_eq!(report.connections[0].source_object, None);
                assert!(convert(xml.as_bytes()).is_err());
            }
        }
    }

    #[test]
    fn explicit_identity_modifiers_convert_without_changing_scalar_results() {
        let point = std::str::from_utf8(SAMPLE).unwrap();
        let add = include_str!("../examples/interop/scalar-add.ghx");
        for (sample, name, expected) in [
            (point, "X", Value::Point([7., 2., 3.])),
            (add, "A", Value::Number(14.)),
        ] {
            let needle = format!("<item name=\"Name\">{name}</item>");
            let xml = sample.replace(
                &needle,
                &format!(
                    "{needle}<item name=\"DataMapping\">0</item><item name=\"Reverse\">false</item><item name=\"Simplify\">false</item>"
                ),
            );
            assert_ne!(xml, sample);
            let report = inspect(xml.as_bytes()).unwrap();
            assert_eq!(report.source_xml, xml);
            assert_eq!(report.summary.unresolved_connections, 0);
            let project = convert(xml.as_bytes()).unwrap();
            let result = Evaluator::default().evaluate(&project.graph, &|| false);
            assert_eq!(
                result.outputs[&project.graph.nodes[1].id]
                    .as_ref()
                    .unwrap()
                    .branches
                    .values()
                    .flatten()
                    .next(),
                Some(&expected)
            );
            for (from, to) in [
                ("DataMapping\">0", "DataMapping\">1"),
                ("DataMapping\">0", "DataMapping\">2"),
                ("DataMapping\">0", "DataMapping\">99"),
                ("Reverse\">false", "Reverse\">true"),
                ("Simplify\">false", "Simplify\">true"),
                ("Simplify\">false", "Simplify\">invalid"),
            ] {
                let modified = xml.replace(from, to);
                assert_ne!(modified, xml);
                let report = inspect(modified.as_bytes()).unwrap();
                assert_eq!(report.source_xml, modified);
                assert!(convert(modified.as_bytes()).is_err());
            }
        }
    }

    #[test]
    fn unknown_arithmetic_parameter_type_is_not_silently_converted() {
        let sample = include_str!("../examples/interop/scalar-add.ghx");
        for key in ["InputId", "OutputId"] {
            let from = format!("name=\"{key}\" index=\"0\">{ADD_PARAMETER_TYPE}");
            let xml = sample.replace(
                &from,
                &format!("name=\"{key}\" index=\"0\">aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa"),
            );
            assert_ne!(xml, sample);
            let report = inspect(xml.as_bytes()).unwrap();
            assert_eq!(report.source_xml, xml);
            assert_eq!(report.summary.resolved_connections, 2);
            assert_eq!(report.summary.mapped_candidates, 2);
            assert!(
                convert(xml.as_bytes())
                    .err()
                    .is_some_and(|e| e.contains("unverified arithmetic ParameterData type"))
            );
        }
    }

    #[test]
    fn unsupported_object_preserves_wire_and_source() {
        let xml = std::str::from_utf8(SAMPLE)
            .unwrap()
            .replace(POINT, "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa");
        let report = inspect(xml.as_bytes()).unwrap();
        assert_eq!(report.objects.len(), 2);
        assert_eq!(report.connections.len(), 1);
        assert_eq!(report.source_xml, xml);
        assert_eq!(report.summary.unmapped_objects, 1);
        assert_eq!(report.summary.resolved_connections, 1);
        assert!(!report.diagnostics.is_empty());
        assert!(convert(xml.as_bytes()).is_err());
    }

    #[test]
    fn invalid_xml_and_limits() {
        assert!(inspect(b"<!DOCTYPE Archive [<!ENTITY x SYSTEM 'file:///etc/passwd'>]><Archive>&x;</Archive>").is_err());
        assert!(inspect(b"<Archive><chunks>").is_err());
        assert!(inspect(&vec![b' '; MAX_BYTES + 1]).is_err());
        let deep = format!(
            "{}{}",
            "<x>".repeat(MAX_DEPTH + 1),
            "</x>".repeat(MAX_DEPTH + 1)
        );
        assert!(inspect(deep.as_bytes()).is_err());
        assert!(inspect(b"<Archive/><!--x--><Archive/>").is_err());
    }

    #[test]
    fn unexpected_tree_settings_and_multiple_wires_are_not_silently_converted() {
        let text = std::str::from_utf8(SAMPLE).unwrap();
        let graft = text.replace(
            "<item name=\"Name\">X</item>",
            "<item name=\"Name\">X</item><item name=\"DataMapping\">2</item>",
        );
        assert!(inspect(graft.as_bytes()).is_ok());
        assert!(convert(graft.as_bytes()).is_err());
        let multi = text.replace("<item name=\"SourceCount\">1</item>",
            "<item name=\"SourceCount\">2</item><item name=\"Source\" index=\"1\">11111111-1111-1111-1111-111111111111</item>");
        assert_eq!(inspect(multi.as_bytes()).unwrap().connections.len(), 2);
        assert!(convert(multi.as_bytes()).is_err());
    }

    #[test]
    fn invalid_numbers_dangling_wires_and_cycles() {
        let text = std::str::from_utf8(SAMPLE).unwrap();
        assert!(convert(text.replace(">7</item>", ">NaN</item>").as_bytes()).is_err());
        let missing = text.replace(
            "name=\"Source\" index=\"0\">11111111-1111-1111-1111-111111111111",
            "name=\"Source\" index=\"0\">99999999-9999-9999-9999-999999999999",
        );
        let report = inspect(missing.as_bytes()).unwrap();
        assert_eq!(report.connections[0].source_object, None);
        assert_eq!(report.summary.unresolved_connections, 1);
        assert!(convert(missing.as_bytes()).is_err());
        let cycle = text.replace(
            "name=\"Source\" index=\"0\">11111111-1111-1111-1111-111111111111",
            "name=\"Source\" index=\"0\">55555555-5555-5555-5555-555555555555",
        );
        assert!(
            inspect(cycle.as_bytes())
                .unwrap()
                .diagnostics
                .iter()
                .any(|s| s.contains("cyclic"))
        );
        assert!(convert(cycle.as_bytes()).is_err());
    }
}
