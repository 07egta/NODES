//! Read-only compiled component registry and reference-catalog audit.
//! No node evaluation, file migration, or GH equivalence is inferred here.
use nodes::cluster::is_definition_node;
use nodes::model::{DataType, InputSpec, NodeKind};
use nodes::multi_port::{PRIMARY_PORT, declared_outputs};
use serde::de::{Error as _, Visitor, value::Error};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
struct Lock {
    schema_version: u32,
    source_revision: String,
    ids: Vec<String>,
    library_aliases: BTreeMap<String, String>,
    input_aliases: BTreeMap<String, BTreeMap<String, String>>,
    ghx_candidates: BTreeMap<String, String>,
}

#[derive(Default)]
struct Findings {
    errors: Vec<String>,
    warnings: Vec<String>,
}

impl Findings {
    fn error(&mut self, message: impl Into<String>) {
        self.errors.push(message.into());
    }

    fn warn(&mut self, message: impl Into<String>) {
        self.warnings.push(message.into());
    }
}

fn node_id(kind: NodeKind) -> String {
    serde_json::to_value(kind)
        .expect("NodeKind must serialize")
        .as_str()
        .expect("NodeKind must be a string")
        .to_owned()
}

fn decode_id(id: &str) -> Option<NodeKind> {
    serde_json::from_value(Value::String(id.to_owned())).ok()
}

// Ask the derived Deserialize implementation for its variant names. This is
// independent of all()/library(), and catches newly added but unlisted kinds.
// Accepted read aliases are resolved to canonical serialized IDs separately.
struct VariantProbe<'a>(&'a mut Option<&'static [&'static str]>);

impl<'de> Deserializer<'de> for VariantProbe<'_> {
    type Error = Error;

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        variants: &'static [&'static str],
        _visitor: V,
    ) -> Result<V::Value, Self::Error> {
        *self.0 = Some(variants);
        Err(Error::custom("registry variant probe"))
    }

    fn deserialize_any<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value, Self::Error> {
        Err(Error::custom("expected NodeKind enum"))
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple tuple_struct
        map struct identifier ignored_any
    }
}

fn declared_ids(findings: &mut Findings) -> BTreeSet<String> {
    let mut names = None;
    let _ = NodeKind::deserialize(VariantProbe(&mut names));
    let mut ids = BTreeSet::new();
    match names {
        Some(names) if !names.is_empty() => {
            for name in names {
                if let Some(kind) = decode_id(name) {
                    ids.insert(node_id(kind));
                } else {
                    findings.error(format!(
                        "declared deserialization name cannot decode: {name}"
                    ));
                }
            }
        }
        _ => findings.error("cannot enumerate NodeKind deserialization names"),
    }
    ids
}

fn check_input(input: &InputSpec, id: &str, findings: &mut Findings) {
    if input.key.trim().is_empty() || input.label.trim().is_empty() {
        findings.error(format!("{id}: empty input key or label"));
    }
    if input.key.trim() != input.key {
        findings.error(format!("{id}: whitespace around input key {:?}", input.key));
    }
    if let Some(default) = input.default {
        if !input.kind.accepts(DataType::Number)
            || !default.is_finite()
            || !input.min.is_finite()
            || !input.max.is_finite()
            || !(input.min..=input.max).contains(&default)
            || !input.step.is_finite()
            || input.step <= 0.
            || (input.integer && default != default.round())
        {
            findings.error(format!("{id}: invalid numeric default for {}", input.key));
        }
    } else if input.integer {
        findings.warn(format!(
            "{id}: integer input without default: {}",
            input.key
        ));
    }
}

