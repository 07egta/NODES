use nodes::data_tree::{self, MAX_DEPTH, Slot};
use nodes::model::{Graph, MAX_ITEMS, NodeKind, Tree, Value};
use nodes::path_null::{
    MAX_REPLACEMENT_RULES, clean_tree, construct_path, construct_paths, null_flags, path_compare,
    replace_nulls_in_branch, replace_paths, slot_at,
};
use nodes::persistence::{Project, decode_project, encode_normal_copy};
use std::cell::Cell;
use std::collections::BTreeMap;

fn numbers(branches: &[(&[u32], &[f64])]) -> Tree {
    Tree {
        branches: branches
            .iter()
            .map(|(path, items)| {
                (
                    path.to_vec(),
                    items.iter().copied().map(Value::Number).collect(),
                )
            })
            .collect(),
    }
}

#[test]
fn construct_retains_empty_and_missing_branches_and_checks_every_index() {
    let input = numbers(&[
        (&[0], &[0.0, 2.0, f64::from(i32::MAX)]),
        (&[3, 9], &[]),
        (&[9], &[7.0]),
    ]);
    let output = construct_paths(&input, &|| false).unwrap();
    assert_eq!(output[&vec![0]], vec![vec![0, 2, i32::MAX as u32]]);
    assert!(output[&vec![3, 9]].is_empty());
    assert!(!output.contains_key(&vec![3]));
    assert_eq!(output[&vec![9]], vec![vec![7]]);
    assert!(
        construct_paths(&Tree::default(), &|| false)
            .unwrap()
            .is_empty()
    );
    assert!(construct_path(&[]).is_err());
    for n in [
        -1.0,
        0.5,
        f64::from(i32::MAX) + 1.0,
        f64::NAN,
        f64::INFINITY,
    ] {
        assert!(construct_path(&[Value::Number(n)]).is_err());
    }
    assert!(construct_path(&[Value::Point([0.0; 3])]).is_err());
    assert_eq!(
        construct_path(&vec![Value::Number(0.0); MAX_DEPTH]).unwrap(),
        vec![0; MAX_DEPTH]
    );
    assert!(construct_path(&vec![Value::Number(0.0); MAX_DEPTH + 1]).is_err());
}

#[test]
fn path_compare_uses_gh1_path_masks_not_equality_or_legacy_depth() {
    // David Rutten's public explanation: * zero/more, ? exactly one.
    for (path, mask, expected) in [
        (&[0, 1, 2][..], "{?;?;?}", true),
        (&[0, 1, 2], "{?;?;2}", true),
        (&[0, 1, 2], "{?;?}", false),
        (&[2], "{*;2}", true),
        (&[0, 0, 2], "{*;2}", true),
        (&[0, 2, 1], "{*;2}", false),
        (&[2], "{*;2;*}", true),
        (&[9], "{*}", true),
        (&[0, 1], "{0;1}", true),
        (&[0, 1], "{0;2}", false),
    ] {
        assert_eq!(path_compare(path, mask), Ok(expected), "{path:?} {mask}");
    }
    for mask in ["{}", "{-1}", "{1..3}", "{0}(1)", "{2147483648}"] {
        assert!(path_compare(&[0], mask).is_err(), "{mask}");
    }
    assert!(path_compare(&[], "{*}").is_err());
    assert!(path_compare(&[i32::MAX as u32 + 1], "{*}").is_err());
    assert!(path_compare(&[0], &" ".repeat(1025)).is_err());
    assert!(path_compare(&[0; MAX_DEPTH], "{*}").unwrap());
}

#[test]
fn replace_paths_is_simultaneous_and_preserves_unmatched_and_empty_branches() {
    let input = numbers(&[
        (&[0, 2], &[1.0]),
        (&[1, 0, 2], &[2.0, 3.0]),
        (&[2], &[]),
        (&[3], &[4.0]),
        (&[4], &[0.0]),
        (&[5], &[]),
    ]);
    let rules: &[(&str, &[u32])] = &[("{*;2}", &[3]), ("{3}", &[7]), ("{5}", &[8])];
    let output = replace_paths(&input, rules, &|| false).unwrap();
    let expected = numbers(&[
        (&[3], &[1.0, 2.0, 3.0]),
        (&[4], &[0.0]),
        (&[7], &[4.0]),
        (&[8], &[]),
    ]);
    assert_eq!(output, expected);
    assert_eq!(input.branches.len(), 6);
    assert_eq!(replace_paths(&input, &[], &|| false).unwrap(), input);
    let precedence: &[(&str, &[u32])] = &[("{0;?}", &[4]), ("{*;2}", &[9])];
    let output = replace_paths(&input, precedence, &|| false).unwrap();
    assert_eq!(
        output.branches[&vec![4]],
        vec![Value::Number(1.0), Value::Number(0.0)]
    );
    assert_eq!(
        output.branches[&vec![9]],
        vec![Value::Number(2.0), Value::Number(3.0)]
    );
    assert!(replace_paths(&Tree::default(), &[("{*}", &[])], &|| false).is_err());
    assert!(replace_paths(&input, &[("{*}", &[1]), ("{}", &[2])], &|| false).is_err());
    let too_many = vec![("{*}", &[1][..]); MAX_REPLACEMENT_RULES + 1];
    assert!(replace_paths(&input, &too_many, &|| false).is_err());
}

