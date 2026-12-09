//! GH1 documentation-derived examples and separate NODES boundary contracts.
//! These are independent expected values, not recorded Rhino runtime results.
use nodes::data_tree::{self as dt, ItemMatches, MatchMode};
use nodes::model::{MAX_ITEMS, Tree, Value};

fn nums(values: &[f64]) -> Vec<Value> {
    values.iter().copied().map(Value::Number).collect()
}

fn tree(branches: &[(&[u32], &[f64])]) -> Tree {
    Tree {
        branches: branches
            .iter()
            .map(|(path, values)| (path.to_vec(), nums(values)))
            .collect(),
    }
}

// McNeel Essential Algorithms, chapter 2, section 2.4 and tutorial 2.4.1.
// Independent nested loops also check ordering rather than cardinality alone.
#[test]
fn documented_six_by_six_by_six_cross_product() -> Result<(), String> {
    let axis = nums(&[0., 1., 2., 3., 4., 5.]);
    let inputs = [&axis[..], &axis[..], &axis[..]];
    let mut matches = ItemMatches::new(&inputs, MatchMode::Cross, 216)?;
    assert_eq!(matches.cardinality(), 216);
    let mut buffer = Vec::new();
    for x in 0..6 {
        for y in 0..6 {
            for z in 0..6 {
                assert!(matches.next_into(&mut buffer));
                assert_eq!(
                    buffer,
                    vec![
                        &Value::Number(f64::from(x)),
                        &Value::Number(f64::from(y)),
                        &Value::Number(f64::from(z)),
                    ]
                );
            }
        }
    }
    assert!(!matches.next_into(&mut buffer));
    assert!(buffer.is_empty());
    assert!(ItemMatches::new(&inputs, MatchMode::Cross, 215).is_err());
    Ok(())
}

// McNeel chapter 2, tutorial 2.5.2 (three independent coordinate lists).
#[test]
fn documented_three_list_shortest_and_longest() -> Result<(), String> {
    let inputs = [
        tree(&[(&[0], &[1., 2.])]),
        tree(&[(&[0], &[10., 20., 30.])]),
        tree(&[(&[0], &[0.2, 0.4, 0.6, 0.9, 1.])]),
    ];
    let short = dt::match_reference(&inputs, MatchMode::Shortest, &|| false)?;
    assert_eq!(
        short,
        vec![
            tree(&[(&[0], &[1., 2.])]),
            tree(&[(&[0], &[10., 20.])]),
            tree(&[(&[0], &[0.2, 0.4])]),
        ]
    );
    let long = dt::match_reference(&inputs, MatchMode::Longest, &|| false)?;
    assert_eq!(
        long,
        vec![
            tree(&[(&[0], &[1., 2., 2., 2., 2.])]),
            tree(&[(&[0], &[10., 20., 30., 30., 30.])]),
            inputs[2].clone(),
        ]
    );
    Ok(())
}