fn registry_rows(
    lock: &Lock,
    registry: &BTreeMap<String, NodeKind>,
    library: &BTreeSet<NodeKind>,
    findings: &mut Findings,
) -> Vec<Value> {
    let mut rows = Vec::new();
    for (id, &kind) in registry {
        let spec = kind.spec();
        if spec.label.trim().is_empty()
            || spec.label == "不明なノード"
            || spec.category.trim().is_empty()
            || spec.description.trim().is_empty()
        {
            findings.error(format!("{id}: incomplete or fallback metadata"));
        }
        if spec.keywords.trim().is_empty() {
            findings.warn(format!("{id}: missing search keywords"));
        }
        let description = spec.description.trim();
        if description == spec.label.trim()
            || description.chars().count() < 6
            || matches!(description, "TODO" | "TBD" | "未記入")
        {
            findings.warn(format!("{id}: description needs review"));
        }
        let mut keys = BTreeSet::new();
        let inputs: Vec<_> = spec
            .inputs
            .iter()
            .enumerate()
            .map(|(index, input)| {
                check_input(input, id, findings);
                if !keys.insert(input.key) {
                    findings.error(format!("{id}: duplicate input key {}", input.key));
                }
                let access = nodes::node_access::for_input(kind, index);
                if access.is_none() {
                    findings.warn(format!("{id}: missing access metadata for {}", input.key));
                }
                json!({
                    "index": index,
                    "key": input.key,
                    "label": input.label,
                    "type": input.kind,
                    "default": input.default,
                    "min": input.default.map(|_| input.min),
                    "max": input.default.map(|_| input.max),
                    "step": input.default.map(|_| input.step),
                    "integer": input.integer,
                    "access": access.map(|a| a.label()),
                })
            })
            .collect();
        let outputs = declared_outputs(kind);
        let mut output_ids = BTreeSet::new();
        for output in &outputs {
            if !output_ids.insert(output.id) || output.label.trim().is_empty() {
                findings.error(format!("{id}: duplicate or unlabeled output {}", output.id));
            }
        }
        if !outputs
            .first()
            .is_some_and(|p| p.id == PRIMARY_PORT && p.kind == spec.output)
        {
            findings.error(format!("{id}: missing or inconsistent primary output"));
        }
        let registration = if is_definition_node(kind) {
            "definition_only"
        } else if kind.is_library_alias() {
            "legacy_hidden"
        } else {
            "library"
        };
        if library.contains(&kind) != (registration == "library") {
            findings.error(format!("{id}: inconsistent library visibility"));
        }
        let replacement = lock.library_aliases.get(id);
        if kind.is_library_alias() != replacement.is_some() {
            findings.error(format!(
                "{id}: hidden kind needs explicit replacement metadata"
            ));
        }
        if let Some(target) = replacement
            && !registry.get(target).is_some_and(|k| library.contains(k))
        {
            findings.error(format!(
                "{id}: replacement is not a visible registered kind: {target}"
            ));
        }
        if let Some(aliases) = lock.input_aliases.get(id) {
            for (alias, canonical) in aliases {
                if alias == canonical
                    || keys.contains(alias.as_str())
                    || !keys.contains(canonical.as_str())
                    || kind.canonical_input_key(alias) != canonical
                    || kind.canonical_input_key(canonical) != canonical
                {
                    findings.error(format!("{id}: broken input alias {alias} -> {canonical}"));
                }
            }
        }
        rows.push(json!({
            "nodes_id": id,
            "label": spec.label,
            "category": spec.category,
            "description": spec.description,
            "search_keywords": spec.keywords,
            "registration": registration,
            "library_replacement": replacement,
            "legacy_input_aliases": lock.input_aliases.get(id),
            "inputs": inputs,
            "outputs": outputs,
            "output_scope": if is_definition_node(kind) {
                "static declaration; actual cluster ports depend on definition"
            } else {
                "declared explicit-port contract; not a GH port mapping"
            },
            "compatibility": "NOT_INFERRED",
        }));
    }
    rows
}

fn guid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

