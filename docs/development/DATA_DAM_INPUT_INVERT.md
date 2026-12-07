# Data Dam / numeric input Invert

Refs #695, #696. Main inspected at db4e2d07ffa13e790e50d19e52a29ba082d2fdcd. Existing work for #400 (#686, #1004, #1008), #401 (#687, #1105) and #402 (#654, #1104) remains open; this increment deliberately does not duplicate those PRs. No native Text/Path/Null/Plane/Boolean value changes here.

## Data Dam

- Whole-tree input, 0/1 numeric pass control (default 1); optional connected scalar pass input.
- Open publishes current input; closed keeps last successful release even if upstream changes or errors. First closed evaluation is empty. Empty branches and paths are preserved.
- Retention is evaluator-session-local; opening/new/recovery starts a new evaluator in the GUI. Bypass/fix/delete observed by evaluation discards hold. Held values do not participate in file save or undo; restoring a graph does not restore historical runtime data.
- Holds are bounded by half MAX_TOTAL_WEIGHT, independently of ordinary cache eviction. Evaluation stages updates until a non-cancelled evaluation completes. A release exceeding the budget reports a Japanese error and preserves the prior hold. Downstream unchanged-output revision logic is reused.
- Top-level graph only; cluster interiors and stateless node-level evaluation report an explicit unsupported error. One-shot CLI evaluation cannot retain state across processes. A connected gate must contain exactly one finite 0 or 1. Data-tree input transforms are intentionally disabled on this barrier.

## Input Invert

Right-click numeric inputs in the normal canvas and select Invert. Values are mapped from zero to 1 and finite nonzero to 0 after input tree transforms and before existing range checks. Branch topology is preserved; nonnumeric input fails. Setting uses the existing reserved numeric parameter map and is omitted when disabled. Old projects are unchanged. Script, Cluster and Data Dam ports are not offered this option. Native Boolean, arbitrary Expression modifiers, Plane and additional value integration remain separate work.

## Verification

Regression tests cover stop/release, downstream cache reuse, cache eviction, fresh sessions, empty paths, invalid gates, cancellation, numeric inversion, invalid settings and serialization. Cargo/formatter were not available in the authoring runtime; CI must verify compilation, formatting, tests and UI behaviour before merge. These are implementation-derived expected values, not measurements of Rhino/Grasshopper.
