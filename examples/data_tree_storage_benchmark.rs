//! Isolated path/branch storage benchmark. No graph, matching, or geometry work.
//! cargo build --locked --release --example data_tree_storage_benchmark
//! cargo run --locked --release --example data_tree_storage_benchmark -- all 100000 4
//! Use one mode per process with an OS RSS tool for memory comparisons.
use nodes::data_tree::{path_text, validate_path, validate_topology};
use nodes::model::{MAX_ITEMS, MAX_TOTAL_WEIGHT, Tree, Value};
use std::collections::{BTreeMap, HashMap};
use std::hint::black_box;
use std::mem::size_of;
use std::time::{Duration, Instant};

type Branches = BTreeMap<Vec<u32>, Vec<Value>>;
type BoxedBranches = BTreeMap<Box<[u32]>, Vec<Value>>;
type HashBranches = HashMap<Vec<u32>, Vec<Value>>;
type SortedBranches = Vec<(Vec<u32>, Vec<Value>)>;

const MODES: [&str; 6] = ["old", "borrowed", "entry", "boxed", "hash", "sorted"];
const SAMPLES: usize = 5;

enum Storage {
    Btree(Branches),
    Boxed(BoxedBranches),
    Hash(HashBranches),
    Sorted(SortedBranches),
}

fn path(index: usize, depth: usize) -> Vec<u32> {
    // Shared prefixes expose the cost of comparisons at different depths.
    let mut p = vec![7; depth];
    p[depth - 1] = index as u32;
    p
}

fn order(n: usize) -> Vec<usize> {
    let mut indices: Vec<_> = (0..n).collect();
    let mut seed = 0x7c4a_19d2u64;
    for i in (1..n).rev() {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        indices.swap(i, (seed >> 32) as usize % (i + 1));
    }
    indices
}

fn payload(index: usize, pass: usize) -> Option<Value> {
    if pass == 0 || index.is_multiple_of(3) {
        None
    } else {
        Some(Value::Number((index + pass) as f64))
    }
}

fn expected_len(index: usize) -> usize {
    if index.is_multiple_of(3) { 0 } else { 2 }
}

fn build(mode: &str, keys: &[Vec<u32>], order: &[usize]) -> Storage {
    match mode {
        "boxed" => {
            let mut map = BoxedBranches::new();
            for pass in 0..3 {
                for &i in order {
                    let key = keys[i].as_slice();
                    let value = payload(i, pass);
                    if let Some(branch) = map.get_mut(key) {
                        branch.extend(value);
                    } else {
                        map.insert(key.to_vec().into_boxed_slice(), value.into_iter().collect());
                    }
                }
            }
            Storage::Boxed(map)
        }
        "hash" => {
            let mut map = HashBranches::with_capacity(order.len());
            for pass in 0..3 {
                for &i in order {
                    let key = keys[i].as_slice();
                    let value = payload(i, pass);
                    if let Some(branch) = map.get_mut(key) {
                        branch.extend(value);
                    } else {
                        map.insert(key.to_vec(), value.into_iter().collect());
                    }
                }
            }
            Storage::Hash(map)
        }
        "sorted" => {
            // Read-mostly bulk-build candidate, not incremental insertion.
            let mut entries: SortedBranches = order
                .iter()
                .map(|&i| {
                    let items = (0..3).filter_map(|pass| payload(i, pass)).collect();
                    (keys[i].clone(), items)
                })
                .collect();
            entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            Storage::Sorted(entries)
        }
        _ => {
            let mut map = Branches::new();
            for pass in 0..3 {
                for &i in order {
                    let key = keys[i].as_slice();
                    let value = payload(i, pass);
                    if mode == "entry" {
                        // Entry trades one traversal for an owned key on hits.
                        map.entry(key.to_vec()).or_default().extend(value);
                    } else {
                        let at_capacity = map.len() >= order.len();
                        if mode == "old" {
                            // Same preflight shape as the original Builder:
                            // contains_key followed by a separate get_mut.
                            let new = !map.contains_key(key);
                            assert!(!at_capacity || !new);
                            let branch = map.get_mut(key);
                            if let Some(branch) = branch {
                                branch.extend(value);
                            } else {
                                map.insert(key.to_vec(), value.into_iter().collect());
                            }
                        } else {
                            let branch = map.get_mut(key);
                            assert!(!at_capacity || branch.is_some());
                            if let Some(branch) = branch {
                                branch.extend(value);
                            } else {
                                map.insert(key.to_vec(), value.into_iter().collect());
                            }
                        }
                    }
                }
            }
            Storage::Btree(map)
        }
    }
}