fn public_id(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

// Exercise the public inspector, not a second handwritten mapping function.
// The source-literal scan discovers additional constant GUID candidates in
// the present GHX module. It does not claim to enumerate computed/plugin GUIDs.
fn ghx_candidates(lock: &Lock, findings: &mut Findings) -> BTreeMap<String, String> {
    const ADD: &str = "a0d62394-a118-422d-abb3-6af115c75b25";
    let sample = include_str!("interop/scalar-add.ghx");
    if !sample.contains(ADD) {
        findings.error("GHX probe fixture no longer contains its anchor GUID");
        return BTreeMap::new();
    }
    let candidates: BTreeSet<_> = include_str!("../src/ghx.rs")
        .split('"')
        .filter(|s| guid(s))
        .chain(lock.ghx_candidates.keys().map(String::as_str))
        .map(str::to_ascii_lowercase)
        .collect();
    let mut mapped = BTreeMap::new();
    for candidate in candidates {
        if !guid(&candidate) {
            findings.error(format!("invalid locked GHX GUID: {candidate}"));
            continue;
        }
        let xml = sample.replace(ADD, &candidate);
        match nodes::ghx::inspect(xml.as_bytes()) {
            Ok(report) => {
                if let Some(kind) = report
                    .objects
                    .iter()
                    .find(|o| o.component_guid == candidate)
                    .and_then(|o| o.candidate_node)
                {
                    mapped.insert(candidate, node_id(kind));
                }
            }
            Err(error) => findings.error(format!("GHX probe {candidate}: {error}")),
        }
    }
    for (guid, expected) in &lock.ghx_candidates {
        if mapped.get(guid) != Some(expected) {
            findings.error(format!("GHX candidate changed: {guid} -> {expected}"));
        }
    }
    mapped
}

fn mapped_id<'a>(
    row: &'a Value,
    field: &str,
    registry: &BTreeMap<String, NodeKind>,
    findings: &mut Findings,
) -> Option<&'a str> {
    match row.get(field) {
        Some(Value::Null) => None,
        Some(Value::String(id)) => {
            if !registry.contains_key(id) {
                findings.error(format!("unknown registry ID {id} in {field}"));
            }
            Some(id)
        }
        _ => {
            findings.error(format!("missing or invalid mapping field: {field}"));
            None
        }
    }
}

fn curated_rows<'a>(
    rows: &'a [Value],
    family: &str,
    registry: &BTreeMap<String, NodeKind>,
    findings: &mut Findings,
) -> Vec<&'a Value> {
    let mut names = BTreeSet::new();
    let mut guids = BTreeSet::new();
    for row in rows {
        let name = row["name"].as_str().unwrap_or_default();
        let category = row["category"].as_str().unwrap_or_default();
        if name.trim().is_empty()
            || category.trim().is_empty()
            || row["version_family"] != family
            || !names.insert((category, name))
        {
            findings.error(format!(
                "{family}: invalid or duplicate catalog row {category}/{name}"
            ));
        }
        let id = mapped_id(row, "nodes_id", registry, findings);
        let status = row["status"].as_str().unwrap_or_default();
        if !matches!(
            status,
            "VERIFIED"
                | "IMPLEMENTED"
                | "PARTIAL"
                | "APPROXIMATE"
                | "MISSING"
                | "BLOCKED"
                | "UNKNOWN"
        ) {
            findings.error(format!("{family}: unknown compatibility status for {name}"));
        }
        if matches!(
            status,
            "VERIFIED" | "IMPLEMENTED" | "PARTIAL" | "APPROXIMATE"
        ) && id.is_none()
        {
            findings.error(format!("{family}: mapped status without ID for {name}"));
        }
        match row.get("component_guid") {
            Some(Value::Null) => {}
            Some(Value::String(value))
                if guid(value) && guids.insert(value.to_ascii_lowercase()) => {}
            _ => findings.error(format!("{family}: invalid or duplicate GUID for {name}")),
        }
    }
    rows.iter().collect()
}

fn array<'a>(value: &'a Value, name: &str) -> Result<&'a [Value], String> {
    value[name]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| format!("missing array {name}"))
}

