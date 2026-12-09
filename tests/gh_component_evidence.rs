//! Component-level evidence, not a registry or whole-product parity assertion.
use nodes::engine::Evaluator;
use nodes::model::{Curve, Graph, Mesh, NodeKind, Tree, Value};
use nodes::multi_port::{PortEvaluator, PortProject, PortRef};
use nodes::persistence::Project;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

type R<T> = Result<T, String>;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Branch {
    path: Vec<u32>,
    items: Vec<Json>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Node {
    kind: String,
    #[serde(default)]
    params: BTreeMap<String, f64>,
    #[serde(default)]
    baked: Option<Vec<Branch>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Input {
    port: String,
    source: Node,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FixtureGraph {
    target: Node,
    inputs: Vec<Input>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Evidence {
    PublicSpec {
        url: String,
        note: String,
    },
    NodesPolicy {
        note: String,
    },
    GrasshopperRun {
        build: String,
        component_guid: String,
        capture: String,
    },
    Pending {
        reason: String,
    },
}

impl Evidence {
    fn label(&self) -> &'static str {
        match self {
            Self::PublicSpec { .. } => "public_spec",
            Self::NodesPolicy { .. } => "nodes_policy",
            Self::GrasshopperRun { .. } => "grasshopper_run",
            Self::Pending { .. } => "pending",
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Expected {
    ExactTree {
        branches: Vec<Branch>,
        abs_tol: f64,
        rel_tol: f64,
    },
    OrderedItems {
        items: Vec<Json>,
        abs_tol: f64,
        rel_tol: f64,
    },
    Error {
        contains: Option<String>,
    },
    Unobserved {
        reason: String,
    },
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Output {
    name: String,
    port: Option<u32>,
    expected: Expected,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    family: String,
    category: String,
    component: String,
    evidence: Evidence,
    graph: Option<FixtureGraph>,
    outputs: Vec<Output>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Suite {
    schema_version: u32,
    cases: Vec<Case>,
}

fn require(ok: bool, message: &str) -> R<()> {
    if ok { Ok(()) } else { Err(message.into()) }
}

fn nonempty(s: &str) -> bool {
    !s.trim().is_empty()
}

fn validate_branches(branches: &[Branch]) -> R<()> {
    require(
        branches.iter().all(|b| !b.path.is_empty())
            && branches.windows(2).all(|w| w[0].path < w[1].path),
        "paths must be nonempty, unique and lexicographically ordered",
    )
}

fn finite_number(value: &Json) -> R<f64> {
    value
        .as_f64()
        .filter(|v| v.is_finite())
        .ok_or_else(|| "expected finite number".into())
}

fn point(value: &Json) -> R<[f64; 3]> {
    let xyz = value.as_array().ok_or("expected xyz array")?;
    require(xyz.len() == 3, "expected exactly three coordinates")?;
    Ok([
        finite_number(&xyz[0])?,
        finite_number(&xyz[1])?,
        finite_number(&xyz[2])?,
    ])
}

fn points(value: &Json) -> R<Vec<[f64; 3]>> {
    value
        .as_array()
        .ok_or_else(|| "expected point array".to_owned())?
        .iter()
        .map(point)
        .collect()
}

fn input_value(value: &Json) -> R<Value> {
    if value.is_number() {
        return Ok(Value::Number(finite_number(value)?));
    }
    if value.is_array() {
        return Ok(Value::Point(point(value)?));
    }
    if let Some(polyline) = value.get("polyline") {
        return Ok(Value::Curve(Arc::new(Curve {
            points: points(polyline)?,
            closed: value["closed"].as_bool().ok_or("missing closed flag")?,
            geometry: None,
        })));
    }
    if let Some(mesh) = value.get("mesh") {
        let triangles = serde_json::from_value(mesh["triangles"].clone())
            .map_err(|e| format!("invalid triangle indices: {e}"))?;
        return Ok(Value::Mesh(Arc::new(Mesh {
            vertices: points(&mesh["vertices"])?,
            triangles,
        })));
    }
    Err("unsupported input value".into())
}

fn to_tree(branches: &[Branch]) -> R<Tree> {
    validate_branches(branches)?;
    let mut tree = Tree::default();
    for branch in branches {
        let items = branch
            .items
            .iter()
            .map(input_value)
            .collect::<R<Vec<_>>>()?;
        tree.branches.insert(branch.path.clone(), items);
    }
    Ok(tree)
}

fn add_node(graph: &mut Graph, fixture: &Node) -> R<u64> {
    let kind: NodeKind = serde_json::from_value(json!(fixture.kind))
        .map_err(|e| format!("unknown node kind {}: {e}", fixture.kind))?;
    let id = graph.add(kind, [0., 0.])?;
    for (key, value) in &fixture.params {
        if !kind
            .spec()
            .inputs
            .iter()
            .any(|input| input.key == key.as_str())
        {
            return Err(format!("{}: unknown numeric port {key}", fixture.kind));
        }
        graph
            .node_mut(id)
            .ok_or("new node missing")?
            .params
            .insert(key.clone(), *value);
    }
    if let Some(branches) = &fixture.baked {
        graph.bake_node(id, &to_tree(branches)?)?;
    }
    Ok(id)
}

fn validate_values(values: &[Json], abs: f64, rel: f64) -> R<()> {
    require(
        abs.is_finite()
            && rel.is_finite()
            && (0.0..=0.001).contains(&abs)
            && (0.0..=0.001).contains(&rel),
        "invalid numeric tolerance",
    )?;
    for value in values {
        if value.is_number() {
            finite_number(value)?;
        } else {
            point(value)?;
        }
    }
    Ok(())
}

fn validate_capture(case: &Case, build: &str, guid: &str, capture: &str) -> R<()> {
    require(nonempty(build), "missing exact Grasshopper build")?;
    let guid_parts: Vec<_> = guid.split('-').collect();
    require(
        guid_parts.len() == 5
            && guid_parts.iter().zip([8, 4, 4, 4, 12]).all(|(part, len)| {
                part.len() == len && part.bytes().all(|b| b.is_ascii_hexdigit())
            }),
        "missing or invalid component GUID",
    )?;
    let path = Path::new(capture);
    require(
        path.starts_with("tests/fixtures/gh_component_evidence/captures")
            && path.extension().is_some_and(|ext| ext == "json")
            && path
                .components()
                .all(|part| matches!(part, Component::Normal(_))),
        "capture must be a repository-relative JSON inside the captures directory",
    )?;
    let raw = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path))
        .map_err(|e| format!("capture unavailable: {e}"))?;
    let reference: Json = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    require(
        reference["schema_version"] == 1
            && reference["family"] == case.family
            && reference["build"] == build
            && reference["component_guid"] == guid
            && reference["case_id"] == case.id,
        "capture identity does not match case",
    )?;
    for field in ["captured_utc", "capture_method", "input_mapping"] {
        require(
            reference[field].as_str().is_some_and(nonempty),
            "capture provenance field missing",
        )?;
    }
    require(
        reference["settings"].is_object() && reference["gh_inputs"].is_object(),
        "capture needs GH input data and document settings",
    )?;
    require(
        reference["nodes_graph"] == json!(case.graph)
            && reference["observed_outputs"] == json!(case.outputs),
        "capture inputs or observed outputs do not match fixture",
    )?;
    Ok(())
}

fn validate_case(case: &Case) -> R<()> {
    require(
        [case.id.as_str(), &case.category, &case.component]
            .iter()
            .all(|s| nonempty(s))
            && matches!(case.family.as_str(), "GH1" | "GH2"),
        "invalid case identity",
    )?;
    match &case.evidence {
        Evidence::Pending { reason } => {
            return require(
                nonempty(reason) && case.graph.is_none() && case.outputs.is_empty(),
                "pending case must have a reason and no invented graph or expectation",
            );
        }
        Evidence::PublicSpec { url, note } => {
            require(
                url.starts_with("https://") && nonempty(note),
                "spec case needs a source and reasoning/limitations",
            )?;
        }
        Evidence::NodesPolicy { note } => require(nonempty(note), "missing NODES policy")?,
        Evidence::GrasshopperRun {
            build,
            component_guid,
            capture,
        } => validate_capture(case, build, component_guid, capture)?,
    }
    let graph = case.graph.as_ref().ok_or("executable case needs graph")?;
    require(graph.target.baked.is_none(), "target may not be baked")?;
    let mut inputs = BTreeSet::new();
    for input in &graph.inputs {
        require(
            nonempty(&input.port) && inputs.insert(&input.port),
            "duplicate or empty input port",
        )?;
    }
    let mut names = BTreeSet::new();
    let mut ports = BTreeSet::new();
    for out in &case.outputs {
        require(
            nonempty(&out.name) && names.insert(&out.name),
            "duplicate or empty output name",
        )?;
        match &out.expected {
            Expected::Unobserved { reason } => {
                require(
                    out.port.is_none()
                        && nonempty(reason)
                        && !matches!(&case.evidence, Evidence::GrasshopperRun { .. }),
                    "unobserved outputs must have a reason and cannot be real-run evidence",
                )?;
                continue;
            }
            Expected::ExactTree {
                branches,
                abs_tol,
                rel_tol,
            } => {
                validate_branches(branches)?;
                validate_values(&[], *abs_tol, *rel_tol)?;
                for branch in branches {
                    validate_values(&branch.items, *abs_tol, *rel_tol)?;
                }
            }
            Expected::OrderedItems {
                items,
                abs_tol,
                rel_tol,
            } => {
                require(
                    !matches!(&case.evidence, Evidence::GrasshopperRun { .. }),
                    "real-run evidence must preserve tree paths",
                )?;
                validate_values(items, *abs_tol, *rel_tol)?;
            }
            Expected::Error { contains } => {
                require(
                    contains.as_deref().is_none_or(nonempty)
                        && (contains.is_none()
                            || matches!(&case.evidence, Evidence::NodesPolicy { .. })),
                    "only NODES policy may require a localized error substring",
                )?;
            }
        }
        require(
            out.port.is_some_and(|port| ports.insert(port)),
            "observed outputs require unique mapped port IDs",
        )?;
    }
    require(!ports.is_empty(), "no observable outputs")
}

fn value_json(value: &Value) -> Json {
    match value {
        Value::Number(n) => json!(n),
        Value::Point(p) => json!(p),
        other => json!({"unsupported_type": format!("{:?}", other.kind())}),
    }
}

fn observe(value: &Result<Tree, String>) -> Json {
    match value {
        Ok(tree) => {
            let branches: Vec<_> = tree
                .branches
                .iter()
                .map(|(path, items)| {
                    let items: Vec<_> = items.iter().map(value_json).collect();
                    json!({"path": path, "items": items})
                })
                .collect();
            json!({"kind": "tree", "branches": branches})
        }
        Err(message) => json!({"kind": "error", "message": message}),
    }
}

fn same_item(actual: &Json, expected: &Json, abs: f64, rel: f64) -> bool {
    if let (Some(a), Some(e)) = (actual.as_f64(), expected.as_f64()) {
        return a.is_finite() && e.is_finite() && (a - e).abs() <= abs + rel * e.abs();
    }
    match (actual.as_array(), expected.as_array()) {
        (Some(a), Some(e)) => {
            a.len() == 3
                && e.len() == 3
                && a.iter()
                    .zip(e)
                    .all(|(a, e)| a.is_number() && e.is_number() && same_item(a, e, abs, rel))
        }
        _ => false,
    }
}

fn same_items(actual: &[Json], expected: &[Json], abs: f64, rel: f64) -> bool {
    actual.len() == expected.len()
        && actual
            .iter()
            .zip(expected)
            .all(|(a, e)| same_item(a, e, abs, rel))
}

fn matches_output(actual: &Json, expected: &Expected) -> bool {
    if let Expected::Error { contains } = expected {
        return actual["kind"] == "error"
            && actual["message"].as_str().is_some_and(|s| {
                contains
                    .as_ref()
                    .is_none_or(|text| s.contains(text.as_str()))
            });
    }
    if actual["kind"] != "tree" {
        return false;
    }
    let Some(branches) = actual["branches"].as_array() else {
        return false;
    };
    match expected {
        Expected::ExactTree {
            branches: expected,
            abs_tol,
            rel_tol,
        } => {
            branches.len() == expected.len()
                && branches.iter().zip(expected).all(|(a, e)| {
                    a["path"] == json!(e.path)
                        && a["items"]
                            .as_array()
                            .is_some_and(|items| same_items(items, &e.items, *abs_tol, *rel_tol))
                })
        }
        Expected::OrderedItems {
            items,
            abs_tol,
            rel_tol,
        } => {
            let flat: Option<Vec<_>> = branches
                .iter()
                .map(|branch| branch["items"].as_array())
                .collect();
            flat.is_some_and(|flat| {
                let flat: Vec<_> = flat.into_iter().flatten().cloned().collect();
                same_items(&flat, items, *abs_tol, *rel_tol)
            })
        }
        _ => false,
    }
}

fn evaluate_case(case: &Case) -> R<Vec<Json>> {
    let fixture = case.graph.as_ref().ok_or("missing fixture graph")?;
    let mut graph = Graph::default();
    let target = add_node(&mut graph, &fixture.target)?;
    let mut sources = Vec::new();
    for input in &fixture.inputs {
        let source = add_node(&mut graph, &input.source)?;
        graph.connect(source, target, &input.port)?;
        sources.push(source);
    }
    graph.validate()?;
    let requested: Vec<_> = case
        .outputs
        .iter()
        .filter_map(|out| out.port.map(|port| PortRef { node: target, port }))
        .collect();
    let mut observed = BTreeMap::new();
    if requested.iter().all(|port| port.port == 0) {
        let result = Evaluator::default().evaluate(&graph, &|| false);
        require(!result.cancelled, "evaluation cancelled")?;
        for source in sources {
            require(
                result.outputs.get(&source).is_some_and(Result::is_ok),
                "upstream source failed or did not run",
            )?;
        }
        for port in requested {
            let value = result.outputs.get(&port.node).ok_or("output missing")?;
            observed.insert(port.port, observe(value));
        }
    } else {
        let doc = PortProject::from_legacy(Project::new(case.id.as_str(), graph))?;
        let result = PortEvaluator::default().evaluate(&doc, &requested, &|| false)?;
        require(!result.cancelled, "port evaluation cancelled")?;
        for source in sources {
            require(
                result
                    .outputs
                    .get(&PortRef::primary(source))
                    .is_some_and(Result::is_ok),
                "upstream source failed or did not run",
            )?;
        }
        for port in requested {
            let value = result.outputs.get(&port).ok_or("named output missing")?;
            observed.insert(port.port, observe(value));
        }
    }
    case.outputs
        .iter()
        .map(|out| {
            let Some(port) = out.port else {
                return Ok(json!({
                    "name": out.name, "status": "unobserved", "expected": out.expected
                }));
            };
            let actual = observed.get(&port).ok_or("mapped port missing")?;
            let status = if matches_output(actual, &out.expected) {
                "match"
            } else {
                "mismatch"
            };
            Ok(json!({
                "name": out.name, "port": port, "status": status,
                "expected": out.expected, "actual": actual
            }))
        })
        .collect()
}

fn run_case(case: &Case) -> Json {
    let result = if matches!(&case.evidence, Evidence::Pending { .. }) {
        json!({"status": "pending"})
    } else {
        match evaluate_case(case) {
            Ok(outputs) => {
                let status = if outputs.iter().any(|out| out["status"] == "mismatch") {
                    "mismatch"
                } else {
                    "match"
                };
                json!({"status": status, "outputs": outputs})
            }
            Err(error) => json!({"status": "runner_error", "error": error}),
        }
    };
    json!({
        "id": case.id, "family": case.family, "category": case.category,
        "component": case.component, "evidence": case.evidence.label(),
        "provenance": case.evidence, "graph": case.graph,
        "result": result
    })
}

fn rate(matches: usize, compared: usize) -> Option<f64> {
    if compared == 0 {
        None
    } else {
        Some(100.0 * matches as f64 / compared as f64)
    }
}

fn category_report(rows: &[Json], catalog: &Json) -> Vec<Json> {
    let mut candidates = BTreeMap::<(String, String), BTreeSet<String>>::new();
    for row in catalog["components"]
        .as_array()
        .unwrap()
        .iter()
        .chain(catalog["gh2"]["components"].as_array().unwrap())
    {
        let family = row["version_family"].as_str().unwrap().to_owned();
        let category = row["category"].as_str().unwrap().to_owned();
        candidates
            .entry((family, category))
            .or_default()
            .insert(row["name"].as_str().unwrap().to_owned());
    }
    for row in rows {
        candidates
            .entry((
                row["family"].as_str().unwrap().to_owned(),
                row["category"].as_str().unwrap().to_owned(),
            ))
            .or_default();
    }
    candidates
        .into_iter()
        .map(|((family, category), names)| {
            let cases: Vec<_> = rows
                .iter()
                .filter(|row| row["family"] == family && row["category"] == category)
                .collect();
            let count = |evidence: &str, status: &str| {
                cases
                    .iter()
                    .filter(|row| {
                        row["evidence"] == evidence && row["result"]["status"] == status
                    })
                    .count()
            };
            let spec_match = count("public_spec", "match");
            let spec_mismatch = count("public_spec", "mismatch");
            let reference_match = count("grasshopper_run", "match");
            let reference_mismatch = count("grasshopper_run", "mismatch");
            let builds: BTreeSet<_> = cases
                .iter()
                .filter(|row| row["evidence"] == "grasshopper_run")
                .filter_map(|row| row["provenance"]["build"].as_str())
                .collect();
            let by_build: Vec<_> = builds
                .iter()
                .map(|build| {
                    let count_status = |status: &str| {
                        cases
                            .iter()
                            .filter(|row| {
                                row["evidence"] == "grasshopper_run"
                                    && row["provenance"]["build"] == *build
                                    && row["result"]["status"] == status
                            })
                            .count()
                    };
                    let pass = count_status("match");
                    let fail = count_status("mismatch");
                    json!({
                        "build": build, "match": pass, "mismatch": fail,
                        "runner_error": count_status("runner_error"),
                        "case_match_percent": rate(pass, pass + fail)
                    })
                })
                .collect();
            let compared_names: BTreeSet<_> = cases
                .iter()
                .filter(|row| {
                    matches!(
                        row["evidence"].as_str(),
                        Some("public_spec" | "grasshopper_run")
                    ) && matches!(
                        row["result"]["status"].as_str(),
                        Some("match" | "mismatch")
                    )
                })
                .filter_map(|row| row["component"].as_str())
                .filter(|name| names.contains(*name))
                .collect();
            let reference_names: BTreeSet<_> = cases
                .iter()
                .filter(|row| {
                    row["evidence"] == "grasshopper_run" && row["result"]["status"] == "match"
                })
                .filter_map(|row| row["component"].as_str())
                .filter(|name| names.contains(*name))
                .collect();
            json!({
                "family": family, "category": category,
                "catalog_candidates": names.len(),
                "catalog_candidates_without_comparison": names.len() - compared_names.len(),
                "catalog_candidates_with_any_matching_reference_case": reference_names.len(),
                "cases": cases.len(),
                "public_spec": {
                    "match": spec_match, "mismatch": spec_mismatch,
                    "case_match_percent": rate(spec_match, spec_match + spec_mismatch)
                },
                "grasshopper_run": {
                    "match": reference_match, "mismatch": reference_mismatch,
                    "case_match_percent": if by_build.len() == 1 {
                        rate(reference_match, reference_match + reference_mismatch)
                    } else {
                        None
                    },
                    "by_build": by_build
                },
                "nodes_policy": {
                    "match": count("nodes_policy", "match"),
                    "mismatch": count("nodes_policy", "mismatch")
                },
                "pending": cases.iter().filter(|r| r["result"]["status"] == "pending").count(),
                "runner_error": cases.iter().filter(|r| r["result"]["status"] == "runner_error").count()
            })
        })
        .collect()
}

fn report_percent(value: &Json) -> String {
    let matched = value["match"].as_u64().unwrap_or(0);
    let compared = matched + value["mismatch"].as_u64().unwrap_or(0);
    value["case_match_percent"].as_f64().map_or_else(
        || format!("{matched}/{compared} (N/A)"),
        |n| format!("{matched}/{compared} ({n:.1}%)"),
    )
}

fn write_summary(report: &Json) -> std::io::Result<()> {
    let Some(path) = std::env::var_os("GITHUB_STEP_SUMMARY") else {
        return Ok(());
    };
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(file, "## GH component evidence (case-level only)")?;
    writeln!(
        file,
        "Source: {}. N/A means no comparable reference cases. Spec matches are not GH runs.",
        report["reported_source_sha"].as_str().unwrap_or("unknown")
    )?;
    writeln!(
        file,
        "\n| Family | Category | Catalog candidates | Cases | Spec match | GH-run match | Pending | Runner errors |"
    )?;
    writeln!(file, "|---|---|---:|---:|---:|---:|---:|---:|")?;
    for row in report["categories"].as_array().unwrap() {
        writeln!(
            file,
            "| {} | {} | {} | {} | {} | {} | {} | {} |",
            row["family"].as_str().unwrap(),
            row["category"].as_str().unwrap(),
            row["catalog_candidates"],
            row["cases"],
            report_percent(&row["public_spec"]),
            report_percent(&row["grasshopper_run"]),
            row["pending"],
            row["runner_error"]
        )?;
    }
    Ok(())
}

#[test]
fn gh_component_evidence_report() {
    let suite: Suite =
        serde_json::from_str(include_str!("fixtures/gh_component_evidence/cases.json")).unwrap();
    assert_eq!(suite.schema_version, 1);
    assert!(!suite.cases.is_empty());
    let mut ids = BTreeSet::new();
    for case in &suite.cases {
        assert!(ids.insert(&case.id), "duplicate case {}", case.id);
        validate_case(case).unwrap_or_else(|error| panic!("{}: {error}", case.id));
    }
    let rows: Vec<_> = suite.cases.iter().map(run_case).collect();
    let catalog: Json =
        serde_json::from_str(include_str!("../docs/compatibility/gh_catalog.json")).unwrap();
    let categories = category_report(&rows, &catalog);
    let report = json!({
        "schema_version": 1,
        "reported_source_sha": std::env::var("NODES_GH_COMPAT_SOURCE_SHA")
            .or_else(|_| std::env::var("GITHUB_SHA")).ok(),
        "scope": "curated cases; not a complete GH catalog, not whole-component verification",
        "catalog_baseline": catalog["baseline_commit"],
        "categories": categories,
        "cases": rows
    });
    let path = std::env::var_os("NODES_GH_COMPAT_REPORT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/gh-component-evidence.json"),
        PathBuf::from,
    );
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    write_summary(&report).unwrap();
    println!("GH component evidence: {}", path.display());
    println!(
        "{}",
        serde_json::to_string_pretty(&report["categories"]).unwrap()
    );
    let strict = std::env::var("NODES_GH_COMPAT_STRICT").ok().as_deref() == Some("1");
    let problems: Vec<_> = rows
        .iter()
        .filter(|row| {
            let status = &row["result"]["status"];
            status == "runner_error"
                || (status == "mismatch"
                    && (strict
                        || row["evidence"] == "grasshopper_run"
                        || row["evidence"] == "nodes_policy"))
        })
        .map(|row| &row["id"])
        .collect();
    assert!(
        problems.is_empty(),
        "see report; failing cases: {problems:?}"
    );
}

#[test]
fn comparator_preserves_type_order_path_empty_and_error_distinctions() {
    let expected = Expected::ExactTree {
        branches: vec![
            Branch {
                path: vec![2],
                items: vec![json!(1), json!(2)],
            },
            Branch {
                path: vec![9],
                items: vec![],
            },
        ],
        abs_tol: 0.,
        rel_tol: 0.,
    };
    let correct = json!({"kind":"tree","branches":[
        {"path":[2],"items":[1,2]},{"path":[9],"items":[]}
    ]});
    assert!(matches_output(&correct, &expected));
    for wrong in [
        json!({"kind":"tree","branches":[{"path":[2],"items":[2,1]},{"path":[9],"items":[]}]}),
        json!({"kind":"tree","branches":[{"path":[2],"items":[1,2]}]}),
        json!({"kind":"tree","branches":[{"path":[3],"items":[1,2]},{"path":[9],"items":[]}]}),
        json!({"kind":"tree","branches":[{"path":[2],"items":["1",2]},{"path":[9],"items":[]}]}),
        json!({"kind":"error","message":"failure"}),
    ] {
        assert!(!matches_output(&wrong, &expected));
    }
    let error = Expected::Error {
        contains: Some("zero".into()),
    };
    assert!(!matches_output(&correct, &error));
    assert!(matches_output(
        &json!({"kind":"error","message":"zero divisor"}),
        &error
    ));
    assert_eq!(rate(0, 0), None);
    assert_eq!(rate(1, 2), Some(50.));
}

#[test]
fn report_does_not_promote_spec_or_policy_matches_to_reference_matches() {
    let catalog = json!({
        "components": [
            {"version_family":"GH1","category":"Sets","name":"A"},
            {"version_family":"GH1","category":"Sets","name":"B"}
        ],
        "gh2": {"components":[{"version_family":"GH2","category":"Sets","name":"A"}]}
    });
    let rows = [
        json!({"family":"GH1","category":"Sets","component":"A","evidence":"public_spec",
            "result":{"status":"match"}}),
        json!({"family":"GH1","category":"Sets","component":"B","evidence":"nodes_policy",
            "result":{"status":"match"}}),
    ];
    let report = category_report(&rows, &catalog);
    assert_eq!(report.len(), 2);
    assert_eq!(report[0]["catalog_candidates"], 2);
    assert_eq!(report[0]["catalog_candidates_without_comparison"], 1);
    assert_eq!(report[0]["public_spec"]["case_match_percent"], 100.0);
    assert!(report[0]["grasshopper_run"]["case_match_percent"].is_null());
    assert_eq!(
        report[0]["catalog_candidates_with_any_matching_reference_case"],
        0
    );
    assert_eq!(report[1]["catalog_candidates_without_comparison"], 1);
    assert!(report[1]["public_spec"]["case_match_percent"].is_null());
}
