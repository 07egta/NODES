//! Scheduling and adoption rules for live intermediate previews (#776).
use super::*;

#[test]
fn intermediate_results_are_adopted_while_the_latest_revision_is_pending() {
    let current = 5;
    let last = 2;
    assert!(adoptable_result(current, last, 3, true, true));
    assert!(adoptable_result(current, last, 4, true, true));
    assert!(adoptable_result(current, last, 5, true, true));
    assert!(
        stale_state(false, 4, current, false),
        "an intermediate adoption is never exportable yet"
    );
    assert!(!interactions_are_current(stale_state(
        false, 4, current, false
    )));
}

#[test]
fn older_results_never_replace_a_newer_adopted_result() {
    assert!(
        !adoptable_result(5, 3, 2, true, false),
        "a delayed older result must be ignored"
    );
    assert!(
        !adoptable_result(5, 3, 3, true, false),
        "the already adopted revision must not be re-applied as an intermediate"
    );
    assert!(
        !adoptable_result(5, 3, 6, true, false),
        "a result newer than the current revision cannot be adopted"
    );
    assert!(adoptable_result(5, 3, 5, true, false));
}

#[test]
fn first_intermediate_result_uses_the_max_sentinel_only_when_submitted() {
    // Startup: the first snapshot may finish after edits advanced the revision.
    assert!(adoptable_result(5, u64::MAX, 0, false, true));
    // A result from before the submission (for example a replaced document) is
    // not the snapshot in flight and must be ignored.
    assert!(!adoptable_result(5, u64::MAX, 0, false, false));
    // After a document switch, the new document's own first snapshot may also
    // finish after further edits. It is safe because it matches in_flight.
    assert!(adoptable_result(6, 4, 5, false, true));
    assert!(!adoptable_result(6, 4, 5, false, false));
    assert!(adoptable_result(6, 4, 6, false, true));
}

#[test]
fn queued_edits_coalesce_until_the_running_snapshot_finishes() {
    assert!(
        !queue_publishes_latest(true, Some(3)),
        "editing a document must not cancel its running snapshot"
    );
    assert!(
        !queue_publishes_latest(false, Some(0)),
        "the first evaluation must also survive edits before its result"
    );
    assert!(
        queue_publishes_latest(false, None),
        "a document boundary publishes the replacement revision"
    );

    let submit_after = Duration::from_millis(35);
    assert!(!may_submit(false, None, submit_after));
    assert!(!may_submit(true, Some(3), submit_after));
    assert!(!may_submit(true, None, Duration::from_millis(34)));
    assert!(may_submit(true, None, submit_after));
}

#[test]
fn document_switch_cancels_and_rejects_the_previous_result() {
    // The boundary clears in_flight, so the replacement publishes immediately.
    assert!(queue_publishes_latest(false, None));
    // Its old in-flight result is older than the new document revision and must
    // not become visible or keep the replacement from being submitted.
    assert!(!adoptable_result(7, 4, 6, false, false));
    // The replacement's submitted intermediate snapshot is safe to adopt, and
    // its exact latest revision clears the pending state.
    assert!(adoptable_result(7, 4, 6, false, true));
    assert!(adoptable_result(7, 4, 7, false, true));
}

#[test]
fn export_and_interaction_wait_for_the_latest_revision() {
    assert!(stale_state(false, 4, 5, false));
    assert!(!interactions_are_current(true));
    assert!(stale_state(false, 5, 5, true));
    assert!(!interactions_are_current(true));
    assert!(!stale_state(false, 5, 5, false));
    assert!(interactions_are_current(false));
    assert!(stale_state(true, 5, 5, false));
}

#[test]
fn repeated_deletion_boundaries_reject_pre_delete_evaluation_results() {
    for revision in 2..34 {
        let old = revision - 1;
        // Successful deletion clears evaluation and in_flight before queuing.
        assert!(queue_publishes_latest(false, None));
        assert!(!adoptable_result(revision, old, old, false, false));
        assert!(stale_state(false, old, revision, true));
        assert!(adoptable_result(revision, old, revision, false, true));
    }
}
