//! Exhaustive multi-selection transition fixtures for the existing CAD reducer.
//! This deliberately does not emulate raw keyboard events or viewport picking.

use nodes::cad_scene::{CadMetadata, CadSelectionFilter, CadSelectionOperation, ObjectId};
use nodes::model::{Graph, Value};
use nodes::persistence::Project;
use std::collections::{BTreeMap, BTreeSet};

fn insert_point(project: &mut Project, x: f64) -> ObjectId {
    project
        .cad_insert(
            &Value::Point([x, 0., 0.]),
            CadMetadata {
                name: format!("point {x}"),
                layer: "Default".into(),
                color: [180, 180, 180, 255],
                attributes: BTreeMap::new(),
            },
            &|| false,
        )
        .unwrap()
}

fn members(ids: [ObjectId; 3], mask: usize) -> BTreeSet<ObjectId> {
    ids.into_iter()
        .enumerate()
        .filter_map(|(i, id)| (mask & (1 << i) != 0).then_some(id))
        .collect()
}

#[test]
fn cad_multiselect_all_initial_sets_and_ordered_action_pairs() {
    use CadSelectionOperation::{Add, Clear, Click, Remove, SelectAll, Toggle};

    let mut project = Project::new("CAD multiselect transition matrix", Graph::default());
    let a = insert_point(&mut project, 1.);
    let b = insert_point(&mut project, 2.);
    let c = insert_point(&mut project, 3.);
    let ids = [a, b, c];
    let stale = ObjectId(u64::MAX);
    let filter = CadSelectionFilter::default();
    let before = project.clone();

    // Columns are initial sets {}, {a}, {b}, {a,b}, {c}, {a,c},
    // {b,c}, {a,b,c}. Entries are independent, literal expected masks,
    // not calculated using the production reducer or eligibility gate.
    let same = [0, 1, 2, 3, 4, 5, 6, 7];
    let cases = [
        ("Shift toggle a", Toggle(Some(a)), [1, 0, 3, 2, 5, 4, 7, 6]),
        ("Shift toggle b", Toggle(Some(b)), [2, 3, 0, 1, 6, 7, 4, 5]),
        ("Shift toggle c", Toggle(Some(c)), [4, 5, 6, 7, 0, 1, 2, 3]),
        ("Add a", Add(Some(a)), [1, 1, 3, 3, 5, 5, 7, 7]),
        ("Add b", Add(Some(b)), [2, 3, 2, 3, 6, 7, 6, 7]),
        ("Add c", Add(Some(c)), [4, 5, 6, 7, 4, 5, 6, 7]),
        ("Remove a", Remove(Some(a)), [0, 0, 2, 2, 4, 4, 6, 6]),
        ("Remove b", Remove(Some(b)), [0, 1, 0, 1, 4, 5, 4, 5]),
        ("Remove c", Remove(Some(c)), [0, 1, 2, 3, 0, 1, 2, 3]),
        ("Shift blank", Toggle(None), same),
        ("Add blank", Add(None), same),
        ("Remove blank", Remove(None), same),
        ("Toggle stale", Toggle(Some(stale)), same),
        ("Add stale", Add(Some(stale)), same),
        ("Remove stale", Remove(Some(stale)), same),
        ("Confirmed blank", Click(None), [0; 8]),
        ("Clear", Clear, [0; 8]),
        ("Ctrl+A", SelectAll, [7; 8]),
    ];

    // Cover clean and stale-seeded inputs, all 8 subsets and every ordered
    // pair (including repetitions). Verify the return flag as well as the
    // exact set after each action; stale pruning counts as a change.
    for seed_stale in [false, true] {
        for initial in 0..8 {
            for &(first_name, first_op, first_row) in &cases {
                for &(second_name, second_op, second_row) in &cases {
                    let mut selected = members(ids, initial);
                    if seed_stale {
                        selected.insert(stale);
                    }
                    let expected_first = members(ids, first_row[initial]);
                    let changed_first = selected != expected_first;
                    assert_eq!(
                        filter.apply_operation(&project.cad_scene, &mut selected, first_op),
                        changed_first,
                        "first changed: {initial} {seed_stale} {first_name}"
                    );
                    assert_eq!(
                        selected, expected_first,
                        "first set: {initial} {seed_stale} {first_name}"
                    );

                    let expected_second = members(ids, second_row[first_row[initial]]);
                    let changed_second = expected_first != expected_second;
                    assert_eq!(
                        filter.apply_operation(&project.cad_scene, &mut selected, second_op),
                        changed_second,
                        "second changed: {initial} {seed_stale} {first_name} -> {second_name}"
                    );
                    assert_eq!(
                        selected, expected_second,
                        "second set: {initial} {seed_stale} {first_name} -> {second_name}"
                    );
                }
            }
        }
    }
    assert_eq!(project, before, "selection must not mutate the project");
}
