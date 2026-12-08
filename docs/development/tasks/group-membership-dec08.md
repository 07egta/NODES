# Existing visual group membership — 2026-12-08

Base: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Draft only. No changes to Cluster, graph execution, subgraphs,
conditional branching, persistence schema or dependencies.

## Behavior

- Select one or more nodes, then right-click the target group's title band.
  **選択ノードを追加** adds live selected non-members.
  **選択ノードを除外（空なら解除）** removes live selected members.
  Inapplicable actions are disabled. Membership in other groups is unchanged.
- Existing name and palette editing remain in the same menu. Reject embedded NUL
  and cap names on UTF-8 boundaries; palette swatches have Japanese hover labels.
- Removing the last live member dissolves only the target group. This matches
  the existing empty-group creation rejection and pruning contract. Old empty
  or stale-only groups have no on-canvas bounds; they stay safely untouched by
  unrelated edits. The model helper can refill an explicitly targeted empty
  group, but this PR does not introduce an empty-group editor or annotation list.
- Existing group click/drag and Ctrl+Shift+U behavior remain unchanged. No-op
  membership edits do not normalize unrelated or legacy data.

## Coordination

#1157 owns nested layout and group movement; #1176 owns visual folding and
additional annotation fields; #1581 owns the independent annotation list and
ordering; #1219 owns clipboard. This change only adds targeted membership edits
to the current title-band menu; reconcile those shared canvas hunks at integration
rather than duplicating or replacing the other features.

## Verification plan

- `cargo test --locked --test group_membership_tests`
- `cargo test --locked --bin NODES group_menu_adds_and_removes_only_selected_members`
- `cargo fmt --all -- --check`, `cargo clippy --all-targets --locked -- -D warnings`,
  `cargo test --all-targets --locked` (Linux and Windows CI).
- Manual Windows display and IME verification is still required. The tests use
  actual egui RawInput for membership actions, and model/persistence/history
  fixtures for overlap, stale IDs, empty groups, names, colors and unchanged
  graph outputs. They do not claim manual Windows UI verification.