// Exhaustive small-list property test. The oracle uses explicit loops and
// singleton padding, not the mixed-radix index code used by ItemMatches.
#[test]
fn exhaustive_three_port_matching_lengths_and_order() -> Result<(), String> {
    for a in 0..=5 {
        for b in 0..=5 {
            for c in 0..=5 {
                let lists = [a, b, c].map(|len| {
                    (0..len)
                        .map(|i| Value::Number(f64::from(i)))
                        .collect::<Vec<_>>()
                });
                let slices = lists.each_ref().map(Vec::as_slice);
                for mode in [MatchMode::Shortest, MatchMode::Longest, MatchMode::Cross] {
                    let mut expected = Vec::new();
                    if a != 0 && b != 0 && c != 0 {
                        match mode {
                            MatchMode::Shortest | MatchMode::Longest => {
                                let count = if mode == MatchMode::Shortest {
                                    a.min(b).min(c)
                                } else {
                                    a.max(b).max(c)
                                };
                                let mut padded = lists.clone();
                                for list in &mut padded {
                                    if let Some(last) = list.last().cloned() {
                                        list.resize(count as usize, last);
                                    }
                                }
                                for i in 0..count as usize {
                                    expected.push(padded.iter().map(|l| l[i].clone()).collect());
                                }
                            }
                            MatchMode::Cross => {
                                for x in &lists[0] {
                                    for y in &lists[1] {
                                        for z in &lists[2] {
                                            expected.push(vec![x.clone(), y.clone(), z.clone()]);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    let matching = ItemMatches::new(&slices, mode, MAX_ITEMS)?;
                    assert_eq!(matching.cardinality(), expected.len());
                    let actual: Vec<Vec<Value>> = matching
                        .map(|tuple| tuple.into_iter().cloned().collect())
                        .collect();
                    assert_eq!(actual, expected, "{a}/{b}/{c} {mode:?}");
                }
            }
        }
    }
    Ok(())
}

#[test]
fn sparse_path_transform_properties_and_empty_branches() -> Result<(), String> {
    // Unequal lengths, non-contiguous labels, invariant middle column.
    for seed in 0..32u32 {
        let mut input = Tree::default();
        for row in 0..7u32 {
            let len = (seed + row * 3) % 5;
            let items = (0..len)
                .map(|i| Value::Number(f64::from(100 * row + i)))
                .collect();
            input.branches.insert(vec![seed, 99, row * 2], items);
        }
        let expected: Vec<_> = input.branches.values().flatten().cloned().collect();
        let flat = dt::flatten(&input)?;
        assert_eq!(dt::branch(&flat, &[0]), Some(expected.as_slice()));
        assert_eq!(dt::unflatten(&flat, &input)?, input);
        let grafted = dt::graft(&input)?;
        assert_eq!(dt::flatten(&grafted)?, flat);
        for (path, list) in &input.branches {
            if list.is_empty() {
                assert_eq!(dt::branch(&grafted, path), Some(&[][..]));
            }
            for (i, value) in list.iter().enumerate() {
                let mut child = path.clone();
                child.push(i as u32);
                assert_eq!(
                    dt::branch(&grafted, &child),
                    Some(std::slice::from_ref(value))
                );
            }
        }
        let simple = dt::simplify(&input)?;
        assert_eq!(dt::simplify(&simple)?, simple);
        assert_eq!(dt::flatten(&simple)?, flat);
        let mapped = dt::path_mapper(&input, "{A;B;C}->{C;A;B}")?;
        assert_eq!(dt::path_mapper(&mapped, "{C;A;B}->{A;B;C}")?, input);
    }
    Ok(())
}

#[test]
fn rectangular_flip_matches_independent_column_oracle() -> Result<(), String> {
    for rows in 1..=8u32 {
        for cols in 1..=9u32 {
            let input = Tree {
                branches: (0..rows)
                    .map(|r| {
                        let row = (0..cols)
                            .map(|c| Value::Number(f64::from(100 * r + c)))
                            .collect();
                        (vec![12, r], row)
                    })
                    .collect(),
            };
            let expected = Tree {
                branches: (0..cols)
                    .map(|c| {
                        let column = (0..rows)
                            .map(|r| Value::Number(f64::from(100 * r + c)))
                            .collect();
                        (vec![12, c], column)
                    })
                    .collect(),
            };
            let flipped = dt::flip_matrix(&input)?;
            assert_eq!(flipped, expected);
            assert_eq!(dt::flip_matrix(&flipped)?, input);
        }
    }
    Ok(())
}

// NODES safety policy, deliberately NOT a GH1 equivalence test:
// GH1 fills ragged matrices with nulls; current Value cannot store null.
#[test]
fn ragged_flip_and_mixed_depth_fail_without_mutating_source() -> Result<(), String> {
    let ragged = tree(&[(&[0], &[1., 2.]), (&[1], &[]), (&[2], &[3.])]);
    let mixed = tree(&[(&[0], &[1.]), (&[1, 0], &[2.])]);
    for input in [ragged, mixed] {
        let before = input.clone();
        assert!(dt::flip_matrix(&input).is_err());
        assert_eq!(input, before);
        assert_eq!(dt::flatten(&input)?.item_count(), input.item_count());
    }
    Ok(())
}

#[test]
fn path_lookup_distinguishes_absent_empty_and_present() -> Result<(), String> {
    let input = tree(&[(&[0], &[]), (&[1, 8], &[4.]), (&[2], &[5., 6.])]);
    assert_eq!(dt::path_text(&[1, 8]), "{1;8}");
    assert_eq!(dt::branch(&input, &[0]), Some(&[][..]));
    assert_eq!(dt::branch(&input, &[1]), None);
    assert_eq!(dt::item(&input, &[1, 8], 0), Some(&Value::Number(4.)));
    assert_eq!(dt::item(&input, &[1, 8], 1), None);
    assert_eq!(dt::item(&input, &[0], 0), None);
    dt::validate_path(&[i32::MAX as u32])?;
    dt::validate_path(&[0; dt::MAX_DEPTH])?;
    assert!(dt::validate_path(&[i32::MAX as u32 + 1]).is_err());
    assert!(dt::validate_path(&[0; dt::MAX_DEPTH + 1]).is_err());
    assert!(dt::validate_path(&[]).is_err());
    Ok(())
}
