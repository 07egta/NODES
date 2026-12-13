//! Independent map-based oracles for Data Tree operations whose output map is
//! now bulk-built from ascending paths. Mixed-depth, colliding, empty and
//! descending shapes must give exactly the same paths, order and values.
use nodes::data_tree as dt;
use nodes::model::{Tree, Value};
use std::collections::BTreeMap;

type Map = BTreeMap<Vec<u32>, Vec<Value>>;

fn n(x: f64) -> Value {
    Value::Number(x)
}

fn shapes() -> Vec<Tree> {
    let uniform: Map = (0..300u32)
        .map(|b| {
            (
                vec![2, b],
                (0..b % 4).map(|i| n(f64::from(b * 10 + i))).collect(),
            )
        })
        .collect();
    let mixed: Map = [
        (vec![0], vec![n(1.), n(2.), n(3.)]),
        (vec![0, 0], vec![n(4.)]),
        (vec![0, 1], vec![]),
        (vec![0, 1, 0], vec![n(-0.0), n(5.)]),
        (vec![1], vec![]),
        (vec![1, 2], vec![n(6.), n(7.)]),
        (vec![3, 0, 9], vec![n(8.)]),
    ]
    .into();
    let single: Map = [(vec![5], (0..40).map(|i| n(f64::from(i))).collect())].into();
    vec![
        Tree { branches: uniform },
        Tree { branches: mixed },
        Tree { branches: single },
        Tree::default(),
    ]
}

fn graft_oracle(tree: &Tree) -> Map {
    let mut out = Map::new();
    for (path, values) in &tree.branches {
        if values.is_empty() {
            out.entry(path.clone()).or_default();
        }
        for (i, value) in values.iter().enumerate() {
            let mut child = path.clone();
            child.push(i as u32);
            out.entry(child).or_default().push(value.clone());
        }
    }
    out
}

fn remap_oracle(tree: &Tree, f: impl Fn(&[u32]) -> Vec<u32>) -> Map {
    let mut out = Map::new();
    for (path, values) in &tree.branches {
        out.entry(f(path))
            .or_default()
            .extend(values.iter().cloned());
    }
    out
}

fn partition_oracle(tree: &Tree, size: usize) -> Map {
    let mut out = Map::new();
    for (path, values) in &tree.branches {
        if values.is_empty() {
            out.entry(path.clone()).or_default();
            continue;
        }
        let mut index = 0u32;
        for chunk in values.chunks(size) {
            let mut child = path.clone();
            child.push(index);
            while tree.branches.get(&child).is_some_and(Vec::is_empty) {
                index += 1;
                *child.last_mut().unwrap() = index;
            }
            out.entry(child).or_default().extend(chunk.iter().cloned());
            index += 1;
        }
    }
    out
}

#[test]
fn builder_backed_operations_match_map_oracles() {
    let trees = shapes();
    for tree in &trees {
        assert_eq!(dt::graft(tree).unwrap().branches, graft_oracle(tree));
        assert_eq!(
            dt::prune_empty(tree).unwrap().branches,
            tree.branches
                .iter()
                .filter(|(_, v)| !v.is_empty())
                .map(|(p, v)| (p.clone(), v.clone()))
                .collect::<Map>()
        );
        for size in [1, 2, 7] {
            assert_eq!(
                dt::partition(tree, size).unwrap().branches,
                partition_oracle(tree, size)
            );
        }
        let min_depth = tree.branches.keys().map(Vec::len).min().unwrap_or(1);
        for offset in 0..min_depth as i32 {
            let k = offset as usize;
            assert_eq!(
                dt::shift_paths(tree, offset).unwrap().branches,
                remap_oracle(tree, |p| p[k..].to_vec())
            );
            assert_eq!(
                dt::shift_paths(tree, -offset).unwrap().branches,
                remap_oracle(tree, |p| p[..p.len() - k].to_vec())
            );
        }
        // Reversing the path order makes every destination path descend.
        let mirrored = remap_oracle(tree, |p| p.iter().rev().copied().collect());
        if tree.branches.keys().all(|p| p.len() == 3) || tree.branches.keys().all(|p| p.len() == 2)
        {
            let rule = if tree.branches.keys().all(|p| p.len() == 2) {
                "{A;B}->{B;A}"
            } else {
                "{A;B;C}->{C;B;A}"
            };
            assert_eq!(dt::path_mapper(tree, rule).unwrap().branches, mirrored);
        }
    }

    // Merge and Entwine across shapes (merge collides, entwine never does).
    let mut merged = Map::new();
    let mut entwined = Map::new();
    for (i, tree) in trees.iter().enumerate() {
        for (path, values) in &tree.branches {
            merged
                .entry(path.clone())
                .or_default()
                .extend(values.iter().cloned());
            let mut prefixed = vec![i as u32];
            prefixed.extend_from_slice(path);
            entwined
                .entry(prefixed)
                .or_default()
                .extend(values.iter().cloned());
        }
    }
    assert_eq!(dt::merge(&trees).unwrap().branches, merged);
    assert_eq!(dt::entwine(&trees).unwrap().branches, entwined);
    let reversed: Vec<Tree> = trees.iter().rev().cloned().collect();
    let mut merged_rev = Map::new();
    for tree in &reversed {
        for (path, values) in &tree.branches {
            merged_rev
                .entry(path.clone())
                .or_default()
                .extend(values.iter().cloned());
        }
    }
    assert_eq!(dt::merge(&reversed).unwrap().branches, merged_rev);
}

