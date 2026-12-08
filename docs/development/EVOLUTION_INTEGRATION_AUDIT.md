# Evolution integration audit — 2026-12-08

Refs #271 #170 #693 #404 (evolution only). This is an integration draft, not an independent replacement for the original work. Both original drafts remain untouched.

- Pinned main: `29305e2b9b9015ac1143966cab004438eed03623`
- PR #1093: `5622862b33b3dcab6701b6d9173d2fae200bca45` — differential evolution, constrained nondominated survivor selection, native graph snapshot.
- PR #1164: `1f47702b9c3a5e81f1c67c0f9db8c2a987358761` — expression GA, bounded parallel CPU evaluation, desktop progress/cancel/adopt, point-target GPU approximation with CPU verification, density network.
- Reuse their exact new files except explicit fixes/extensions. Apply their shared-file hunks against pinned main with unique exact context; preserve both module declarations and current main changes.
- Original Check runs [#47823556728](https://github.com/07egta/NODES/actions/runs/47823556728) and [#47843687329](https://github.com/07egta/NODES/actions/runs/47843687329) failed respectively in rustfmt and Clippy; #1164 had passed check --all-targets. Fix exact logged formatting hunks and collapsible if, without disabling lints.

## Added integration slice

- `search_observed` / `optimize_graph_observed`: ordered generation summaries, final partial batch, cancellation after callback; default API delegates without changing the RNG stream.
- `apply_graph_candidate`: source snapshot equality, gene count/range checks, independently fresh CPU evaluation, exact recorded objective/constraint match, feasibility and cancellation before atomic graph replacement. Normal caller undo/revision tracking remains mandatory.
- Derived numeric control ranges are checked; integer controls only permit fixed integral bounds in this continuous solver.
- Added two graph/observer regression tests: exact analytical constrained maximum x=0.5, seven-evaluation budget, partial batch reporting, stale/forged/infeasible/cancelled adoption rollback; cancellation after one four-evaluation batch.
- Existing upstream tests cover shifted sphere, seed replay, mixed directions, infeasible candidates, deadline, graph input errors, expression parallel parity, GUI revision guard, inverse target accuracy and density sensitivity.

## Acceptance and limitations

Run `cargo fmt --all -- --check`, `cargo check --all-targets --locked`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --all-targets --locked` using repository CI. Exact head must be recorded after the run. Local rustc/cargo/rustfmt and direct GitHub clone are unavailable in the authoring environment; Rust tests not locally executed.

For native desktop validation open examples/optimization/02-evolution-session.morph, start the expression solver, check progress, cancel, confirm no adoption, restart, map genes to the independent numeric slider IDs, adopt once, Undo/Redo, edit the graph during a run and confirm stale result cannot be used. Test Windows and Linux. General constrained graph search remains a synchronous library API; no general graph/Pareto desktop panel, discrete optimization, hard preemption or generic GPU graph evaluation. GPU acceleration is narrow and CPU ranking is authoritative; actual adapter timing and accuracy are unverified. No structural strength certification, global optimum guarantee or full Galapagos parity. Do not merge or close issues based on this draft alone.

See GRAPH_EVOLUTION.md and OPTIMIZATION_SESSIONS.md for upstream scope and manual performance procedures.
