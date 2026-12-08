//! Weave-specific stress fixtures for depleted streams.
//! Expected output follows the GH1 skip-depleted-stream mode; work bounds
//! and cancellation are NODES-specific regression contracts, not GH timings.

use nodes::gh_sets::run_list;
use nodes::model::{NodeKind, Value};
use std::cell::Cell;

#[test]
fn sparse_repeating_patterns_do_not_rescan_depleted_slots() {
    for (dominant, initially_empty) in [(0, false), (1, false), (0, true), (1, true)] {
        let mut pattern = vec![Value::Number(f64::from(dominant)); 4096];
        pattern[4095] = Value::Number(f64::from(1 - dominant));
        let short = if initially_empty {
            vec![]
        } else {
            vec![Value::Number(-2.), Value::Number(-1.)]
        };
        let long: Vec<_> = (0..64).map(|n| Value::Number(f64::from(n))).collect();
        let (a, b) = if dominant == 0 {
            (&short[..], &long[..])
        } else {
            (&long[..], &short[..])
        };
        let expected: Vec<_> = short.iter().chain(&long).cloned().collect();

        // Deterministic work budget rather than machine-dependent wall time.
        // The old implementation needs over 1,000 polls for this fixture.
        let polls = Cell::new(0);
        let output = run_list(NodeKind::SetWeave, &[&pattern, a, b], &|| {
            polls.set(polls.get() + 1);
            polls.get() > 64
        });
        assert_eq!(output, Ok(expected), "{dominant}/{initially_empty}");
    }
}

#[test]
fn weave_can_cancel_during_long_pattern_validation_without_items() {
    let pattern = vec![Value::Number(0.); 4096];
    let polls = Cell::new(0);
    let result = run_list(NodeKind::SetWeave, &[&pattern, &[], &[]], &|| {
        polls.set(polls.get() + 1);
        polls.get() >= 3
    });
    assert_eq!(result, Err("計算を停止しました。".into()));
}

#[test]
fn weave_can_cancel_while_draining_a_selected_stream() {
    let pattern = [Value::Number(0.), Value::Number(1.)];
    let a = vec![Value::Number(42.); 1024];
    let polls = Cell::new(0);
    let result = run_list(NodeKind::SetWeave, &[&pattern, &a, &[]], &|| {
        polls.set(polls.get() + 1);
        polls.get() >= 4
    });
    assert_eq!(result, Err("計算を停止しました。".into()));
}