#[test]
fn bulk_built_unflatten_flip_and_matching_keep_paths_and_items() {
    let trees = shapes();
    let guide = &trees[0];
    let data = dt::flatten(guide).unwrap();
    let rebuilt = dt::unflatten(&data, guide).unwrap();
    assert_eq!(rebuilt, *guide);

    let rows: Map = (0..5u32)
        .map(|r| {
            (
                vec![4, r],
                (0..6).map(|c| n(f64::from(r * 6 + c))).collect(),
            )
        })
        .collect();
    let flipped = dt::flip_matrix(&Tree {
        branches: rows.clone(),
    })
    .unwrap();
    let mut expected = Map::new();
    for c in 0..6u32 {
        expected.insert(
            vec![4, c],
            (0..5).map(|r| n(f64::from(r * 6 + c))).collect(),
        );
    }
    assert_eq!(flipped.branches, expected);
    assert_eq!(dt::flip_matrix(&flipped).unwrap().branches, rows);

    // Matched streams: every output has the master's paths plus extensions.
    let a = &trees[0];
    let b = &trees[1];
    for mode in [
        dt::MatchMode::Longest,
        dt::MatchMode::Shortest,
        dt::MatchMode::Cross,
    ] {
        let pair = [a.clone(), b.clone()];
        let out = dt::match_reference(&pair, mode, &|| false).unwrap();
        let matches = dt::match_branches(&pair).unwrap();
        for stream in &out {
            assert_eq!(stream.branches.len(), matches.len());
            for (m, (path, _)) in matches.iter().zip(&stream.branches) {
                assert_eq!(&m.path, path);
            }
        }
    }
}

/// Small deterministic xorshift generator: no new dependencies.
struct Rng(u64);
impl Rng {
    fn next(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % u64::from(n.max(1))) as u32
    }
}

/// Mixed-depth trees with small index ranges, so that graft/partition children
/// collide with existing paths, explicit empty branches occur and later
/// branches sort before earlier outputs (the descending/map path).
fn random_tree(rng: &mut Rng, max_branches: u32, max_depth: u32) -> Tree {
    let mut branches = Map::new();
    let wide = rng.next(2) == 0;
    for _ in 0..rng.next(max_branches) + 1 {
        let depth = rng.next(max_depth) + 1;
        let range = if wide { 40 } else { 3 };
        let path: Vec<u32> = (0..depth).map(|_| rng.next(range)).collect();
        let len = if rng.next(5) == 0 { 0 } else { rng.next(6) };
        let base = f64::from(rng.next(1000));
        branches.insert(path, (0..len).map(|i| n(base + f64::from(i))).collect());
    }
    Tree { branches }
}

fn trim_oracle(tree: &Tree, levels: usize) -> Map {
    remap_oracle(tree, |p| {
        p[..p.len().saturating_sub(levels).max(1)].to_vec()
    })
}

