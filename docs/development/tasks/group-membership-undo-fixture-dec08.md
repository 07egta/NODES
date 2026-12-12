# Group membership: independent app and canvas regressions

Start main: b6e148016e1a7a6c5827b76f21647addb8bc2685.
Stacked base: #1852 at 1aa8aebd9b674e9299aa18a7b927bedba6a55e72.
This is a test-only follow-up, not a second membership implementation. Do
not merge into the parent or main. #1581 owns annotation ordering and list
appearance access, #1157 owns nesting and #1176 owns folding; no overlap
with those production changes.

The parent already tests explicit membership, unchanged evaluator output and
JSON roundtrip. The new app fixture tests the actual existing EditTracker's
document-change/recalculation result and history checkpoints for metadata,
add, no-op, last-member removal and imported-empty reattachment. It undoes
and redoes every state, checking node/wire identity and project validation.
The canvas fixture tests both empty and stale-only groups: no rectangle
initially, restored bounds and actual group header click selection through
egui RawInput after reattachment, then last-member removal without changing
the peer group's geometry or deleting nodes. It does not claim to test the
submenu click itself or Windows IME.

Manual Windows checks still needed: open empty canvas context menu after
selecting a node, edit a covered group and an old empty group, rename/recolor
via visible header, verify undo/redo and reopen. The parent intentionally
dissolves the group on final removal; existing empty groups from old files
can be reattached or deleted. No saved fields or evaluation changes.

Commands:
- cargo test --locked --bin NODES group_membership_
- cargo test --locked --test group_membership_tests
- cargo fmt --all -- --check
- cargo clippy --all-targets --locked -- -D warnings

Local cargo/rustfmt absent; direct GitHub clone failed DNS. No local execution.
