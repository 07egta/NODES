//! Weave-only regression fixtures for sparse patterns and depleted streams.
//! GH1 reference: https://grasshopperdocs.com/components/grasshoppersets/weave.html
//! This tests NODES' existing two-stream, skip-depleted policy, not a captured GH oracle.
//! Ordinary short patterns and fractional selectors are covered by #1542 and #513.

use nodes::{
    gh_sets::run_list,
    model::{MAX_ITEMS, NodeKind, Value},
};
use std::cell::Cell;

#[test]
fn sparse_repeating_pattern_drains_either_remaining_stream_in_order() {
    let short = [Value::Number(-1.)];
    let tail: Vec<_> = (0..1024).map(|i| Value::Number(f64::from(i))).collect();
    let expected: Vec<_> = short.iter().chain(&tail).cloned().collect();

    // 1024 occurrences of the depleted stream followed by one live selector.
    // The output is exactly the short stream followed by all 1024 tail items.
    for reverse in [false, true] {
        let (first, last) = if reverse { (1., 0.) } else { (0., 1.) };
        let mut pattern = vec![Value::Number(first); 1024];
        pattern.push(Value::Number(last));
        let inputs = if reverse {
            [&pattern[..], &tail[..], &short[..]]
        } else {
            [&pattern[..], &short[..], &tail[..]]
        };
        let checks = Cell::new(0usize);
        let actual = run_list(NodeKind::SetWeave, &inputs, &|| {
            checks.set(checks.get() + 1);
            false
        })
        .unwrap();
        assert_eq!(actual, expected, "reverse={reverse}");
        // A deterministic work proxy, not a timing threshold. Previously this
        // fixture performed over 4000 cancellation checks while skipping slots.
        assert!(
            checks.get() <= 12,
            "repeatedly rescanned depleted slots: {}",
            checks.get()
        );
    }
}

#[test]
fn initially_empty_stream_still_allows_cancellation_during_a_long_tail() {
    let mut pattern = vec![Value::Number(0.); 1024];
    pattern.push(Value::Number(1.));
    let tail = vec![Value::Number(42.); 1024];
    let inputs: [&[Value]; 3] = [&pattern, &[], &tail];
    let checks = Cell::new(0usize);
    let error = run_list(NodeKind::SetWeave, &inputs, &|| {
        checks.set(checks.get() + 1);
        checks.get() >= 4
    })
    .unwrap_err();
    let immediately_cancelled = run_list(NodeKind::SetWeave, &inputs, &|| true).unwrap_err();
    assert_eq!(error, immediately_cancelled);
    assert_eq!(checks.get(), 4);
    // A fresh invocation after cancellation must return the complete tail.
    assert_eq!(run_list(NodeKind::SetWeave, &inputs, &|| false), Ok(tail));
}

#[test]
fn empty_or_unreferenced_streams_do_not_create_values() {
    let data = [Value::Number(5.), Value::Number(5.)];
    let zero = [Value::Number(0.)];
    let one = [Value::Number(1.)];
    let both = [Value::Number(0.), Value::Number(1.)];
    for inputs in [
        [&zero[..], &[][..], &data[..]],
        [&one[..], &data[..], &[][..]],
        [&both[..], &[][..], &[][..]],
    ] {
        assert_eq!(
            run_list(NodeKind::SetWeave, &inputs, &|| false),
            Ok(Vec::new())
        );
    }
}

#[test]
fn empty_streams_do_not_hide_invalid_selectors() {
    for invalid in [-1., 2.] {
        let pattern = [Value::Number(0.), Value::Number(invalid)];
        let error = run_list(NodeKind::SetWeave, &[&pattern, &[], &[]], &|| false).unwrap_err();
        assert!(error.contains("0（A）か 1（B）"), "{error}");
    }
}

#[test]
fn unreferenced_stream_still_counts_toward_existing_input_budget() {
    let pattern = [Value::Number(0.)];
    let a = [Value::Number(1.)];
    let b = vec![Value::Number(2.); MAX_ITEMS];
    let error = run_list(NodeKind::SetWeave, &[&pattern, &a, &b], &|| false).unwrap_err();
    assert!(error.contains("リストが長すぎます"), "{error}");
}
