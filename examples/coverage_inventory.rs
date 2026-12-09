//! Export the compiled registry without implying evaluator/GH verification.
//! cargo run --locked --example coverage_inventory -- --source-revision <git-sha>
//! Regenerate after integration: counts and defaults are never copied by hand.
use nodes::model::NodeKind;
use serde_json::{Value, json};

/// A deterministic change detector for metadata, not a security hash or a hash
/// of the evaluator's implementation. Git source_revision identifies the code.
fn fingerprint(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf29ce484222325u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    });
    format!("fnv1a64:{hash:016x}")
}

fn inventory(source_revision: Option<&str>) -> Value {
    let rows: Vec<Value> = NodeKind::all()
        .iter()
        .copied()
        .chain([NodeKind::Cluster])
        .map(|kind| {
            let spec = kind.spec();
            let inputs: Vec<Value> = spec
                .inputs
                .iter()
                .enumerate()
                .map(|(index, p)| {
                    json!({
                        "index": index,
                        "key": p.key,
                        "label": p.label,
                        "type": p.kind,
                        "default": p.default,
                        "required_connection": if matches!(kind, NodeKind::Cluster | NodeKind::Script) {
                            None
                        } else {
                            Some(p.default.is_none())
                        },
                        "requirement_status": if matches!(kind, NodeKind::Cluster | NodeKind::Script) {
                            "CUSTOM_EVALUATOR; inspect definition or script input policy"
                        } else {
                            "STANDARD_EVALUATOR"
                        },
                        "min": p.default.map(|_| p.min),
                        "max": p.default.map(|_| p.max),
                        "step": p.default.map(|_| p.step),
                        "integer": p.integer,
                        "access": nodes::node_access::for_input(kind, index).map(|a| a.label()),
                        "access_description": nodes::node_access::for_input(kind, index).map(|a| a.description()),
                        "access_status": "NODES_RUNTIME_CONTRACT"
                    })
                })
                .collect();
            let mut row = json!({
                "nodes_id": kind,
                "label": spec.label,
                "category": spec.category,
                "description": spec.description,
                "search_keywords": spec.keywords,
                "inputs": inputs,
                "output": spec.output,
                "outputs": [{
                    "index": 0,
                    "key": null,
                    "type": spec.output,
                    "connection_encoding": "source_node_id"
                }],
                "experimental_outputs": nodes::multi_port::declared_outputs(kind),
                "experimental_output_scope": "explicit endpoint prototype; not ordinary canvas or GH port order",
                "registration": if kind == NodeKind::Cluster { "definition_only" } else { "picker" },
                "branch_matching": if nodes::node_access::uses_ordinal_matching(kind) { "ordinal" } else { "legacy_paths_unless_explicit" },
                "item_matching_configurable": nodes::node_access::supports_item_matching(kind),
                "evaluation_status": "NOT_INFERRED",
                "compatibility": "NOT_INFERRED"
            });
            row["spec_fingerprint"] = json!(fingerprint(row.to_string().as_bytes()));
            row
        })
        .collect();
    json!({
        "schema_version": 3,
        "source_revision": source_revision,
        "source_revision_provenance": "caller_supplied; does not assert a clean worktree",
        "generator": "examples/coverage_inventory.rs",
        "fingerprint_scope": "compiled registration metadata only; not evaluator behavior or GH compatibility",
        "picker_count": NodeKind::all().len(),
        "registered_count": rows.len(),
        "verified_count": null,
        "verification_note": "Registry enumeration cannot establish any verified-node count.",
        "nodes": rows
    })
}

fn revision_from_args(args: &[String]) -> Result<Option<&str>, String> {
    if args.is_empty() {
        return Ok(None);
    }
    if args.len() == 2 && args[0] == "--source-revision" {
        let revision = &args[1];
        if matches!(revision.len(), 40 | 64)
            && revision.as_bytes().iter().all(u8::is_ascii_hexdigit)
        {
            return Ok(Some(revision));
        }
        return Err("--source-revision requires a full 40- or 64-digit hexadecimal Git SHA".into());
    }
    Err("Usage: coverage_inventory [--source-revision <full-git-sha>]".into())
}

