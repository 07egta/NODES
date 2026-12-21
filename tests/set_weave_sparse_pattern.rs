//! Weave-only stress fixtures for the existing GH1 skip-depleted-stream mode.
//! The ordinary short patterns are covered by #1542 and #513.
use nodes::gh_sets::run_list;
use nodes::model::{NodeKind, Value};
use std::cell::Cell;

const WIDTH: usize = 2048;
const POLL_BUDGET: usize = 64;

#[test]
fn sparse_pattern_keeps_exact_order_without_rescanning_depleted_streams() {
    let selectors = [Value::Number(0.), Value::Number(1.)];
    let long: Vec<_> = (1..=2048).map(|n| Value::Number(f64::from(n))).collect();
    // Eight deterministic fixtures: either side can be the sparse selector;
    // the other stream may begin empty or become exhausted after two items.
    // The rare selector can occur before or after those two items.
    for short_side in [0, 1] {
        for short in [vec![], vec![Value::Number(-1.), Value::Number(-2.)]] {
            for rare_index in [0, WIDTH - 1] {
                let mut pattern = vec![selectors[short_side].clone(); WIDTH];
                pattern[rare_index] = selectors[1 - short_side].clone();
                let inputs = if short_side == 0 {
                    [pattern.as_slice(), short.as_slice(), long.as_slice()]
                } else {
                    [pattern.as_slice(), long.as_slice(), short.as_slice()]
                };

                // Independent expected order: at most the first long item
                // precedes the short stream; its remaining items follow.
                let mut expected = Vec::new();
                if rare_index == 0 {
                    expected.push(long[0].clone());
                }
                expected.extend_from_slice(&short);
                expected.extend_from_slice(&long[usize::from(rare_index == 0)..]);

                let polls = Cell::new(0);
                let actual = run_list(NodeKind::SetWeave, &inputs, &|| {
                    polls.set(polls.get() + 1);
                    polls.get() > POLL_BUDGET
                });
                assert_eq!(
                    actual,
                    Ok(expected),
                    "short side {short_side}, short len {}, rare index {rare_index}",
                    short.len()
                );
            }
        }
    }
}

#[test]
fn exhausted_selected_stream_does_not_consume_an_unselected_stream() {
    let pattern = vec![Value::Number(0.); WIDTH];
    let b = [Value::Number(42.)];
    assert_eq!(
        run_list(NodeKind::SetWeave, &[&pattern, &[], &b], &|| false),
        Ok(Vec::new())
    );
}

#[test]
fn empty_streams_still_validate_the_whole_pattern() {
    let mut pattern = vec![Value::Number(0.); WIDTH];
    pattern[WIDTH - 1] = Value::Number(-1.);
    let error = run_list(NodeKind::SetWeave, &[&pattern, &[], &[]], &|| false).unwrap_err();
    assert!(error.contains("0（A）か 1（B）"), "{error}");
}

#[test]
fn cancellation_is_checked_during_pattern_validation_even_with_empty_streams() {
    let pattern = vec![Value::Number(0.); WIDTH];
    let polls = Cell::new(0);
    let result = run_list(NodeKind::SetWeave, &[&pattern, &[], &[]], &|| {
        polls.set(polls.get() + 1);
        polls.get() > 4
    });
    assert_eq!(result, Err("計算を停止しました。".into()));
    assert_eq!(polls.get(), 5);
}
