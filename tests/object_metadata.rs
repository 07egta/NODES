use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::multi_port::{PortEvaluation, PortRef};
use nodes::object_metadata::{
    AttributeKey, DESIGN_NAMESPACE, MATERIAL_NAME, MAX_ATTRIBUTES, MetadataError, Origin,
    OutputSlot, PART_NUMBER, Patch, Predicate, Remap, Snapshot, Store,
};
use std::collections::BTreeMap;

fn slot(node: u64, path: &[u32], index: usize) -> OutputSlot {
    OutputSlot {
        port: PortRef::primary(node),
        path: path.to_vec(),
        index,
    }
}

fn evaluation() -> Evaluation {
    Evaluation {
        outputs: nodes::engine::Outputs::from([(
            7,
            Ok(Tree {
                branches: BTreeMap::from([
                    (
                        vec![2, 4],
                        vec![Value::Point([0.; 3]), Value::Point([1.; 3])],
                    ),
                    (vec![9], vec![Value::Number(1.)]),
                ]),
            }),
        )]),
        ..Evaluation::default()
    }
}

fn key(name: &str) -> AttributeKey {
    AttributeKey::new(DESIGN_NAMESPACE, name).unwrap()
}

fn set(key: AttributeKey, value: &str) -> Patch {
    Patch {
        attributes: BTreeMap::from([(key, Some(value.into()))]),
        ..Patch::default()
    }
}

fn binding(store: &Store<u64>, id: u64) -> nodes::object_metadata::Binding {
    match store.get(&id).unwrap().origin() {
        Origin::Generated(b) => b.clone(),
        Origin::Direct { .. } => panic!("expected generated object"),
    }
}

