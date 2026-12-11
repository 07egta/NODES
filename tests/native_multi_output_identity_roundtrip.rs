//! Independent native tagged-v2 persistence identity contract (not GH/GHX or v1 codec).
//! The ordinary desktop writer is deliberately NOT assumed to support named wires.
use nodes::model::{Graph, NodeId, NodeKind};
use nodes::multi_port::{PortProject, PortRef, Wire, X_PORT, Y_PORT, Z_PORT, declared_outputs};
use nodes::persistence::{self, Project};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        loop {
            let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "nodes-port-identity-roundtrip-{}-{sequence}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("create temp directory: {e}"),
            }
        }
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const POINT: NodeId = 101;
const VECTOR: NodeId = 102;
const FIRST: NodeId = 103;
const SECOND: NodeId = 104;
const IDLE: NodeId = 105;

fn endpoint(node: NodeId, port: u32) -> PortRef {
    PortRef { node, port }
}

fn fixture() -> PortProject {
    let mut graph = Graph {
        next_id: POINT,
        ..Graph::default()
    };
    for (id, kind) in [
        (POINT, NodeKind::Point),
        (VECTOR, NodeKind::ConstructVector),
        (FIRST, NodeKind::Add),
        (SECOND, NodeKind::Subtract),
        (IDLE, NodeKind::Add),
    ] {
        assert_eq!(graph.add(kind, [0., 0.]).unwrap(), id);
    }
    for (id, input, value) in [
        (POINT, "x", 13.25),
        (POINT, "y", -0.0),
        (POINT, "z", 57.),
        (VECTOR, "x", -11.),
        (VECTOR, "y", 7.5),
        (VECTOR, "z", 99.),
        (FIRST, "a", 100.),
        (FIRST, "b", 19.),
        (SECOND, "a", -3.),
        (SECOND, "b", -5.),
        (IDLE, "a", 17.),
        (IDLE, "b", -0.0),
    ] {
        graph
            .node_mut(id)
            .unwrap()
            .params
            .insert(input.into(), value);
    }
    let mut document =
        PortProject::from_legacy(Project::new("複数出力・未接続ポート", graph)).unwrap();
    // Same numeric port on different source nodes must never alias.
    // Intentionally connect out of declaration order; SECOND.a and IDLE.a/b are dormant.
    document
        .connect(endpoint(VECTOR, Y_PORT), FIRST, "b")
        .unwrap();
    document
        .connect(endpoint(POINT, X_PORT), FIRST, "a")
        .unwrap();
    document
        .connect(endpoint(POINT, Y_PORT), SECOND, "b")
        .unwrap();
    document
}

fn parameter_bits(document: &PortProject) -> BTreeMap<(NodeId, String), u64> {
    document
        .project
        .graph
        .nodes
        .iter()
        .flat_map(|node| {
            node.params
                .iter()
                .map(move |(key, value)| ((node.id, key.clone()), value.to_bits()))
        })
        .collect()
}

fn declared_identities(document: &PortProject) -> BTreeMap<NodeId, Vec<u32>> {
    document
        .project
        .graph
        .nodes
        .iter()
        .map(|node| {
            (
                node.id,
                declared_outputs(node.kind)
                    .iter()
                    .map(|output| output.id)
                    .collect(),
            )
        })
        .collect()
}