fn gh2_review(
    curated: &[&Value],
    official: &Value,
    registry: &BTreeMap<String, NodeKind>,
    findings: &mut Findings,
) -> Result<Value, String> {
    let entries = array(official, "entries")?;
    if official["product_family"] != "GH2"
        || official["inventory_count"].as_u64() != Some(entries.len() as u64)
    {
        findings.error("GH2 official inventory family or count mismatch");
    }
    let mut by_id = BTreeMap::new();
    let mut by_name = BTreeMap::<(&str, &str), Vec<String>>::new();
    for entry in entries {
        let id = entry["public_id"].as_str().unwrap_or_default();
        let name = entry["name"].as_str().unwrap_or_default();
        let category = entry["category"].as_str().unwrap_or_default();
        if !public_id(id)
            || name.trim().is_empty()
            || category.trim().is_empty()
            || by_id.insert(id.to_ascii_lowercase(), entry).is_some()
        {
            findings.error(format!("invalid or duplicate GH2 official row: {id}"));
        }
        by_name
            .entry((category, name))
            .or_default()
            .push(id.to_ascii_lowercase());
        let _ = mapped_id(entry, "nodes_node_id", registry, findings);
    }
    let build = &official["source"]["rhino_gh2_version"];
    let mut review = Vec::new();
    let mut referenced = BTreeSet::new();
    for row in curated {
        let name = row["name"].as_str().unwrap_or_default();
        let category = row["category"].as_str().unwrap_or_default();
        if &row["exact_build"] != build {
            findings.warn(format!(
                "GH2: curated and official builds differ for {name}"
            ));
        }
        let (basis, ids) = if let Some(value) = row["component_guid"].as_str() {
            let compact = value.replace('-', "").to_ascii_lowercase();
            let ids = if let Some(entry) = by_id.get(&compact) {
                if entry["name"] != name || entry["category"] != category {
                    findings.warn(format!("GH2: GUID/name/category disagreement for {name}"));
                }
                vec![compact]
            } else {
                Vec::new()
            };
            ("documented_guid", ids)
        } else {
            (
                "exact_name_and_category_review_only",
                by_name.get(&(category, name)).cloned().unwrap_or_default(),
            )
        };
        if ids.len() == 1 {
            referenced.insert(ids[0].clone());
            if let Some(official_id) = by_id[&ids[0]]["nodes_node_id"].as_str()
                && row["nodes_id"].as_str() != Some(official_id)
            {
                findings.warn(format!("GH2: conflicting mapping evidence for {name}"));
            }
        } else {
            findings.warn(format!("GH2: {} official matches for {name}", ids.len()));
        }
        review.push(json!({
            "name": name,
            "category": category,
            "catalog_nodes_id": row["nodes_id"],
            "catalog_status": row["status"],
            "match_basis": basis,
            "official_nodes_ids": ids.iter().map(|id| &by_id[id]["nodes_node_id"]).collect::<Vec<_>>(),
            "public_id_candidates": ids,
        }));
    }
    let without_review: Vec<_> = by_id
        .iter()
        .filter(|(id, _)| !referenced.contains(*id))
        .map(|(id, entry)| {
            json!({
                "public_id": id,
                "name": entry["name"],
                "category": entry["category"],
                "official_nodes_id": entry["nodes_node_id"],
                "status": entry["compatibility_status"],
            })
        })
        .collect();
    Ok(json!({
        "source": official["source"],
        "official_index_count": entries.len(),
        "official_entries_with_direct_nodes_id": entries.iter().filter(|entry| entry["nodes_node_id"].is_string()).count(),
        "curated_count": curated.len(),
        "unique_curated_review_matches": referenced.len(),
        "without_unique_curated_review_count": without_review.len(),
        "review_candidates": review,
        "without_unique_curated_review": without_review,
        "note": "Name/category matches are review hints, not GUID mappings or compatibility claims.",
    }))
}