impl Storage {
    fn get(&self, key: &[u32]) -> Option<&[Value]> {
        match self {
            Self::Btree(m) => m.get(key).map(Vec::as_slice),
            Self::Boxed(m) => m.get(key).map(Vec::as_slice),
            Self::Hash(m) => m.get(key).map(Vec::as_slice),
            Self::Sorted(v) => v
                .binary_search_by(|(p, _)| p.as_slice().cmp(key))
                .ok()
                .map(|i| v[i].1.as_slice()),
        }
    }

    fn ordered_checksum(&self) -> u64 {
        fn fold(sum: u64, path: &[u32], count: usize) -> u64 {
            sum.wrapping_mul(31)
                .wrapping_add(u64::from(path.last().copied().unwrap_or(0)))
                .wrapping_add(count as u64)
        }
        match self {
            Self::Btree(m) => m.iter().fold(0, |s, (p, v)| fold(s, p, v.len())),
            Self::Boxed(m) => m.iter().fold(0, |s, (p, v)| fold(s, p, v.len())),
            Self::Sorted(v) => v.iter().fold(0, |s, (p, v)| fold(s, p, v.len())),
            Self::Hash(m) => {
                // Hash storage cannot expose GH's sorted order directly.
                let mut entries: Vec<_> = m.iter().collect();
                entries.sort_unstable_by_key(|entry| entry.0);
                entries.iter().fold(0, |s, (p, v)| fold(s, p, v.len()))
            }
        }
    }

    fn check(&self, keys: &[Vec<u32>], n: usize) {
        for (i, key) in keys.iter().enumerate() {
            let actual = self.get(key);
            if i >= n {
                assert!(actual.is_none());
            } else {
                let expected: Vec<_> = (0..3).filter_map(|pass| payload(i, pass)).collect();
                assert_eq!(actual, Some(expected.as_slice()));
            }
        }
        let expected = (0..n).fold(0u64, |s, i| {
            s.wrapping_mul(31)
                .wrapping_add(i as u64)
                .wrapping_add(expected_len(i) as u64)
        });
        assert_eq!(self.ordered_checksum(), expected);
    }
}

fn median_ms(mut samples: [Duration; SAMPLES]) -> f64 {
    samples.sort_unstable();
    samples[SAMPLES / 2].as_secs_f64() * 1000.0
}

fn compare(mode: &str, keys: &[Vec<u32>], order: &[usize]) {
    let n = order.len();
    let mut build_samples = [Duration::ZERO; SAMPLES];
    let mut lookup_samples = [Duration::ZERO; SAMPLES];
    let mut scan_samples = [Duration::ZERO; SAMPLES];
    for sample in 0..SAMPLES {
        let start = Instant::now();
        let storage = black_box(build(mode, keys, order));
        build_samples[sample] = start.elapsed();
        if sample == 0 {
            storage.check(keys, n);
        }

        // Same shuffled sequence: one hit and one miss per iteration.
        let start = Instant::now();
        let mut found = 0usize;
        for &i in order {
            found += usize::from(black_box(storage.get(black_box(&keys[i]))).is_some());
            found += usize::from(black_box(storage.get(black_box(&keys[n + i]))).is_some());
        }
        lookup_samples[sample] = start.elapsed();
        assert_eq!(found, n);

        let start = Instant::now();
        black_box(storage.ordered_checksum());
        scan_samples[sample] = start.elapsed();
    }
    let key_bytes = if mode == "boxed" {
        size_of::<Box<[u32]>>()
    } else {
        size_of::<Vec<u32>>()
    };
    println!(
        "{mode}: build_ms={:.3} lookup_ms={:.3} ordered_scan_ms={:.3} key_header_bytes={} \
         lookup_calls={} build_calls={} samples={SAMPLES}",
        median_ms(build_samples),
        median_ms(lookup_samples),
        median_ms(scan_samples),
        key_bytes,
        2 * n,
        if mode == "sorted" { n } else { 3 * n },
    );
}

