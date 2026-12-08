//! Weave-specific cancellation during selector validation.
//! Ordinary GH1 expectations and depletion are covered by #1542 and #1704.

use nodes::gh_sets::run_list;
use nodes::model::{NodeKind, Value};
use std::cell::Cell;

#[test]
fn weave_can_cancel_during_long_pattern_validation() {
    let pattern = vec![Value::Number(0.); 4096];
    let one = [Value::Number(42.)];
    for a in [&[][..], &one[..]] {
        let polls = Cell::new(0usize);
        let result = run_list(NodeKind::SetWeave, &[&pattern, a, &[]], &|| {
            polls.set(polls.get() + 1);
            polls.get() >= 3
        });
        assert_eq!(result, Err("計算を停止しました。".into()));
        // No shared evaluator or cache is needed to retry the same inputs.
        assert_eq!(
            run_list(NodeKind::SetWeave, &[&pattern, a, &[]], &|| false),
            Ok(a.to_vec())
        );
    }
}