fn unflatten_oracle(data: &Tree, guide: &Tree) -> Map {
    let mut items = data.branches.values().flatten().cloned();
    guide
        .branches
        .iter()
        .map(|(path, values)| (path.clone(), items.by_ref().take(values.len()).collect()))
        .collect()
}

#[test]
fn randomized_trees_keep_the_map_built_paths_order_and_items() {
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    for case in 0..400 {
        let tree = random_tree(&mut rng, if case % 4 == 0 { 60 } else { 12 }, 4);
        let ctx = format!(
            "case {case}: {:?}",
            tree.branches.keys().collect::<Vec<_>>()
        );
        assert_eq!(
            dt::graft(&tree).unwrap().branches,
            graft_oracle(&tree),
            "{ctx}"
        );
        for size in [1, 2, 3] {
            assert_eq!(
                dt::partition(&tree, size).unwrap().branches,
                partition_oracle(&tree, size),
                "{ctx} size {size}"
            );
        }
        for levels in [1, 2, 3] {
            assert_eq!(
                dt::trim(&tree, levels).unwrap().branches,
                trim_oracle(&tree, levels),
                "{ctx} trim {levels}"
            );
        }
        let min_depth = tree.branches.keys().map(Vec::len).min().unwrap();
        for k in 0..=min_depth {
            let up = dt::shift_paths(&tree, k as i32);
            let down = dt::shift_paths(&tree, -(k as i32));
            if k >= min_depth && k > 0 {
                assert!(up.is_err() && down.is_err(), "{ctx} shift {k}");
            } else {
                assert_eq!(
                    up.unwrap().branches,
                    remap_oracle(&tree, |p| p[k..].to_vec())
                );
                assert_eq!(
                    down.unwrap().branches,
                    remap_oracle(&tree, |p| p[..p.len() - k].to_vec())
                );
            }
        }
        assert_eq!(
            dt::prune_empty(&tree).unwrap().branches,
            tree.branches
                .iter()
                .filter(|(_, v)| !v.is_empty())
                .map(|(p, v)| (p.clone(), v.clone()))
                .collect::<Map>(),
            "{ctx}"
        );

        // Unflatten against itself and against a random guide of equal size.
        let flat = dt::flatten(&tree).unwrap();
        assert_eq!(dt::unflatten(&flat, &tree).unwrap(), tree, "{ctx}");
        let mut guide = random_tree(&mut rng, 12, 3);
        let total = tree.item_count();
        let mut left = total;
        for values in guide.branches.values_mut() {
            let take = values.len().min(left);
            values.truncate(take);
            left -= take;
        }
        if left > 0 {
            guide.branches.insert(vec![99], vec![n(0.); left]);
        }
        assert_eq!(
            dt::unflatten(&tree, &guide).unwrap().branches,
            unflatten_oracle(&tree, &guide),
            "{ctx}"
        );

        // Merge collides in input order; Entwine prefixes never collide.
        let others: Vec<Tree> = (0..rng.next(3) + 1)
            .map(|_| random_tree(&mut rng, 10, 3))
            .chain([tree.clone()])
            .collect();
        let mut merged = Map::new();
        let mut entwined = Map::new();
        for (i, t) in others.iter().enumerate() {
            for (path, values) in &t.branches {
                merged
                    .entry(path.clone())
                    .or_default()
                    .extend(values.iter().cloned());
                let mut prefixed = vec![i as u32];
                prefixed.extend_from_slice(path);
                entwined.insert(prefixed, values.clone());
            }
        }
        assert_eq!(dt::merge(&others).unwrap().branches, merged, "{ctx}");
        assert_eq!(dt::entwine(&others).unwrap().branches, entwined, "{ctx}");

        // Every matched stream has exactly the matcher's unique paths, in order.
        let pair = [tree.clone(), others[0].clone()];
        let paths: Vec<Vec<u32>> = dt::match_branches(&pair)
            .unwrap()
            .into_iter()
            .map(|m| m.path)
            .collect();
        for mode in [
            dt::MatchMode::Longest,
            dt::MatchMode::Shortest,
            dt::MatchMode::Cross,
        ] {
            for stream in dt::match_reference(&pair, mode, &|| false).unwrap() {
                let keys: Vec<_> = stream.branches.keys().cloned().collect();
                assert_eq!(keys, paths, "{ctx}");
            }
        }
    }
}