fn build_report(revision: Option<&str>) -> Result<Value, String> {
    let lock: Lock =
        serde_json::from_str(include_str!("../docs/compatibility/component_id_lock.json"))
            .map_err(|e| e.to_string())?;
    let catalog: Value =
        serde_json::from_str(include_str!("../docs/compatibility/gh_catalog.json"))
            .map_err(|e| e.to_string())?;
    let official: Value = serde_json::from_str(include_str!(
        "../docs/compatibility/gh2_official_inventory.json"
    ))
    .map_err(|e| e.to_string())?;

    let mut findings = Findings::default();
    if lock.schema_version != 1 || catalog["schema_version"] != 1 {
        findings.error("unsupported component lock or compatibility catalog schema");
    }
    let mut registry = BTreeMap::new();
    for kind in NodeKind::all()
        .iter()
        .copied()
        .chain([NodeKind::Cluster, NodeKind::ClusterLoop])
    {
        let id = node_id(kind);
        if decode_id(&id) != Some(kind) || registry.insert(id.clone(), kind).is_some() {
            findings.error(format!(
                "duplicate or non-round-tripping persisted ID: {id}"
            ));
        }
    }
    let registered: BTreeSet<_> = registry.keys().cloned().collect();
    let declared = declared_ids(&mut findings);
    for id in declared.symmetric_difference(&registered) {
        findings.error(format!("enum and registration disagree: {id}"));
    }
    let locked: BTreeSet<_> = lock.ids.iter().cloned().collect();
    if locked.len() != lock.ids.len() || locked.is_empty() {
        findings.error("duplicate or empty locked ID inventory");
    }
    for id in &locked {
        if !registered.contains(id) || decode_id(id).is_none_or(|k| node_id(k) != *id) {
            findings.error(format!("persisted ID removed or renamed: {id}"));
        }
    }
    for id in lock.library_aliases.keys().chain(lock.input_aliases.keys()) {
        if !registry.contains_key(id) {
            findings.error(format!("alias metadata refers to unknown node {id}"));
        }
    }
    let library_vec = NodeKind::library();
    let library: BTreeSet<_> = library_vec.iter().copied().collect();
    if library.len() != library_vec.len() {
        findings.error("duplicate library entry");
    }
    for kind in &library {
        if !registered.contains(&node_id(*kind)) {
            findings.error(format!("unregistered library kind {kind:?}"));
        }
    }
    let rows = registry_rows(&lock, &registry, &library, &mut findings);
    let ghx = ghx_candidates(&lock, &mut findings);
    for id in ghx.values() {
        if !registry.contains_key(id) {
            findings.error(format!("GHX candidate refers to unknown node {id}"));
        }
    }
    let gh1 = curated_rows(
        array(&catalog, "components")?,
        "GH1",
        &registry,
        &mut findings,
    );
    let gh2 = curated_rows(
        array(&catalog["gh2"], "components")?,
        "GH2",
        &registry,
        &mut findings,
    );
    let gh2_report = gh2_review(&gh2, &official, &registry, &mut findings)?;
    let referenced: BTreeSet<_> = gh1
        .iter()
        .chain(&gh2)
        .filter_map(|row| row["nodes_id"].as_str())
        .chain(ghx.values().map(String::as_str))
        .chain(
            array(&official, "entries")?
                .iter()
                .filter_map(|row| row["nodes_node_id"].as_str()),
        )
        .collect();
    let no_reference: Vec<_> = registered
        .iter()
        .filter(|id| !referenced.contains(id.as_str()))
        .collect();
    let unmapped_gh1: Vec<_> = gh1
        .iter()
        .filter(|row| row["nodes_id"].is_null())
        .map(|row| json!({"name": row["name"], "category": row["category"], "status": row["status"]}))
        .collect();
    let unmapped_gh2: Vec<_> = gh2
        .iter()
        .filter(|row| row["nodes_id"].is_null())
        .map(|row| json!({"name": row["name"], "category": row["category"], "status": row["status"]}))
        .collect();

    Ok(json!({
        "schema_version": 1,
        "source_revision": revision,
        "source_revision_provenance": "caller supplied; not a clean-worktree assertion",
        "lock_source_revision": lock.source_revision,
        "catalog_baseline_commit": catalog["baseline_commit"],
        "counts": {
            "registered": registered.len(),
            "enum_declared": declared.len(),
            "library": library.len(),
            "legacy_hidden": lock.library_aliases.len(),
            "definition_only": 1,
            "locked": locked.len(),
            "ghx_candidate_guids": ghx.len(),
            "gh1_curated": gh1.len(),
            "gh1_curated_unmapped": unmapped_gh1.len(),
            "gh2_curated": gh2.len(),
            "gh2_curated_unmapped": unmapped_gh2.len(),
            "registered_without_catalog_or_ghx_reference": no_reference.len(),
        },
        "errors": findings.errors,
        "warnings": findings.warnings,
        "new_since_lock": registered.difference(&locked).collect::<Vec<_>>(),
        "missing_locked_ids": locked.difference(&registered).collect::<Vec<_>>(),
        "registered_without_catalog_or_ghx_reference": no_reference,
        "registry": rows,
        "ghx_candidates": ghx,
        "ghx_scope": "Public inspector candidate recognition only, not conversion or oracle evidence.",
        "gh1_curated": gh1,
        "gh1_unmapped": unmapped_gh1,
        "gh2_curated_unmapped": unmapped_gh2,
        "gh2_official_review": gh2_report,
        "verification": "NOT_INFERRED; registry and catalog evidence are not GH runtime equivalence",
    }))
}