fn assert_document_contract(document: &PortProject) {
    assert_eq!(document.project.graph.next_id, IDLE + 1);
    assert_eq!(document.project.graph.nodes.len(), 5);
    assert!(
        document
            .project
            .graph
            .nodes
            .iter()
            .all(|node| node.inputs.is_empty())
    );
    assert_eq!(
        document.wires,
        [
            Wire {
                from: endpoint(VECTOR, Y_PORT),
                to: FIRST,
                input: "b".into()
            },
            Wire {
                from: endpoint(POINT, X_PORT),
                to: FIRST,
                input: "a".into()
            },
            Wire {
                from: endpoint(POINT, Y_PORT),
                to: SECOND,
                input: "b".into()
            },
        ]
    );
    assert_eq!(
        declared_outputs(NodeKind::Point)
            .iter()
            .map(|p| p.id)
            .collect::<Vec<_>>(),
        [0, X_PORT, Y_PORT, Z_PORT]
    );
    assert_eq!(
        declared_outputs(NodeKind::ConstructVector)
            .iter()
            .map(|p| p.id)
            .collect::<Vec<_>>(),
        [0, X_PORT, Y_PORT, Z_PORT]
    );
    let identities = declared_identities(document);
    assert_eq!(identities[&POINT], [0, X_PORT, Y_PORT, Z_PORT]);
    assert_eq!(identities[&VECTOR], [0, X_PORT, Y_PORT, Z_PORT]);
    // Both source Z outputs, both primary outputs, and the two IDLE inputs
    // must stay declared/absent independently of which outputs were requested.
    for node in [POINT, VECTOR] {
        assert!(
            !document
                .wires
                .iter()
                .any(|wire| wire.from == endpoint(node, Z_PORT))
        );
        assert!(
            !document
                .wires
                .iter()
                .any(|wire| wire.from == PortRef::primary(node))
        );
    }
    for input in ["a", "b"] {
        assert!(
            !document
                .wires
                .iter()
                .any(|wire| wire.to == IDLE && wire.input == input)
        );
    }
    assert!(
        !document
            .wires
            .iter()
            .any(|wire| wire.to == SECOND && wire.input == "a")
    );
    assert_eq!(
        parameter_bits(document)[&(POINT, "y".into())],
        (-0.0_f64).to_bits()
    );
    assert_eq!(
        parameter_bits(document)[&(IDLE, "b".into())],
        (-0.0_f64).to_bits()
    );
}

#[test]
fn tagged_native_reopen_retains_output_identities_ordered_wires_defaults_and_absences() {
    let dir = Scratch::new();
    let first = dir.0.join("identity-first.morph");
    let second = dir.0.join("identity-second.morph");
    let before = fixture();
    assert_document_contract(&before);
    let expected_outputs = declared_identities(&before);
    let expected_params = parameter_bits(&before);
    let expected_wires = before.wires.clone();
    let original = before.encode().unwrap();
    fs::write(&first, &original).unwrap();

    let reopened = PortProject::load_tagged(&first).unwrap();
    assert_document_contract(&reopened);
    assert_eq!(declared_identities(&reopened), expected_outputs);
    assert_eq!(parameter_bits(&reopened), expected_params);
    assert_eq!(reopened.wires, expected_wires);
    assert_eq!(reopened.project, before.project);
    assert_eq!(reopened.encode().unwrap(), original);

    fs::write(&second, reopened.encode().unwrap()).unwrap();
    let twice = PortProject::load_tagged(&second).unwrap();
    assert_document_contract(&twice);
    assert_eq!(declared_identities(&twice), expected_outputs);
    assert_eq!(parameter_bits(&twice), expected_params);
    assert_eq!(twice.wires, expected_wires);
    assert_eq!(fs::read(&first).unwrap(), fs::read(&second).unwrap());

    // v1's reader and downgrade must explicitly reject secondary wires,
    // rather than silently discard them or pretend they are primary wires.
    assert!(persistence::load(&first).is_err());
    assert!(twice.to_legacy().is_err());
}

#[test]
fn unconnected_named_outputs_and_inputs_stay_dormant_after_reopen_and_local_edit() {
    let original = fixture();
    let persisted = original.encode().unwrap();
    let mut reopened = PortProject::decode(&persisted).unwrap();
    let original_params = parameter_bits(&reopened);
    // Add then remove a Z connection; the other named endpoints must be unchanged.
    reopened
        .connect(endpoint(VECTOR, Z_PORT), IDLE, "a")
        .unwrap();
    assert_eq!(reopened.wires.len(), original.wires.len() + 1);
    assert!(
        reopened
            .replace_input_wire(Some(endpoint(VECTOR, Z_PORT)), None, IDLE, "a")
            .unwrap()
    );
    assert_eq!(reopened.wires, original.wires);
    assert_eq!(parameter_bits(&reopened), original_params);
    assert_eq!(reopened.encode().unwrap(), persisted);
    assert_document_contract(&reopened);
}