fn validate_port_contract(registry: &Value, contract: &Value) -> Result<(), String> {
    let nodes = registry["nodes"].as_array().ok_or("missing registry")?;
    let rows = contract["rows"].as_array().ok_or("missing reviewed rows")?;
    let mut identities = std::collections::BTreeSet::new();
    for row in rows {
        let name = row["name"].as_str().ok_or("missing component name")?;
        let category = row["category"].as_str().ok_or("missing category")?;
        if !identities.insert((category, name)) {
            return Err(format!("duplicate GH1 candidate: {category}/{name}"));
        }
        if row["external_reference_status"] != "PUBLIC_SPEC_ONLY"
            || row["ordinary_gui_status"] != "NOT_VERIFIED"
            || row["fixture_status"] != "NOT_RUN"
        {
            return Err(format!("unsubstantiated evidence claim: {name}"));
        }
        for direction in ["inputs", "outputs"] {
            if row[direction].is_null() {
                continue;
            }
            let ports = row[direction].as_array().ok_or("invalid port array")?;
            for (index, port) in ports.iter().enumerate() {
                if port["index"] != index || port["gh_type"].as_str().is_none() {
                    return Err(format!(
                        "wrong port order or type: {name}/{direction}/{index}"
                    ));
                }
                if direction != "outputs" {
                    continue;
                }
                let route = port["route"].as_str().ok_or("missing output route")?;
                if matches!(route, "legacy_primary" | "experimental_endpoint") {
                    let id = port["nodes_id"].as_str().ok_or("missing NODES ID")?;
                    let node = nodes
                        .iter()
                        .find(|node| node["nodes_id"] == id)
                        .ok_or_else(|| format!("missing mapped registration: {id}"))?;
                    let expected_type = port["nodes_type"].as_str().ok_or("missing NODES type")?;
                    if route == "legacy_primary" {
                        if port["port_id"] != 0 || node["output"] != expected_type {
                            return Err(format!("legacy primary changed: {name}/{index}"));
                        }
                    } else {
                        let declared = node["experimental_outputs"]
                            .as_array()
                            .ok_or("missing experimental declaration")?;
                        let id = port["port_id"]
                            .as_u64()
                            .ok_or("missing prototype port ID")?;
                        if !declared
                            .iter()
                            .any(|p| p["id"] == id && p["kind"] == expected_type)
                        {
                            return Err(format!("experimental endpoint changed: {name}/{index}"));
                        }
                        // This focused overlay currently declares only Dispatch A/B.
                        // Compare actual prototype label as well as stable ID/type.
                        let nick = port["nickname"].as_str().ok_or("missing prototype label")?;
                        if !declared.iter().any(|p| p["id"] == id && p["label"] == nick) {
                            return Err(format!(
                                "experimental endpoint order/name changed: {name}/{index}"
                            ));
                        }
                    }
                } else if !matches!(route, "node_local" | "draft_only" | "blocked" | "missing")
                    || !port["port_id"].is_null()
                    || !port["nodes_id"].is_null()
                {
                    return Err(format!(
                        "non-native output claims a registered route: {name}/{index}"
                    ));
                }
            }
        }
    }
    Ok(())
}

