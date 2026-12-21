//! Independent pre-merge preservation fixtures. Never rewrite the oracle with the codec.
use nodes::model::{DataType, NodeKind};
use nodes::multi_port::{PortEvaluator, PortProject, PortRef, declared_outputs};
use nodes::persistence;
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

const OLD: &[u8] = include_bytes!("fixtures/morph_merge_gate_legacy.morph");
const TAGGED: &[u8] = include_bytes!("fixtures/morph_merge_gate_tagged.morph");
const STOCK: &[u8] = include_bytes!("../examples/01.morph");
static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("nodes-morph-gate-{}-{n}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("create scratch directory: {e}"),
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn parse(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap()
}

#[test]
fn ordinary_file_and_primary_only_migration_preserve_independent_oracles() {
    let scratch = Scratch::new();
    for (name, fixture) in [("旧作品.morph", OLD), ("stock.morph", STOCK)] {
        let source = scratch.0.join(name);
        let copy = scratch.0.join(format!("copy-{name}"));
        fs::write(&source, fixture).unwrap();
        let doc = persistence::load(&source).unwrap();
        persistence::save(&copy, &doc).unwrap();
        assert_eq!(parse(&fs::read(&copy).unwrap()), parse(fixture));
        let reload = persistence::load(&copy).unwrap();
        assert_eq!(reload, doc);
        assert!(persistence::same_parameter_bits(&doc.graph, &reload.graph));

        let migrated = PortProject::decode(fixture).unwrap();
        let tagged_bytes = migrated.encode().unwrap();
        let returned = PortProject::decode(&tagged_bytes)
            .unwrap()
            .to_legacy()
            .unwrap();
        let returned_bytes = persistence::encode_normal_copy(&returned).unwrap();
        assert_eq!(parse(&returned_bytes), parse(fixture));
        assert!(persistence::same_parameter_bits(
            &doc.graph,
            &returned.graph
        ));
        assert_eq!(fs::read(source).unwrap(), fixture);
    }
    let doc = persistence::decode_project(OLD).unwrap();
    assert_eq!(
        doc.graph.node(42).unwrap().params["value"].to_bits(),
        (-0.0_f64).to_bits()
    );
    assert_eq!(
        doc.graph.node(11).unwrap().params["value"].to_bits(),
        6.250000000000001_f64.to_bits()
    );
}

#[test]
fn tagged_ids_order_metadata_and_values_survive_roundtrip() {
    let doc = PortProject::decode(TAGGED).unwrap();
    let bytes = doc.encode().unwrap();
    assert_eq!(parse(&bytes), parse(TAGGED));
    let doc = PortProject::decode(&bytes).unwrap();
    assert_eq!(parse(&doc.encode().unwrap()), parse(TAGGED));
    assert!(
        doc.to_legacy().is_err(),
        "secondary outputs cannot silently downgrade"
    );

    let xyz: Vec<_> = declared_outputs(NodeKind::Point)
        .into_iter()
        .map(|p| (p.id, p.label, p.kind))
        .collect();
    assert_eq!(
        xyz,
        [
            (0, "Result", DataType::Point),
            (1, "X", DataType::Number),
            (2, "Y", DataType::Number),
            (3, "Z", DataType::Number),
        ]
    );
    let dispatch: Vec<_> = declared_outputs(NodeKind::SetDispatch)
        .into_iter()
        .map(|p| (p.id, p.label, p.kind))
        .collect();
    assert_eq!(
        dispatch[1..],
        [(1, "A", DataType::Any), (2, "B", DataType::Any)]
    );

    let wanted = [
        PortRef { node: 17, port: 1 },
        PortRef { node: 17, port: 3 },
        PortRef::primary(39),
    ];
    let output = PortEvaluator::default()
        .evaluate_safe(&doc, &wanted, &|| false)
        .unwrap();
    assert!(!output.cancelled);
    let actual = wanted.map(|p| {
        output.outputs[&p]
            .as_ref()
            .unwrap()
            .branches
            .values()
            .flatten()
            .next()
            .unwrap()
            .number()
            .unwrap()
    });
    assert_eq!(actual, [2., 19., 102.]);
}

#[test]
fn unknown_data_is_rejected_or_preserved_never_silently_dropped() {
    let mut cases = Vec::new();
    let mut unknown_kind = parse(TAGGED);
    unknown_kind["project"]["graph"]["nodes"][0]["kind"] = json!("future_opaque_node");
    cases.push(unknown_kind);
    let mut unknown_attribute = parse(TAGGED);
    unknown_attribute["project"]["graph"]["nodes"][0]["future_attribute"] =
        json!({"material": "青", "flags": [1, 2]});
    cases.push(unknown_attribute);
    let mut unknown_port = parse(TAGGED);
    unknown_port["wires"][0]["from"]["port"] = json!(4294967294_u32);
    cases.push(unknown_port);
    let mut fan_in = parse(TAGGED);
    fan_in["wires"].as_array_mut().unwrap().push(json!({
        "from": {"node": 17, "port": 2}, "to": 39, "input": "a"
    }));
    cases.push(fan_in);

    let scratch = Scratch::new();
    for (i, expected) in cases.iter().enumerate() {
        let bytes = serde_json::to_vec(expected).unwrap();
        let source = scratch.0.join(format!("future-{i}.morph"));
        fs::write(&source, &bytes).unwrap();
        // Current strict decoder rejects these. A future implementation may
        // accept them, but only if it preserves every field and ordered wire.
        if let Ok(doc) = PortProject::load(&source) {
            assert_eq!(parse(&doc.encode().unwrap()), *expected);
        }
        assert_eq!(fs::read(source).unwrap(), bytes);
    }
}

#[test]
fn corrupt_or_unknown_legacy_destination_cannot_be_overwritten() {
    let scratch = Scratch::new();
    let replacement = persistence::decode_project(OLD).unwrap();
    let mut unknown_kind = parse(OLD);
    unknown_kind["graph"]["nodes"][0]["kind"] = json!("future_opaque_node");
    let mut unknown_field = parse(OLD);
    unknown_field["graph"]["nodes"][0]["future_attribute"] = json!({"value": 7});
    let mut future = parse(OLD);
    future["schema_version"] = json!(99);
    let cases = [
        b"{\"schema_version\":1,".to_vec(),
        serde_json::to_vec(&unknown_kind).unwrap(),
        serde_json::to_vec(&unknown_field).unwrap(),
        serde_json::to_vec(&future).unwrap(),
    ];
    for (i, bytes) in cases.iter().enumerate() {
        let path = scratch.0.join(format!("protected-{i}.morph"));
        fs::write(&path, bytes).unwrap();
        assert!(persistence::decode_project(bytes).is_err());
        assert!(persistence::save_with_backup(&path, &replacement).is_err());
        assert_eq!(&fs::read(path).unwrap(), bytes);
    }
}
