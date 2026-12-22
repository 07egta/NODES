//! Independent registry audit and opt-in data-only package contract preflight.
//! No executable loading, marketplace storage, or evaluator changes.
use crate::cluster;
use crate::model::{DataType, Graph, NodeKind, NodeSpec};
use crate::node_package::Package;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const ALIASES: &[(NodeKind, NodeKind)] = &[
    (NodeKind::ImplicitSchwarzP, NodeKind::TpmsLattice),
    (NodeKind::ImplicitSchwarzD, NodeKind::TpmsLattice),
    (NodeKind::ImplicitSmoothUnion, NodeKind::ImplicitBlend),
    (
        NodeKind::OptParetoIndices,
        NodeKind::ScientificParetoIndices,
    ),
];

#[derive(Debug, Serialize)]
pub struct RegistryAudit {
    pub schema_version: u32,
    pub registered_count: usize,
    pub picker_count: usize,
    pub errors: Vec<String>,
    /// Same category and normalized display label: candidates, not equivalence.
    pub duplicate_label_candidates: BTreeMap<String, Vec<String>>,
    /// UI replacement only; never a persistence or evaluation redirect.
    pub legacy_ui_aliases: BTreeMap<String, String>,
    pub evaluation_performed: bool,
}

fn saved_id(kind: NodeKind) -> String {
    // NodeKind is a unit enum serialized as a stable snake_case string.
    serde_json::to_value(kind)
        .expect("serializable NodeKind")
        .as_str()
        .expect("string NodeKind")
        .to_owned()
}

fn check_id(id: &str, ids: &mut BTreeSet<String>, errors: &mut Vec<String>) {
    if id.is_empty() || !ids.insert(id.to_owned()) {
        errors.push(format!("duplicate_or_empty_id:{id}"));
    }
}

fn check_spec(id: &str, spec: &NodeSpec, errors: &mut Vec<String>) {
    if spec.label.trim().is_empty()
        || spec.category.trim().is_empty()
        || spec.description.trim().is_empty()
    {
        errors.push(format!("missing_metadata:{id}"));
    }
    let mut keys = BTreeSet::new();
    for p in spec.inputs {
        if p.key.is_empty() || !keys.insert(p.key) {
            errors.push(format!("duplicate_or_empty_port:{id}:{}", p.key));
        }
        if p.label.trim().is_empty() {
            errors.push(format!("missing_port_label:{id}:{}", p.key));
        }
        // Cluster slots use Any with a definition-dependent numeric fallback.
        if let Some(v) = p.default
            && ((p.kind != DataType::Number && id != "cluster")
                || !v.is_finite()
                || !p.min.is_finite()
                || !p.max.is_finite()
                || !p.step.is_finite()
                || p.step <= 0.
                || v < p.min
                || v > p.max
                || (p.integer && v.fract() != 0.))
        {
            errors.push(format!("invalid_default:{id}:{}", p.key));
        }
    }
}

