//! Standalone reference comparison for Graft without changing its implementation.
//! Run: cargo run --release --locked --example graft_path_boundary_bench
//! Heap request totals are not peak RSS. Release-build results are needed for
//! meaningful timings. This benchmark deliberately preserves current bounds.
use nodes::data_tree::{graft, validate_path, validate_topology};
use nodes::model::{MAX_ITEMS, MAX_TOTAL_WEIGHT, Tree, Value};
use std::collections::BTreeMap;
use std::hint::black_box;
use std::time::{Duration, Instant};

#[derive(Default)]
struct ReferenceBuilder {
    tree: Tree,
    items: usize,
    weight: usize,
}
impl ReferenceBuilder {
    fn append(&mut self, path: &[u32], items: &[Value]) -> Result<(), String> {
        validate_path(path)?;
        let new = !self.tree.branches.contains_key(path);
        if new && self.tree.branches.len() >= MAX_ITEMS {
            return Err("枝数の上限を超えました。".into());
        }
        let count = self
            .items
            .checked_add(items.len())
            .ok_or("要素数のオーバーフロー")?;
        let mut weight = self.weight;
        if new {
            weight = weight.saturating_add(path.len() + 1);
        }
        for item in items {
            weight = weight.saturating_add(item.weight());
        }
        if count > MAX_ITEMS || weight > MAX_TOTAL_WEIGHT / 2 {
            return Err("データツリーが容量の上限を超えました。".into());
        }
        if let Some(branch) = self.tree.branches.get_mut(path) {
            branch.extend_from_slice(items);
        } else {
            self.tree.branches.insert(path.to_vec(), items.to_vec());
        }
        self.items = count;
        self.weight = weight;
        Ok(())
    }
}
fn legacy_graft(tree: &Tree) -> Result<Tree, String> {
    validate_topology(tree)?;
    let mut b = ReferenceBuilder::default();
    for (path, values) in &tree.branches {
        if values.is_empty() {
            b.append(path, &[])?;
        }
        for (i, value) in values.iter().enumerate() {
            let mut p = path.clone();
            p.push(u32::try_from(i).map_err(|_| "枝番号が大きすぎます。")?);
            b.append(&p, std::slice::from_ref(value))?;
        }
    }
    Ok(b.tree)
}

fn fixture(size: usize, depth: usize) -> Tree {
    let mut path = vec![11; depth];
    path[0] = 7;
    Tree {
        branches: BTreeMap::from([(path, (0..size).map(|i| Value::Number(i as f64)).collect())]),
    }
}
fn median_nanos(mut samples: [Duration; 9]) -> u128 {
    samples.sort_unstable();
    samples[4].as_nanos()
}
fn elapsed(f: impl FnOnce() -> Tree) -> Duration {
    let start = Instant::now();
    black_box(f());
    start.elapsed()
}
fn compare(size: usize, depth: usize) {
    let input = fixture(size, depth);
    assert_eq!(legacy_graft(&input), graft(&input));
    let mut baseline = [Duration::ZERO; 9];
    let mut candidate = [Duration::ZERO; 9];
    for i in 0..9 {
        if i % 2 == 0 {
            baseline[i] = elapsed(|| legacy_graft(black_box(&input)).unwrap());
            candidate[i] = elapsed(|| graft(black_box(&input)).unwrap());
        } else {
            candidate[i] = elapsed(|| graft(black_box(&input)).unwrap());
            baseline[i] = elapsed(|| legacy_graft(black_box(&input)).unwrap());
        }
    }
    println!(
        "{size},{depth},{},{}",
        median_nanos(baseline),
        median_nanos(candidate)
    );
}
fn main() {
    println!("items,path_depth,baseline_p50_ns,current_p50_ns");
    for depth in [1, 8, 31] {
        for size in [100, 1_000, 10_000, MAX_ITEMS] {
            compare(size, depth);
        }
    }
}
