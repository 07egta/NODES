//! Large-branch performance and correctness baseline for the existing Sort List
//! adapters. This intentionally does not modify the sorting kernels (#1003),
//! grouped outputs (#1119/#1236), or graph acceptance fixture (#1268).
use nodes::gh_gaps2;
use nodes::gh_nodes;
use nodes::model::{MAX_ITEMS, NodeKind, Value};
use std::collections::BTreeMap;
use std::time::Instant;

fn keyed(values: &[Value], keys: &[Value]) -> Result<Vec<Value>, String> {
    gh_gaps2::run_list(NodeKind::SetSortByKeys, &[values, keys], &|| false)
}

fn key_only(keys: &[Value]) -> Result<Vec<Value>, String> {
    gh_nodes::run_list(NodeKind::SortList, &[keys], &|| false)
}

#[test]
fn direct_adapters_reject_nonfinite_keys_without_panicking() {
    let values = [Value::Point([0., 1., 2.]), Value::Point([3., 4., 5.])];
    for bad in [f64::NAN, -f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for keys in [
            [Value::Number(bad), Value::Number(1.)],
            [Value::Number(1.), Value::Number(bad)],
        ] {
            assert!(key_only(&keys).is_err());
            assert!(keyed(&values, &keys).is_err());
        }
    }
}

#[test]
fn direct_adapters_handle_empty_and_extreme_finite_keys() {
    assert!(key_only(&[]).unwrap().is_empty());
    assert!(keyed(&[], &[]).unwrap().is_empty());
    let one = [Value::Number(1.)];
    assert!(keyed(&[], &one).is_err());
    assert!(keyed(&one, &[]).is_err());
    assert_eq!(key_only(&one).unwrap(), one);

    // NODES' keyed numeric comparator treats both signs of zero as equal.
    // Do not freeze the historical key-only sign-bit order: #1003 owns it.
    let keys = [0., f64::MAX, -0., -f64::MAX, 0., -f64::MIN_POSITIVE]
        .map(Value::Number);
    let values = [10., 11., 12., 13., 14., 15.].map(Value::Number);
    let expected = [-f64::MAX, -f64::MIN_POSITIVE, 0., 0., 0., f64::MAX].map(Value::Number);
    assert_eq!(key_only(&keys).unwrap(), expected);
    assert_eq!(
        keyed(&values, &keys).unwrap(),
        [13., 15., 10., 12., 14., 11.].map(Value::Number)
    );
}

#[derive(Clone, Copy, Debug)]
enum Pattern {
    Ascending,
    Descending,
    AllEqual,
    FewKeys,
    Mixed,
}

fn input_keys(n: usize, pattern: Pattern) -> Vec<i32> {
    let mut state = 0x9e37_79b9u32;
    (0..n)
        .map(|i| match pattern {
            Pattern::Ascending => i as i32,
            Pattern::Descending => (n - 1 - i) as i32,
            Pattern::AllEqual => 0,
            Pattern::FewKeys => (i % 17) as i32 - 8,
            Pattern::Mixed => {
                // Fixed xorshift32 sequence; not dependent on external RNG.
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state % (n as u32)) as i32 - (n / 2) as i32
            }
        })
        .collect()
}

fn report(label: &str, pattern: Pattern, n: usize, samples: &mut [u128]) {
    samples.sort_unstable();
    println!(
        "sort_list_scale,{label},{pattern:?},{n},{},{},{}",
        samples.len(),
        samples[samples.len() / 2],
        samples[samples.len() - 1]
    );
}

#[test]
fn sort_list_large_branch_timings_and_correspondence() {
    // Inputs, expected output generation and result validation are outside
    // the measured interval. Each invocation includes output allocation.
    // No machine-dependent timing assertions. Use --nocapture to collect.
    println!("adapter,pattern,n,samples,median_ns,max_ns");
    for n in [1024, MAX_ITEMS] {
        for pattern in [
            Pattern::Ascending,
            Pattern::Descending,
            Pattern::AllEqual,
            Pattern::FewKeys,
            Pattern::Mixed,
        ] {
            let raw = input_keys(n, pattern);
            let keys: Vec<_> = raw.iter().map(|&k| Value::Number(f64::from(k))).collect();
            let values: Vec<_> = (0..n)
                .map(|i| Value::Point([i as f64, -(i as f64), 1.]))
                .collect();

            // Independent integer bucket oracle: ascending buckets and original
            // insertion order within each bucket, not a call to either sort.
            let mut buckets: BTreeMap<i32, Vec<usize>> = BTreeMap::new();
            for (i, &key) in raw.iter().enumerate() {
                buckets.entry(key).or_default().push(i);
            }
            let mut expected_keys = Vec::with_capacity(n);
            let mut expected_values = Vec::with_capacity(n);
            for (key, positions) in buckets {
                for i in positions {
                    expected_keys.push(Value::Number(f64::from(key)));
                    expected_values.push(values[i].clone());
                }
            }

            let mut key_samples = [0; 7];
            let mut keyed_samples = [0; 7];
            // Warm up once before collecting samples.
            assert_eq!(key_only(&keys).unwrap(), expected_keys);
            assert_eq!(keyed(&values, &keys).unwrap(), expected_values);
            for (key_ns, keyed_ns) in key_samples.iter_mut().zip(&mut keyed_samples) {
                let start = Instant::now();
                let result = key_only(&keys).unwrap();
                *key_ns = start.elapsed().as_nanos();
                assert_eq!(result, expected_keys);
                drop(result);

                let start = Instant::now();
                let result = keyed(&values, &keys).unwrap();
                *keyed_ns = start.elapsed().as_nanos();
                assert_eq!(result, expected_values);
            }
            report("keys", pattern, n, &mut key_samples);
            report("keyed", pattern, n, &mut keyed_samples);
        }
    }
}
