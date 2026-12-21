//! Matching order, borrowed-value identity and reproducible performance fixtures.
use nodes::data_tree::{ItemMatches, MatchMode, match_branches, match_reference};
use nodes::model::{MAX_ITEMS, Tree, Value};
use std::hint::black_box;
use std::time::Instant;

fn inputs(lengths: &[usize]) -> Vec<Vec<Value>> {
    lengths
        .iter()
        .enumerate()
        .map(|(port, &len)| {
            (0..len)
                .map(|i| Value::Number((port * MAX_ITEMS + i) as f64))
                .collect()
        })
        .collect()
}

fn check_case(lengths: &[usize], mode: MatchMode) {
    let data = inputs(lengths);
    let lists: Vec<_> = data.iter().map(Vec::as_slice).collect();
    let count = if lengths.is_empty() || lengths.contains(&0) {
        0
    } else {
        match mode {
            MatchMode::Shortest => *lengths.iter().min().unwrap(),
            MatchMode::Longest => *lengths.iter().max().unwrap(),
            MatchMode::Cross => lengths.iter().product(),
        }
    };
    let mut matches = ItemMatches::new(&lists, mode, MAX_ITEMS).unwrap();
    assert_eq!(matches.cardinality(), count);
    let mut first = Vec::with_capacity(lists.len());
    let mut second = Vec::with_capacity(lists.len());
    let first_capacity = first.capacity();
    let second_capacity = second.capacity();

    for i in 0..count {
        // Alternate buffers and the allocating Iterator interface: the cursor
        // must never depend on what was in the previous caller-owned buffer.
        let owned;
        let actual = match i % 3 {
            0 => {
                assert!(matches.next_into(&mut first));
                first.as_slice()
            }
            1 => {
                owned = matches.next().unwrap();
                owned.as_slice()
            }
            _ => {
                assert!(matches.next_into(&mut second));
                second.as_slice()
            }
        };
        assert_eq!(actual.len(), lists.len());
        for (port, (list, &got)) in lists.iter().zip(actual).enumerate() {
            // Independent random-access oracle: use positional strides rather
            // than the production carry cursor.
            let expected_index = match mode {
                MatchMode::Shortest => i,
                MatchMode::Longest => i.min(list.len() - 1),
                MatchMode::Cross => {
                    let stride: usize = lengths[port + 1..].iter().product();
                    (i / stride) % list.len()
                }
            };
            assert!(std::ptr::eq(got, &list[expected_index]));
        }
    }
    assert!(!matches.next_into(&mut first));
    assert!(first.is_empty());
    assert!(matches.next().is_none());
    assert!(!matches.next_into(&mut second));
    assert!(second.is_empty());
    assert_eq!(first.capacity(), first_capacity);
    assert_eq!(second.capacity(), second_capacity);
}

#[test]
fn matching_cursor_mixed_interfaces_and_borrowed_identity() {
    for a in 0..=4 {
        for b in 0..=4 {
            for c in 0..=4 {
                for mode in [MatchMode::Shortest, MatchMode::Longest, MatchMode::Cross] {
                    check_case(&[a, b, c], mode);
                }
            }
        }
    }
    for mode in [MatchMode::Shortest, MatchMode::Longest, MatchMode::Cross] {
        check_case(&[], mode);
        check_case(&[1], mode);
        check_case(&[17], mode);
        check_case(&[128, 128], mode);
        let mut wide = [1; 64];
        wide[0] = 2;
        wide[17] = 3;
        wide[63] = 4;
        check_case(&wide, mode);
    }
    let data = inputs(&[128, 128]);
    let lists: Vec<_> = data.iter().map(Vec::as_slice).collect();
    assert!(ItemMatches::new(&lists, MatchMode::Cross, 128 * 128 - 1).is_err());
    let data = inputs(&[2; 64]);
    let lists: Vec<_> = data.iter().map(Vec::as_slice).collect();
    assert!(ItemMatches::new(&lists, MatchMode::Cross, MAX_ITEMS).is_err());
}