#[test]
fn namespaced_unicode_bulk_edit_and_search() {
    let mut store = Store::default();
    for id in [3, 1, 2] {
        store.register_direct(id).unwrap();
    }
    let part = key(PART_NUMBER);
    let material = key(MATERIAL_NAME);
    let custom = AttributeKey::new("supplier.jp", "部品番号").unwrap();
    let process = AttributeKey::new("manufacturing", "process").unwrap();
    let patch = Patch {
        attributes: BTreeMap::from([
            (part.clone(), Some("A-01".into())),
            (material.clone(), Some("SUS304".into())),
            (custom.clone(), Some("鋼-01".into())),
            (process.clone(), Some("レーザー切断".into())),
        ]),
        add_tags: ["試作".into(), "sheet".into()].into(),
        ..Patch::default()
    };
    store.apply(&[3, 1, 3], &patch).unwrap();
    let ids = store
        .search(
            &[
                Predicate::Equals(&material, "SUS304"),
                Predicate::Tag("試作"),
            ],
            None,
            1,
        )
        .unwrap();
    assert_eq!(ids, vec![&1]);
    assert_eq!(
        store
            .search(&[Predicate::Namespace("supplier.jp")], Some(&1), 10)
            .unwrap(),
        vec![&3]
    );
    assert!(
        store
            .search(&[Predicate::Equals(&material, "sus304")], None, 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .search(&[Predicate::Contains(&process, "切断")], None, 10)
            .unwrap(),
        vec![&1, &3]
    );
    assert_eq!(
        store.get(&1).unwrap().metadata().get(&custom),
        Some("鋼-01")
    );
    store.apply(&[1], &set(part.clone(), "")).unwrap();
    assert_eq!(store.get(&1).unwrap().metadata().get(&part), Some(""));
    store
        .apply(
            &[1],
            &Patch {
                attributes: BTreeMap::from([(part.clone(), None)]),
                remove_tags: ["試作".into()].into(),
                ..Patch::default()
            },
        )
        .unwrap();
    assert_eq!(store.get(&1).unwrap().metadata().get(&part), None);
    assert_eq!(store.get(&3).unwrap().metadata().get(&part), Some("A-01"));
    assert_eq!(
        store.search(&[Predicate::Exists(&part)], None, 10).unwrap(),
        vec![&3]
    );
    assert_eq!(
        store.get(&1).unwrap().metadata().get(&custom),
        Some("鋼-01")
    );
}

#[test]
fn invalid_and_over_limit_bulk_edits_are_atomic() {
    for (ns, name) in [
        ("", "a"),
        ("Design", "a"),
        ("a..b", "a"),
        ("a", " x"),
        ("a", "a:b"),
    ] {
        assert_eq!(AttributeKey::new(ns, name), Err(MetadataError::InvalidKey));
    }
    let mut store = Store::default();
    store.register_direct(1).unwrap();
    store.register_direct(2).unwrap();
    let fill = Patch {
        attributes: (0..MAX_ATTRIBUTES)
            .map(|i| (key(&format!("k{i}")), Some("v".into())))
            .collect(),
        ..Patch::default()
    };
    store.apply(&[2], &fill).unwrap();
    let before = store.clone();
    assert_eq!(
        store.apply(&[1, 2], &set(key("extra"), "x")),
        Err(MetadataError::LimitExceeded)
    );
    assert_eq!(store, before);
    assert_eq!(
        store.apply(&[1, 99], &set(key("extra"), "x")),
        Err(MetadataError::UnknownObject)
    );
    assert_eq!(store, before);
    assert_eq!(
        store.apply(&[1], &set(key("extra"), "bad\0value")),
        Err(MetadataError::InvalidValue)
    );
    let bad_tag = Patch {
        add_tags: [" ".into()].into(),
        ..Patch::default()
    };
    assert_eq!(store.apply(&[1], &bad_tag), Err(MetadataError::InvalidTag));
    let conflict = Patch {
        add_tags: ["a".into()].into(),
        remove_tags: ["a".into()].into(),
        ..Patch::default()
    };
    assert_eq!(
        store.apply(&[1], &conflict),
        Err(MetadataError::ConflictingPatch)
    );
    assert_eq!(store, before);
}

#[test]
fn per_object_byte_budget_is_checked_after_patch() {
    let mut store = Store::default();
    store.register_direct(1).unwrap();
    let patch = Patch {
        attributes: (0..4)
            .map(|i| (key(&format!("k{i}")), Some("x".repeat(4096))))
            .collect(),
        ..Patch::default()
    };
    let before = store.clone();
    assert_eq!(store.apply(&[1], &patch), Err(MetadataError::LimitExceeded));
    assert_eq!(store, before);
    store
        .apply(&[1], &set(key("notes"), "line 1\nline 2\tend"))
        .unwrap();
    assert_eq!(
        store.get(&1).unwrap().metadata().get(&key("notes")),
        Some("line 1\nline 2\tend")
    );
}

#[test]
fn checked_slots_and_multi_port_namespace() {
    let mut store = Store::default();
    let mut e = evaluation();
    let s = slot(7, &[2, 4], 0);
    let snap = Snapshot::Primary {
        revision: 1,
        evaluation: &e,
    };
    store.register_generated(1, &s, snap).unwrap();
    assert_eq!(
        store.register_generated(2, &s, snap),
        Err(MetadataError::OccupiedSlot)
    );
    assert_eq!(
        store.register_generated(2, &slot(7, &[9], 0), snap),
        Err(MetadataError::InvalidSource)
    );
    assert_eq!(
        store.register_generated(2, &slot(7, &[2, 4], 2), snap),
        Err(MetadataError::InvalidSource)
    );
    let secondary = OutputSlot {
        port: PortRef { node: 7, port: 1 },
        ..s.clone()
    };
    assert_eq!(
        store.register_generated(2, &secondary, snap),
        Err(MetadataError::InvalidSource)
    );
    let p = PortEvaluation {
        outputs: BTreeMap::from([(secondary.port, e.outputs[&7].clone())]),
        ..PortEvaluation::default()
    };
    store
        .register_generated(
            2,
            &secondary,
            Snapshot::Ports {
                revision: 1,
                evaluation: &p,
            },
        )
        .unwrap();
    assert_eq!(store.object_at(&binding(&store, 2)), Some(&2));
    e.cancelled = true;
    assert_eq!(
        store.register_generated(
            3,
            &slot(7, &[2, 4], 1),
            Snapshot::Primary {
                revision: 2,
                evaluation: &e
            }
        ),
        Err(MetadataError::InvalidSource)
    );
    e.cancelled = false;
    e.outputs.insert(7, Err("failed".into()));
    assert_eq!(
        store.register_generated(
            3,
            &s,
            Snapshot::Primary {
                revision: 2,
                evaluation: &e
            }
        ),
        Err(MetadataError::InvalidSource)
    );
}

#[test]
fn remap_explicitly_swaps_slots_and_preserves_independent_metadata() {
    let e = evaluation();
    let first = slot(7, &[2, 4], 0);
    let second = slot(7, &[2, 4], 1);
    let mut store = Store::default();
    let old = Snapshot::Primary {
        revision: 10,
        evaluation: &e,
    };
    let next = Snapshot::Primary {
        revision: 11,
        evaluation: &e,
    };
    store.register_generated(101, &first, old).unwrap();
    store.register_generated(102, &second, old).unwrap();
    store.apply(&[101], &set(key(PART_NUMBER), "left")).unwrap();
    store
        .apply(&[102], &set(key(PART_NUMBER), "right"))
        .unwrap();
    let a = binding(&store, 101);
    let b = binding(&store, 102);
    let before = store.clone();
    let collision = [
        Remap {
            id: 101,
            expected: a.clone(),
            destination: second.clone(),
        },
        Remap {
            id: 102,
            expected: b.clone(),
            destination: second.clone(),
        },
    ];
    assert_eq!(
        store.remap(&collision, next),
        Err(MetadataError::OccupiedSlot)
    );
    assert_eq!(store, before);
    let valid = [
        Remap {
            id: 101,
            expected: a.clone(),
            destination: second,
        },
        Remap {
            id: 102,
            expected: b,
            destination: first,
        },
    ];
    assert_eq!(store.remap(&valid, old), Err(MetadataError::StaleBinding));
    assert_eq!(store, before);
    store.remap(&valid, next).unwrap();
    assert_eq!(
        store.get(&101).unwrap().metadata().get(&key(PART_NUMBER)),
        Some("left")
    );
    assert_eq!(
        store.get(&102).unwrap().metadata().get(&key(PART_NUMBER)),
        Some("right")
    );
    assert_eq!(store.object_at(&a), None);
    assert_eq!(store.object_at(&binding(&store, 101)), Some(&101));
    assert_eq!(store.remap(&valid, next), Err(MetadataError::StaleBinding));
    assert_eq!(store.detach(&101, &a), Err(MetadataError::StaleBinding));
}

#[test]
fn missing_correspondence_never_inherits_by_slot_reuse() {
    let e = evaluation();
    let s = slot(7, &[2, 4], 0);
    let mut store = Store::default();
    store
        .register_generated(
            1,
            &s,
            Snapshot::Primary {
                revision: 1,
                evaluation: &e,
            },
        )
        .unwrap();
    store.apply(&[1], &set(key(PART_NUMBER), "old")).unwrap();
    assert!(!store.get(&1).unwrap().is_current(2));
    store
        .register_generated(
            2,
            &s,
            Snapshot::Primary {
                revision: 2,
                evaluation: &e,
            },
        )
        .unwrap();
    assert_eq!(
        store.get(&2).unwrap().metadata().get(&key(PART_NUMBER)),
        None
    );
    assert_eq!(
        store.get(&1).unwrap().metadata().get(&key(PART_NUMBER)),
        Some("old")
    );
    assert_eq!(
        store.search(&[Predicate::Current(2)], None, 10).unwrap(),
        vec![&2]
    );
    let old = binding(&store, 1);
    let before = store.clone();
    assert_eq!(
        store.remap(
            &[Remap {
                id: 1,
                expected: old.clone(),
                destination: s
            }],
            Snapshot::Primary {
                revision: 2,
                evaluation: &e
            }
        ),
        Err(MetadataError::OccupiedSlot)
    );
    assert_eq!(store, before);
    store.remove(&1).unwrap();
    assert_eq!(store.object_at(&old), None);
    assert!(store.get(&2).is_some());
}

#[test]
fn bake_copy_and_detach_keep_attributes_without_linking_edits() {
    let mut graph = Graph::default();
    let node = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let mut evaluator = Evaluator::default();
    let first = evaluator.evaluate(&graph, &|| false);
    let tree = first.outputs[&node].as_ref().unwrap();
    let (path, values) = tree.branches.first_key_value().unwrap();
    assert!(matches!(values.first(), Some(Value::Point(_))));
    let s = slot(node, path, 0);
    let mut store = Store::default();
    store
        .register_generated(
            10,
            &s,
            Snapshot::Primary {
                revision: 1,
                evaluation: &first,
            },
        )
        .unwrap();
    store.apply(&[10], &set(key(MATERIAL_NAME), "PLA")).unwrap();
    graph.bake_node(node, tree).unwrap();
    let baked = evaluator.evaluate(&graph, &|| false);
    let expected = binding(&store, 10);
    store
        .remap(
            &[Remap {
                id: 10,
                expected,
                destination: s.clone(),
            }],
            Snapshot::Primary {
                revision: 2,
                evaluation: &baked,
            },
        )
        .unwrap();
    store.copy_to_direct(&10, 11).unwrap();
    store
        .apply(&[11], &set(key(MATERIAL_NAME), "PETG"))
        .unwrap();
    assert_eq!(
        store.get(&10).unwrap().metadata().get(&key(MATERIAL_NAME)),
        Some("PLA")
    );
    graph.unbake_node(node).unwrap();
    let regenerated = evaluator.evaluate(&graph, &|| false);
    let expected = binding(&store, 10);
    store
        .remap(
            &[Remap {
                id: 10,
                expected,
                destination: s,
            }],
            Snapshot::Primary {
                revision: 3,
                evaluation: &regenerated,
            },
        )
        .unwrap();
    let current = binding(&store, 10);
    store.detach(&10, &current).unwrap();
    assert_eq!(store.object_at(&current), None);
    assert_eq!(
        store.get(&10).unwrap().metadata().get(&key(MATERIAL_NAME)),
        Some("PLA")
    );
    assert_eq!(
        store.get(&11).unwrap().metadata().get(&key(MATERIAL_NAME)),
        Some("PETG")
    );
    assert_eq!(
        store
            .search(&[Predicate::Direct, Predicate::Current(99)], None, 10)
            .unwrap(),
        vec![&10, &11]
    );
    assert_eq!(
        store.copy_to_direct(&10, 11),
        Err(MetadataError::DuplicateObject)
    );
    assert!(graph.node(node).unwrap().baked.is_none());
}