fn revision_from_args(args: &[String]) -> Result<Option<&str>, String> {
    match args {
        [] => Ok(None),
        [flag, revision]
            if flag == "--source-revision"
                && matches!(revision.len(), 40 | 64)
                && revision.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            Ok(Some(revision))
        }
        _ => Err("Usage: component_registry_audit [--source-revision <full-git-sha>]".into()),
    }
}

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let report = build_report(revision_from_args(&args)?)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
    );
    if report["errors"].as_array().is_some_and(|e| e.is_empty()) {
        Ok(())
    } else {
        Err("component registry audit failed; inspect JSON errors".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_compiled_registry_contracts_and_reference_links() {
        let report = build_report(None).unwrap();
        assert_eq!(report["errors"], json!([]));
        assert_eq!(
            report["counts"]["registered"],
            report["counts"]["enum_declared"]
        );
        assert_eq!(report["missing_locked_ids"], json!([]));
        assert_eq!(
            report["verification"],
            "NOT_INFERRED; registry and catalog evidence are not GH runtime equivalence"
        );
        assert_eq!(report, build_report(None).unwrap());
    }

    #[test]
    fn rejects_invalid_numeric_metadata() {
        let mut input = InputSpec {
            key: "value",
            label: "Value",
            kind: DataType::Number,
            default: Some(1.),
            min: 0.,
            max: 2.,
            step: 1.,
            integer: true,
        };
        let mut findings = Findings::default();
        check_input(&input, "fixture", &mut findings);
        assert!(findings.errors.is_empty());
        input.default = Some(1.5);
        check_input(&input, "fixture", &mut findings);
        input.default = Some(f64::NAN);
        check_input(&input, "fixture", &mut findings);
        input.default = Some(1.);
        input.kind = DataType::Mesh;
        check_input(&input, "fixture", &mut findings);
        assert_eq!(findings.errors.len(), 3);
    }

    #[test]
    fn catalog_rejects_duplicate_and_unregistered_mappings() {
        let registry = BTreeMap::from([("add".to_owned(), NodeKind::Add)]);
        let first = json!({
            "name": "Addition",
            "category": "Maths",
            "version_family": "GH1",
            "nodes_id": "add",
            "status": "IMPLEMENTED",
            "component_guid": "a0d62394-a118-422d-abb3-6af115c75b25",
        });
        let mut invalid = first.clone();
        invalid["nodes_id"] = json!("not_registered");
        invalid["component_guid"] = json!("A0D62394-A118-422D-ABB3-6AF115C75B25");
        let rows = [first, invalid];
        let mut findings = Findings::default();
        curated_rows(&rows, "GH1", &registry, &mut findings);
        assert_eq!(findings.errors.len(), 3);
    }

    #[test]
    fn gh2_guid_and_public_id_are_distinct_formats() {
        assert!(guid("00000000-8471-4f10-bc34-1ae10041e8b4"));
        assert!(!guid("0000000084714f10bc341ae10041e8b4"));
        assert!(public_id("0000000084714f10bc341ae10041e8b4"));
        assert!(!public_id("00000000-8471-4f10-bc34-1ae10041e8b4"));
        assert!(!guid("00000000-8471-4f10-bc34-1ae10041e8bg"));
    }

    #[test]
    fn fixture_reports_hidden_alias_and_secondary_output_metadata() {
        let report = build_report(None).unwrap();
        let rows = report["registry"].as_array().unwrap();
        let alias = rows
            .iter()
            .find(|row| row["nodes_id"] == "implicit_schwarz_p")
            .unwrap();
        assert_eq!(alias["registration"], "legacy_hidden");
        assert_eq!(alias["library_replacement"], "tpms_lattice");
        let point = rows.iter().find(|row| row["nodes_id"] == "point").unwrap();
        assert_eq!(point["outputs"].as_array().unwrap().len(), 4);
        assert_eq!(
            report["ghx_candidates"]["a0d62394-a118-422d-abb3-6af115c75b25"],
            "add"
        );
        assert_eq!(
            report["ghx_candidates"]["d18db32b-7099-4eea-85c4-8ba675ee8ec3"],
            "add"
        );
    }
}