fn sparse_inputs() -> [Tree; 2] {
    let master = Tree {
        branches: (0..10_000u32)
            .rev()
            .map(|i| {
                let values = if i % 7 == 0 {
                    vec![]
                } else {
                    vec![Value::Number(f64::from(i))]
                };
                (vec![i * 2, 1], values)
            })
            .collect(),
    };
    let shorter = Tree {
        branches: [
            (vec![9], vec![Value::Number(-1.)]),
            (vec![100], vec![Value::Number(-2.)]),
        ]
        .into(),
    };
    [master, shorter]
}

#[test]
fn ten_thousand_sparse_branches_preserve_paths_and_borrows() {
    let trees = sparse_inputs();
    let matched = match_branches(&trees).unwrap();
    assert_eq!(matched.len(), 10_000);
    for (i, (m, (path, values))) in matched.iter().zip(&trees[0].branches).enumerate() {
        let expected = &trees[1].branches[&vec![if i == 0 { 9 } else { 100 }]];
        assert_eq!(&m.path, path);
        assert_eq!(m.lists.len(), 2);
        assert!(std::ptr::eq(m.lists[0], values.as_slice()));
        assert!(std::ptr::eq(m.lists[1], expected.as_slice()));
    }
    for mode in [MatchMode::Shortest, MatchMode::Longest, MatchMode::Cross] {
        let output = match_reference(&trees, mode, &|| false).unwrap();
        assert_eq!(output[0], trees[0]);
        assert_eq!(output[1].branches.len(), 10_000);
        for (i, (path, source)) in trees[0].branches.iter().enumerate() {
            let actual = &output[1].branches[path];
            if source.is_empty() {
                assert!(actual.is_empty());
            } else {
                assert_eq!(
                    actual.as_slice(),
                    [Value::Number(if i == 0 { -1. } else { -2. })]
                );
            }
        }
    }
}

fn measure(label: &str, mut operation: impl FnMut()) {
    operation();
    let mut samples = Vec::with_capacity(11);
    for _ in 0..11 {
        let start = Instant::now();
        for _ in 0..10 {
            operation();
        }
        samples.push(start.elapsed() / 10);
    }
    samples.sort_unstable();
    eprintln!("{label}: median={:?}, max={:?}", samples[5], samples[10]);
}

#[test]
#[ignore = "manual paired release measurement; no wall-time gate"]
fn matching_release_fixture() {
    for (label, lengths, mode) in [
        ("shortest-8k", vec![8192, 16384], MatchMode::Shortest),
        ("longest-16k", vec![1, 16384], MatchMode::Longest),
        ("cross-2d", vec![128, 128], MatchMode::Cross),
        ("cross-4d", vec![8, 8, 16, 16], MatchMode::Cross),
        (
            "cross-singletons",
            vec![128, 1, 128, 1, 1, 1],
            MatchMode::Cross,
        ),
    ] {
        let data = inputs(&lengths);
        let lists: Vec<_> = data.iter().map(Vec::as_slice).collect();
        let count = ItemMatches::new(&lists, mode, MAX_ITEMS)
            .unwrap()
            .cardinality();
        eprintln!("{label}: {count} tuples, {} ports", lists.len());
        let mut args = Vec::with_capacity(lists.len());
        measure(label, || {
            let mut matches = ItemMatches::new(black_box(&lists), mode, MAX_ITEMS).unwrap();
            let mut seen = 0;
            while matches.next_into(&mut args) {
                let _ = black_box(&args);
                seen += 1;
            }
            assert_eq!(seen, count);
        });
    }
    let trees = sparse_inputs();
    measure("branches-10k", || {
        let matched = match_branches(black_box(&trees)).unwrap();
        assert_eq!(matched.len(), 10_000);
        let _ = black_box(matched);
    });
    measure("reference-10k", || {
        let expanded = match_reference(black_box(&trees), MatchMode::Cross, &|| false).unwrap();
        assert_eq!(expanded[0], trees[0]);
        let _ = black_box(expanded);
    });
}
