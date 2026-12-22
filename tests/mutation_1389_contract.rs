//! Independent witnesses for the seeded mutation campaign in issue #1389.
use nodes::data_tree::{ItemMatches, MatchMode, validate_path};
use nodes::math_nodes;
use nodes::model::{Graph, NodeKind, Value};
use nodes::multi_port::{PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT};
use nodes::persistence::{self, Project};
use solidcraft_geom::Vec3;
use solidcraft_kernel::boolean_checked::{BooleanStatus, boolean_strict};
use solidcraft_kernel::{BoolOp, box_solid};
use std::cell::Cell;
use std::fs;
use std::path::PathBuf;

#[test]
fn sticky_remainder_breaks_normal_ties() {
    // Sum = 4 + 2^-51 + 2^-1074. Division by four is strictly
    // above the halfway point between 1 and its successor, even though
    // integer division discards the smallest remainder.
    let one = 1.0_f64.to_bits();
    let two_up = f64::from_bits(2.0_f64.to_bits() + 1);
    for sign in [1.0, -1.0] {
        let input = [1.0, 1.0, two_up, f64::from_bits(1)].map(|x| Value::Number(sign * x));
        let result = math_nodes::run_list(NodeKind::Average, &[&input], &|| false).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].number().unwrap().to_bits(),
            (sign * f64::from_bits(one + 1)).to_bits()
        );
    }
}

#[test]
fn exact_path_boundaries_are_inclusive() {
    assert!(validate_path(&[0]).is_ok());
    assert!(validate_path(&[0; 32]).is_ok());
    assert!(validate_path(&[0; 33]).is_err());
    assert!(validate_path(&[2_147_483_647]).is_ok());
    assert!(validate_path(&[2_147_483_648]).is_err());
    assert!(validate_path(&[]).is_err());
}

#[test]
fn exact_match_budget_includes_last_combination() {
    let a = [1.0, 2.0].map(Value::Number);
    let b = [10.0, 20.0, 30.0].map(Value::Number);
    let inputs: [&[Value]; 2] = [&a, &b];
    let matching = ItemMatches::new(&inputs, MatchMode::Cross, 6).unwrap();
    assert_eq!(matching.cardinality(), 6);
    let values: Vec<_> = matching
        .map(|row| [row[0].number().unwrap(), row[1].number().unwrap()])
        .collect();
    assert_eq!(
        values,
        [
            [1.0, 10.0],
            [1.0, 20.0],
            [1.0, 30.0],
            [2.0, 10.0],
            [2.0, 20.0],
            [2.0, 30.0],
        ]
    );
    assert!(ItemMatches::new(&inputs, MatchMode::Cross, 5).is_err());
    assert_eq!(
        ItemMatches::new(&[&[], &b], MatchMode::Cross, 0)
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn boolean_midflight_cancel_is_not_numerical_failure() {
    let a = box_solid(Vec3::ZERO, Vec3::new(2.0, 2.0, 2.0)).unwrap();
    let b = box_solid(Vec3::new(1.0, 0.0, 0.0), Vec3::new(3.0, 2.0, 2.0)).unwrap();
    let polls = Cell::new(0);
    let stopped = || {
        let next = polls.get() + 1;
        polls.set(next);
        next >= 3
    };
    let result = boolean_strict(&a, &b, BoolOp::Union, &stopped);
    assert_eq!(result.status, BooleanStatus::Cancelled);
    assert!(result.body.is_none());
    assert_eq!(polls.get(), 3);
}

#[test]
fn named_y_port_survives_save_and_parameter_edit() {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0.0, 0.0]).unwrap();
    let sink = graph.add(NodeKind::Reroute, [200.0, 0.0]).unwrap();
    for (key, value) in [("x", 7.0), ("y", -19.0), ("z", 31.0)] {
        graph
            .node_mut(point)
            .unwrap()
            .params
            .insert(key.into(), value);
    }
    let [x, y, z] = [X_PORT, Y_PORT, Z_PORT].map(|port| PortRef { node: point, port });
    let mut document = PortProject::from_legacy(Project::new("ports", graph)).unwrap();
    document.connect(y, sink, "value").unwrap();
    let mut document = PortProject::decode(&document.encode().unwrap()).unwrap();
    assert_eq!(document.wires[0].from, y);
    let mut evaluator = PortEvaluator::default();
    for expected_y in [-19.0, 23.0] {
        document
            .project
            .graph
            .node_mut(point)
            .unwrap()
            .params
            .insert("y".into(), expected_y);
        let result = evaluator
            .evaluate_safe(&document, &[z, y, x, y], &|| false)
            .unwrap();
        for (endpoint, expected) in [
            (x, 7.0),
            (y, expected_y),
            (z, 31.0),
            (PortRef::primary(sink), expected_y),
        ] {
            let tree = result.outputs[&endpoint].as_ref().unwrap();
            assert_eq!(tree.item_count(), 1);
            assert_eq!(
                tree.branches[&vec![0]][0].number().unwrap().to_bits(),
                expected.to_bits()
            );
        }
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = format!(
            "{nonce}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(format!("nodes-mut-{}-{nonce}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn utf8_name_limit_and_backup_preserve_exact_bytes() {
    let temp = TempDir::new();
    let path = temp.0.join("作品.morph");
    let backup = temp.0.join(".nodes-backups/作品.morph/previous.morph");
    let mut project = Project::new("first", Graph::default());
    persistence::save_with_backup(&path, &project).unwrap();
    let first = fs::read(&path).unwrap();

    // 341 three-byte characters + one ASCII byte = 1024 bytes, not chars.
    project.name = format!("{}a", "界".repeat(341));
    assert_eq!(project.name.len(), 1024);
    persistence::save_with_backup(&path, &project).unwrap();
    let current = fs::read(&path).unwrap();
    assert_eq!(persistence::load(&path).unwrap(), project);
    assert_eq!(fs::read(&backup).unwrap(), first);
    assert_eq!(current.last(), Some(&b'\n'));

    project.name.push('b');
    assert!(persistence::save_with_backup(&path, &project).is_err());
    assert_eq!(fs::read(&path).unwrap(), current);
    assert_eq!(fs::read(&backup).unwrap(), first);
}