fn standard_port_report(registry: Value) -> Result<Value, String> {
    use std::collections::BTreeMap;
    let curated: Value =
        serde_json::from_str(include_str!("../docs/compatibility/gh_catalog.json"))
            .map_err(|e| e.to_string())?;
    let official: Value = serde_json::from_str(include_str!(
        "../docs/compatibility/gh2_official_inventory.json"
    ))
    .map_err(|e| e.to_string())?;
    let reviewed: Value = serde_json::from_str(include_str!(
        "../docs/compatibility/gh1_port_contracts_1411.json"
    ))
    .map_err(|e| e.to_string())?;
    validate_port_contract(&registry, &reviewed)?;

    // Match exact category and name only within GH1, never GH2.
    let mut gh1 = BTreeMap::new();
    for row in curated["components"]
        .as_array()
        .ok_or("missing GH1 candidates")?
    {
        let key = (
            row["category"].as_str().ok_or("missing GH1 category")?,
            row["name"].as_str().ok_or("missing GH1 name")?,
        );
        if gh1
            .insert(
                key,
                json!({"curated_baseline": row, "reviewed_ports": null}),
            )
            .is_some()
        {
            return Err("duplicate GH1 curated candidate".into());
        }
    }
    for row in reviewed["rows"].as_array().ok_or("missing GH1 port rows")? {
        let key = (
            row["category"].as_str().ok_or("missing GH1 category")?,
            row["name"].as_str().ok_or("missing GH1 name")?,
        );
        gh1.entry(key)
            .and_modify(|entry| entry["reviewed_ports"] = row.clone())
            .or_insert_with(|| json!({"curated_baseline": null, "reviewed_ports": row}));
    }
    let gh1_rows: Vec<_> = gh1.into_values().collect();

    // GH2 joins only by exact public identifier, not by a similar GH1 name.
    let mut gh2_by_id = BTreeMap::new();
    let mut gh2_without_id = Vec::new();
    for row in curated["gh2"]["components"]
        .as_array()
        .ok_or("missing GH2 candidates")?
    {
        if let Some(guid) = row["component_guid"].as_str() {
            let id = guid.replace('-', "").to_ascii_lowercase();
            if gh2_by_id.insert(id, row).is_some() {
                return Err("duplicate GH2 curated public ID".into());
            }
        } else {
            gh2_without_id.push(row);
        }
    }
    let entries = official["entries"]
        .as_array()
        .ok_or("missing GH2 official entries")?;
    if official["inventory_count"] != entries.len() {
        return Err("GH2 official inventory count mismatch".into());
    }
    let mut official_ids = std::collections::BTreeSet::new();
    let mut gh2 = Vec::with_capacity(entries.len());
    for entry in entries {
        let id = entry["public_id"].as_str().ok_or("missing GH2 public ID")?;
        if !official_ids.insert(id) {
            return Err("duplicate GH2 official public ID".into());
        }
        let candidate = gh2_by_id.remove(id);
        gh2.push(json!({
            "official_entry": entry,
            "curated_baseline": candidate,
            "external_reference_status": "NOT_RUN",
            "ordinary_gui_status": "NOT_VERIFIED",
            "implementation_status": "NOT_INFERRED"
        }));
    }
    gh2_without_id.extend(gh2_by_id.into_values());
    Ok(json!({
        "schema_version": 1,
        "source_revision": registry["source_revision"],
        "source_revision_provenance": registry["source_revision_provenance"],
        "scope": "Compiled NODES registry plus separate public GH1 and GH2 evidence; no equivalence or all-GH1 coverage claim.",
        "geometry_scope": "audit_only",
        "gh1": {
            "scope": curated["scope"],
            "curated_baseline_commit": curated["baseline_commit"],
            "reviewed_port_baseline": reviewed["baseline_commit"],
            "candidate_count": gh1_rows.len(),
            "complete_inventory": false,
            "rows": gh1_rows
        },
        "gh2": {
            "source": official["source"],
            "published_index_count": entries.len(),
            "complete_port_metadata": false,
            "rows": gh2,
            "unmatched_curated_candidates": gh2_without_id
        },
        "nodes_registry": registry,
        "verified_count": null
    }))
}

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let report_mode = args.first().is_some_and(|arg| arg == "--standard-ports");
    let revision = revision_from_args(if report_mode { &args[1..] } else { &args })?;
    if report_mode && revision.is_none() {
        return Err("--standard-ports requires --source-revision <full-git-sha>".into());
    }
    let registry = inventory(revision);
    let report = if report_mode {
        standard_port_report(registry)?
    } else {
        registry
    };
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn generated_inventory_has_unique_ids_and_no_implicit_verification() {
        let report = inventory(None);
        assert_eq!(report["picker_count"], NodeKind::all().len());
        assert_eq!(report["registered_count"], NodeKind::all().len() + 1);
        assert!(report["verified_count"].is_null());
        assert!(report["source_revision"].is_null());
        let mut ids = BTreeSet::new();
        for row in report["nodes"].as_array().unwrap() {
            assert!(ids.insert(row["nodes_id"].as_str().unwrap()));
            assert_eq!(row["compatibility"], "NOT_INFERRED");
            assert_eq!(row["evaluation_status"], "NOT_INFERRED");
            let ports = row["experimental_outputs"].as_array().unwrap();
            assert_eq!(ports[0]["id"], 0);
            assert_eq!(ports[0]["kind"], row["output"]);
            let mut port_ids = BTreeSet::new();
            for port in ports {
                assert!(port_ids.insert(port["id"].as_u64().unwrap()));
            }
            assert!(!row["description"].as_str().unwrap().is_empty());
            assert!(
                row["spec_fingerprint"]
                    .as_str()
                    .unwrap()
                    .starts_with("fnv1a64:")
            );
        }
    }

    #[test]
    fn registration_signature_is_stable_and_records_numeric_defaults() {
        assert_eq!(inventory(None), inventory(None));
        let report = inventory(None);
        let add = report["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["nodes_id"] == "add")
            .unwrap();
        let specs = NodeKind::Add.spec().inputs;
        for (port, spec) in add["inputs"].as_array().unwrap().iter().zip(specs) {
            assert_eq!(port["key"], spec.key);
            assert_eq!(port["default"], json!(spec.default));
            assert_eq!(port["access"], "Item");
        }
        assert_ne!(fingerprint(b"default=1"), fingerprint(b"default=2"));
    }

    #[test]
    fn revision_is_explicit_and_invalid_arguments_are_rejected() {
        assert_eq!(revision_from_args(&[]).unwrap(), None);
        let sha = "0123456789abcdef0123456789abcdef01234567";
        let args = vec!["--source-revision".into(), sha.into()];
        assert_eq!(revision_from_args(&args).unwrap(), Some(sha));
        assert_eq!(inventory(Some(sha))["source_revision"], sha);
        assert!(revision_from_args(&["--source-revision".into(), "main".into()]).is_err());
        assert!(revision_from_args(&["--unknown".into()]).is_err());
    }

    #[test]
    fn reviewed_port_report_rejects_type_order_and_missing_endpoint_claims() {
        let registry = inventory(None);
        let reviewed: Value = serde_json::from_str(include_str!(
            "../docs/compatibility/gh1_port_contracts_1411.json"
        ))
        .unwrap();
        validate_port_contract(&registry, &reviewed).unwrap();
        let mut wrong_type = reviewed.clone();
        wrong_type["rows"][0]["outputs"][0]["nodes_type"] = json!("Number");
        assert!(validate_port_contract(&registry, &wrong_type).is_err());
        let mut wrong_order = reviewed.clone();
        wrong_order["rows"][0]["outputs"][0]["index"] = json!(1);
        assert!(validate_port_contract(&registry, &wrong_order).is_err());
        let mut missing_endpoint = reviewed.clone();
        missing_endpoint["rows"][0]["outputs"][0]["port_id"] = json!(9999);
        assert!(validate_port_contract(&registry, &missing_endpoint).is_err());
        let mut false_claim = reviewed;
        false_claim["rows"][0]["fixture_status"] = json!("PASS");
        assert!(validate_port_contract(&registry, &false_claim).is_err());
        let report = standard_port_report(registry).unwrap();
        assert_eq!(report["gh1"]["complete_inventory"], false);
        assert_eq!(report["gh2"]["complete_port_metadata"], false);
        assert_eq!(report["gh2"]["published_index_count"], 1419);
        assert_eq!(report["gh2"]["rows"].as_array().unwrap().len(), 1419);
        assert!(report["verified_count"].is_null());
    }

    #[test]
    fn custom_input_requirements_are_not_guessed_from_missing_defaults() {
        let report = inventory(None);
        for row in report["nodes"].as_array().unwrap() {
            if row["nodes_id"] == "script" || row["nodes_id"] == "cluster" {
                for input in row["inputs"].as_array().unwrap() {
                    assert!(input["required_connection"].is_null());
                    assert!(
                        input["requirement_status"]
                            .as_str()
                            .unwrap()
                            .starts_with("CUSTOM_EVALUATOR")
                    );
                }
            }
        }
    }
}
