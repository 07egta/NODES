# Typed-port editor fold (display-only)

Base: `54b8034b38e25038460ccc14e0ae30952ddf6565`. Ordinary canvas session fold is owned by #1115; saved root fold by #1510. This increment intentionally touches neither. #1606 owns typed output disconnect; #1607 owns output metadata hover. Shared UI hunks and Editor initializers require reconciliation with those PRs before integration.

- The opt-in XYZ/target list gets per-editor folded node IDs, a title/chevron toggle (primary or secondary pointer click), and shared wrapping rows. The expanded state forces row breaks; folding removes them without changing the available port actions. Narrow screens may naturally wrap onto additional rows.
- Source output buttons, target input buttons, connected-source captions, and input disconnect controls remain available. The existing endpoint selection and session lease are not altered, and view changes do not create Undo/Redo checkpoints. A new editor starts expanded.
- Scope excludes ordinary canvas, Cluster, graph model, node kinds, evaluator, saved codec, history, and native multi-port integration. The tagged list currently exposes Point/vector XYZ and supported target inputs only; Dispatch and arbitrary dynamic output cards are not enabled here.

## Verification
```sh
cargo fmt --all -- --check
cargo test --locked --bin NODES typed_fold_
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

The new egui RawInput fixtures assert exact encoded bytes, session lease, pending Z, three connected named endpoints, subsequent actual connection and Undo/Redo, independent per-node folds, wide compaction and narrow wrapping, and fresh editor isolation. These are authored tests; no local Rust toolchain or direct Git DNS is available. Existing Check workflow is eligible on develop push and pull_request. Windows physical GUI, accessibility of the pointer-only toggle, and exact-head CI are not yet verified. No merge.