pub fn audit_registry() -> RegistryAudit {
    let kinds = NodeKind::all();
    let library = NodeKind::library();
    let mut errors = Vec::new();
    let mut ids = BTreeSet::new();
    let mut labels = BTreeMap::<String, Vec<String>>::new();
    let mut aliases = BTreeMap::new();
    for kind in kinds.iter().copied().chain([NodeKind::Cluster]) {
        let id = saved_id(kind);
        check_id(&id, &mut ids, &mut errors);
        if serde_json::from_value::<NodeKind>(serde_json::json!(id)).ok() != Some(kind) {
            errors.push(format!("save_id_roundtrip:{id}"));
        }
        let spec = kind.spec();
        check_spec(&id, spec, &mut errors);
        for (index, _) in spec.inputs.iter().enumerate() {
            if crate::node_access::for_input(kind, index).is_none() {
                errors.push(format!("missing_access:{id}:{index}"));
            }
        }
        if library.contains(&kind) {
            let label = format!(
                "{} / {}",
                spec.category.trim().to_lowercase(),
                spec.label.trim().to_lowercase()
            );
            labels.entry(label).or_default().push(id.clone());
        }
        if kind != NodeKind::Cluster {
            let mut graph = Graph::default();
            match graph.add(kind, [0., 0.]) {
                Ok(node_id) => {
                    let node = graph.node(node_id).expect("fresh node");
                    for p in spec.inputs {
                        if node.params.get(p.key).map(|v| v.to_bits())
                            != p.default.map(f64::to_bits)
                        {
                            errors.push(format!("default_initialization:{id}:{}", p.key));
                        }
                    }
                }
                Err(e) => errors.push(format!("registration_failed:{id}:{e}")),
            }
        }
    }
    let hidden: BTreeSet<_> = kinds
        .iter()
        .copied()
        .filter(|kind| !library.contains(kind))
        .collect();
    let expected_hidden: BTreeSet<_> = ALIASES.iter().map(|&(old, _)| old).collect();
    if hidden != expected_hidden {
        errors.push("unexpected_hidden_registry_entries".into());
    }
    if library.iter().copied().collect::<BTreeSet<_>>().len() != library.len() {
        errors.push("duplicate_picker_entries".into());
    }
    for &(old, target) in ALIASES {
        if !kinds.contains(&old) || !old.is_library_alias() || !library.contains(&target) {
            errors.push(format!("invalid_ui_alias:{}", saved_id(old)));
        }
        aliases.insert(saved_id(old), saved_id(target));
    }
    labels.retain(|_, v| v.len() > 1);
    RegistryAudit {
        schema_version: 1,
        registered_count: ids.len(),
        picker_count: library.len(),
        errors,
        duplicate_label_candidates: labels,
        legacy_ui_aliases: aliases,
        evaluation_performed: false,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractInput {
    pub key: String,
    pub kind: DataType,
    /// Access of the actual direct inner target(s), not a GH compatibility claim.
    pub target_access: String,
    /// Exact IEEE-754 bits (hex), or null when no common numeric fallback exists.
    pub default_bits: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageContract {
    pub schema_version: u32,
    pub package_id: String,
    pub package_version: String,
    pub inputs: Vec<ContractInput>,
    /// Registered type of the sole direct output, not an evaluated value.
    pub output: DataType,
}

fn concrete(kind: DataType) -> bool {
    !matches!(
        kind,
        DataType::Any | DataType::Geometry | DataType::DisplayGeometry
    )
}

/// Report the strict, flat subset of the existing package interface.
/// Nested/dynamic/mixed-access ports are deliberately unresolved, not guessed.
pub fn inspect_package(package: &Package) -> Result<PackageContract, String> {
    let part = cluster::parse_part(package.part_bytes())?;
    if part.clusters.len() != 1 {
        return Err("型契約 v1: 入れ子・複数定義は未対応です。".into());
    }
    let def = &part.clusters[0];
    def.graph.validate()?;
    for node in &def.graph.nodes {
        if node.kind == NodeKind::Cluster || node.off || node.baked.is_some() {
            return Err("型契約 v1: 入れ子・無効・固定ノードは未対応です。".into());
        }
    }
    let output = def.graph.node(def.output).ok_or("出力ノードなし")?;
    let output = output.kind.spec().output;
    if !concrete(output) {
        return Err("型契約 v1: 動的な出力型は未解決です。".into());
    }
    let mut inputs = Vec::new();
    for (slot, port) in def.inputs.iter().enumerate() {
        let mut signature = None;
        for (id, key) in port.targets() {
            let node = def.graph.node(id).ok_or("公開入力ノードなし")?;
            let (index, spec) = node
                .kind
                .spec()
                .inputs
                .iter()
                .enumerate()
                .find(|(_, spec)| spec.key == key)
                .ok_or("公開入力キーなし")?;
            let access = crate::node_access::for_input(node.kind, index)
                .ok_or("公開入力アクセスなし")?
                .label();
            if !concrete(spec.kind) || access == "Custom" {
                return Err(format!("型契約 v1: in{slot} の動的な入力は未解決です。"));
            }
            if let Some(default) = spec.default {
                let value = node.params.get(key).copied().unwrap_or(default);
                if !value.is_finite()
                    || value < spec.min
                    || value > spec.max
                    || (spec.integer && value.fract() != 0.)
                {
                    return Err(format!("型契約 v1: in{slot} の既定値が無効です。"));
                }
            }
            let actual = (spec.kind, access);
            if signature.is_some_and(|previous| previous != actual) {
                return Err(format!("型契約 v1: in{slot} の共有入力型が一致しません。"));
            }
            signature = Some(actual);
        }
        let (kind, access) = signature.ok_or("公開入力対象なし")?;
        inputs.push(ContractInput {
            key: format!("in{slot}"),
            kind,
            target_access: access.into(),
            default_bits: cluster::port_default(&part.clusters, def, port)
                .map(|v| format!("{:016x}", v.to_bits())),
        });
    }
    let info = package.info();
    Ok(PackageContract {
        schema_version: 1,
        package_id: info.manifest.id.clone(),
        package_version: info.manifest.version.clone(),
        inputs,
        output,
    })
}

/// Compare with an independently reviewed declaration; no graph is mutated.
pub fn verify_package(package: &Package, expected: &PackageContract) -> Result<(), String> {
    let actual = inspect_package(package)?;
    if actual.schema_version != expected.schema_version
        || actual.package_id != expected.package_id
        || actual.package_version != expected.package_version
    {
        return Err("型契約: schema / package ID / version が一致しません。".into());
    }
    if actual.inputs != expected.inputs {
        return Err("型契約: 公開入力の順序・型・アクセス・既定値が一致しません。".into());
    }
    if actual.output != expected.output {
        return Err("型契約: 出力型が一致しません。".into());
    }
    Ok(())
}

/// Explicitly register a verified package's definitions in a project.
/// The existing importer provides transactional allocation. No evaluation,
/// trust decision, disk install, automatic upgrade or identity rewrite occurs.
pub fn import_checked(
    package: &Package,
    expected: &PackageContract,
    graph: &mut Graph,
) -> Result<u64, String> {
    verify_package(package, expected)?;
    package.import_into(graph)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::InputSpec;

    #[test]
    fn malformed_metadata_is_detected_independently() {
        static PORTS: &[InputSpec] = &[
            InputSpec {
                key: "x",
                label: "x",
                kind: DataType::Point,
                default: Some(1.),
                min: 0.,
                max: 2.,
                step: 1.,
                integer: false,
            },
            InputSpec {
                key: "x",
                label: "",
                kind: DataType::Number,
                default: Some(3.5),
                min: 0.,
                max: 2.,
                step: 1.,
                integer: true,
            },
        ];
        let spec = NodeSpec {
            label: "bad",
            category: "test",
            description: "fixture",
            keywords: "",
            inputs: PORTS,
            output: DataType::Number,
        };
        let mut errors = Vec::new();
        let mut ids = BTreeSet::new();
        check_id("test", &mut ids, &mut errors);
        check_id("test", &mut ids, &mut errors);
        check_spec("test", &spec, &mut errors);
        assert_eq!(
            errors,
            [
                "duplicate_or_empty_id:test",
                "invalid_default:test:x",
                "duplicate_or_empty_port:test:x",
                "missing_port_label:test:x",
                "invalid_default:test:x",
            ]
        );
    }
}