fn legacy_validate(tree: &Tree) -> Result<(), String> {
    if tree.branches.len() > MAX_ITEMS || tree.item_count() > MAX_ITEMS {
        return Err("データツリーが容量の上限を超えました。".into());
    }
    if tree.weight() > MAX_TOTAL_WEIGHT / 2 {
        return Err("データツリーが容量の上限を超えました。".into());
    }
    for path in tree.branches.keys() {
        validate_path(path)?;
    }
    Ok(())
}

fn legacy_text(path: &[u32]) -> String {
    format!(
        "{{{}}}",
        path.iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(";")
    )
}

fn compare_validation(keys: &[Vec<u32>], n: usize) {
    let tree = Tree {
        branches: keys[..n.min(MAX_ITEMS)]
            .iter()
            .map(|p| (p.clone(), vec![]))
            .collect(),
    };
    for (name, check) in [
        ("old", legacy_validate as fn(&Tree) -> Result<(), String>),
        ("fused", validate_topology),
    ] {
        let mut samples = [Duration::ZERO; SAMPLES];
        for sample in &mut samples {
            let start = Instant::now();
            for _ in 0..20 {
                assert!(black_box(check(black_box(&tree))).is_ok());
            }
            *sample = start.elapsed();
        }
        println!(
            "validation_{name}: branches={} runs=20 median_ms={:.3}",
            tree.branches.len(),
            median_ms(samples)
        );
    }
    for (name, format) in [
        ("old", legacy_text as fn(&[u32]) -> String),
        ("direct", path_text),
    ] {
        let mut samples = [Duration::ZERO; SAMPLES];
        for sample in &mut samples {
            let start = Instant::now();
            for key in &keys[..n] {
                black_box(format(black_box(key)));
            }
            *sample = start.elapsed();
        }
        println!(
            "path_text_{name}: paths={n} median_ms={:.3}",
            median_ms(samples)
        );
    }
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map_or("all", String::as_str);
    let parse = |i: usize, default: usize| {
        args.get(i).map_or(Ok(default), |s| {
            s.parse::<usize>().map_err(|e| e.to_string())
        })
    };
    let n = parse(1, 100_000)?;
    let depth = parse(2, 4)?;
    if n == 0 || n > 1_000_000 || !(1..=32).contains(&depth) {
        return Err("expected 1..=1000000 branches and depth 1..=32".into());
    }
    if mode != "all" && mode != "validation" && mode != "fixture" && !MODES.contains(&mode) {
        return Err(
            "mode: all | old | borrowed | entry | boxed | hash | sorted | validation | fixture"
                .into(),
        );
    }
    let layout = args.get(3).map_or("shuffled", String::as_str);
    let keys: Vec<_> = (0..2 * n).map(|i| path(i, depth)).collect();
    let order = match layout {
        "shuffled" => order(n),
        "ascending" => (0..n).collect(),
        _ => return Err("layout: shuffled | ascending".into()),
    };
    println!("branches={n} depth={depth} layout={layout} (raw storage; evaluator cap={MAX_ITEMS})");
    if mode == "fixture" {
        // The same fixture-only process is a reference for external RSS tools.
        black_box((&keys, &order));
        return Ok(());
    }
    if mode == "all" {
        for strategy in MODES {
            compare(strategy, &keys, &order);
        }
        compare_validation(&keys, n);
    } else if mode == "validation" {
        compare_validation(&keys, n);
    } else {
        compare(mode, &keys, &order);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_storage_candidates_preserve_order_payloads_and_missing_paths() {
        let n = 257;
        for depth in [1, 4, 32] {
            let keys: Vec<_> = (0..2 * n).map(|i| path(i, depth)).collect();
            let order = order(n);
            for mode in MODES {
                build(mode, &keys, &order).check(&keys, n);
            }
        }
    }
}