#[test]
fn remapped_topology_survives_normal_project_roundtrip() {
    let input = numbers(&[(&[1], &[0.0]), (&[2, 4], &[]), (&[7], &[3.0])]);
    let remapped = replace_paths(&input, &[("{2;?}", &[9])], &|| false).unwrap();
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Number, [0.0, 0.0]).unwrap();
    graph.bake_node(id, &remapped).unwrap();
    let project = Project::new("Path remap", graph);
    let saved = encode_normal_copy(&project).unwrap();
    let reopened = decode_project(&saved).unwrap();
    let evaluated = nodes::engine::Evaluator::default().evaluate(&reopened.graph, &|| false);
    assert_eq!(evaluated.outputs[&id].as_ref().unwrap(), &remapped);
    assert!(remapped.branches[&vec![9]].is_empty());
    assert!(!remapped.branches.contains_key(&vec![2, 4]));
}

#[derive(Debug, PartialEq, Eq)]
enum Item {
    Null,
    Invalid,
    Integer(i32),
    List(Vec<i32>),
}

fn is_null(item: &Item) -> bool {
    matches!(item, Item::Null)
}

fn is_invalid(item: &Item) -> bool {
    matches!(item, Item::Invalid)
}

#[test]
fn missing_empty_list_null_and_invalid_are_distinct() {
    let data = [
        Item::Null,
        Item::List(vec![]),
        Item::Integer(0),
        Item::Invalid,
    ];
    assert_eq!(slot_at(Some(&data), 0, is_null), Slot::Null);
    assert_eq!(slot_at(Some(&data), 1, is_null), Slot::Item(&data[1]));
    assert_eq!(slot_at(Some(&data), 2, is_null), Slot::Item(&data[2]));
    assert_eq!(slot_at(Some(&data), 3, is_null), Slot::Item(&data[3]));
    assert_eq!(slot_at(Some(&data), 4, is_null), Slot::Missing);
    assert_eq!(slot_at(Some(&[]), 0, is_null), Slot::Missing);
    assert_eq!(slot_at(None, 0, is_null), Slot::Missing);
    assert_eq!(
        null_flags(&data, is_null, &|| false).unwrap(),
        vec![true, false, false, false]
    );
    assert!(
        null_flags::<Item>(&[], is_null, &|| false)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn clean_nulls_never_conflates_empty_branches_or_invalid_payloads() {
    let data = BTreeMap::from([
        (
            vec![0],
            vec![
                Item::Null,
                Item::Integer(0),
                Item::List(vec![]),
                Item::Invalid,
            ],
        ),
        (vec![1], vec![Item::Null]),
        (vec![2, 1], vec![]),
    ]);
    for clean_invalid in [false, true] {
        for clean_empty in [false, true] {
            let out = clean_tree(
                &data,
                clean_invalid,
                clean_empty,
                is_null,
                is_invalid,
                &|| false,
            )
            .unwrap();
            let original = &data[&vec![0]];
            let mut expected = vec![&original[1], &original[2]];
            if !clean_invalid {
                expected.push(&original[3]);
            }
            assert_eq!(out[&vec![0]], expected);
            assert_eq!(out.contains_key(&vec![1]), !clean_empty);
            assert_eq!(out.contains_key(&vec![2, 1]), !clean_empty);
            if !clean_empty {
                assert!(out[&vec![1]].is_empty());
                assert!(out[&vec![2, 1]].is_empty());
            }
            assert!(!out.contains_key(&vec![2]));
        }
    }
    assert_eq!(data[&vec![1]], vec![Item::Null]);
}

#[test]
fn replacement_distinguishes_absence_from_null_and_reports_count() {
    let data = [Item::Integer(0), Item::Null, Item::Invalid, Item::Null];
    let replacements = [Item::Null, Item::Integer(8)];
    let (out, count) = replace_nulls_in_branch(&data, &replacements, is_null, &|| false).unwrap();
    assert_eq!(
        out,
        vec![&data[0], &replacements[1], &data[2], &replacements[1]]
    );
    assert_eq!(count, 2);
    let (_, count) = replace_nulls_in_branch(
        &data,
        &replacements,
        |item| is_null(item) || is_invalid(item),
        &|| false,
    )
    .unwrap();
    assert_eq!(count, 3);
    assert!(replace_nulls_in_branch(&data, &[], is_null, &|| false).is_err());
    assert!(replace_nulls_in_branch(&data, &[Item::Null], is_null, &|| false).is_err());
    assert_eq!(
        replace_nulls_in_branch(&data[..1], &[], is_null, &|| false).unwrap(),
        (vec![&data[0]], 0)
    );
    assert!(
        replace_nulls_in_branch::<Item>(&[], &[], is_null, &|| false)
            .unwrap()
            .0
            .is_empty()
    );
}

#[test]
fn operations_bound_counts_and_discard_cancelled_results() {
    let too_many = vec![None::<u32>; MAX_ITEMS + 1];
    assert!(null_flags(&too_many, Option::is_none, &|| false).is_err());
    let oversized = BTreeMap::from([(vec![0], too_many)]);
    assert!(
        clean_tree(
            &oversized,
            false,
            false,
            Option::is_none,
            |_| false,
            &|| false
        )
        .is_err()
    );
    let invalid = BTreeMap::from([(vec![], vec![Item::Null])]);
    assert!(clean_tree(&invalid, false, false, is_null, is_invalid, &|| false).is_err());

    let tree = numbers(&[(&[0], &[1.0]), (&[1], &[2.0])]);
    let polls = Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        polls.get() >= 3
    };
    assert!(construct_paths(&tree, &cancel).is_err());
    polls.set(0);
    assert!(replace_paths(&tree, &[("{*}", &[1])], &cancel).is_err());
    let items = [Item::Null, Item::Integer(0)];
    polls.set(0);
    assert!(null_flags(&items, is_null, &cancel).is_err());
    polls.set(0);
    assert!(replace_nulls_in_branch(&items, &items[1..], is_null, &cancel).is_err());
    assert!(construct_paths(&Tree::default(), &|| true).is_err());
    assert!(replace_paths(&Tree::default(), &[], &|| true).is_err());
}

#[test]
fn construct_deconstruct_roundtrip_and_reject_invalid_paths() {
    use nodes::path_null::deconstruct_path;

    for path in [vec![0], vec![2, 7], vec![0, i32::MAX as u32]] {
        let indices = deconstruct_path(&path).unwrap();
        assert_eq!(construct_path(&indices).unwrap(), path);
    }
    let deep = vec![5; MAX_DEPTH];
    assert_eq!(
        construct_path(&deconstruct_path(&deep).unwrap()).unwrap(),
        deep
    );
    assert!(deconstruct_path(&[]).is_err());
    assert!(deconstruct_path(&[i32::MAX as u32 + 1]).is_err());
    assert!(deconstruct_path(&[0; MAX_DEPTH + 1]).is_err());
}

#[test]
fn replaced_paths_compose_with_existing_tree_modifiers_and_matching() {
    let input = numbers(&[(&[4, 0], &[1.0, 2.0]), (&[4, 1], &[]), (&[4, 2], &[3.0])]);
    let replaced = replace_paths(&input, &[("{4;2}", &[4, 3])], &|| false).unwrap();
    let simple = data_tree::simplify(&replaced).unwrap();
    assert_eq!(
        simple,
        numbers(&[(&[0], &[1.0, 2.0]), (&[1], &[]), (&[3], &[3.0])])
    );
    let grafted = data_tree::graft(&simple).unwrap();
    assert_eq!(
        grafted,
        numbers(&[
            (&[0, 0], &[1.0]),
            (&[0, 1], &[2.0]),
            (&[1], &[]),
            (&[3, 0], &[3.0])
        ])
    );
    let mapped = data_tree::path_mapper(&grafted, "{A;B}->{B;A}").unwrap();
    assert_eq!(
        mapped,
        numbers(&[
            (&[0, 0], &[1.0]),
            (&[0, 3], &[3.0]),
            (&[1], &[]),
            (&[1, 0], &[2.0])
        ])
    );
    assert_eq!(
        data_tree::flatten(&mapped).unwrap(),
        numbers(&[(&[0], &[1.0, 3.0, 2.0])])
    );
    let inputs = [simple, numbers(&[(&[9], &[10.0])])];
    let matched = data_tree::match_branches(&inputs).unwrap();
    assert_eq!(matched.len(), 3);
    for (branch, expected) in matched.iter().zip([0, 1, 3]) {
        assert_eq!(branch.path, vec![expected]);
        assert_eq!(branch.lists[1], &[Value::Number(10.0)]);
    }
    assert!(matched[1].lists[0].is_empty());
}
