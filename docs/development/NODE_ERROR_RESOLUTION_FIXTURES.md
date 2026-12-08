# Node error resolution panel fixtures

Base: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Draft only; no merge.

Open the existing 診断と処理時間 → 入力とエラー → 入力の詳細.
The selected failed node now has a compact summary above its existing input
inspection. The original error is bounded to the existing diagnostic byte limit.
Input-specific guidance uses the already-published input checks; only the exact
Divide kernel message has an additional known remedy. Unrecognized failures do
not imply that a particular port is at fault.

The in-memory Rust fixtures in `src/diagnostics_ui/error_details.rs` run with
`cargo test --locked --bin NODES diagnostics_ui::error_details::tests` and
are covered by the existing Linux/Windows all-targets CI. The headless egui
fixture renders the actual DiagnosticsWindow and checks the remedy text,
then checks that stale and repaired revisions hide the old summary.

Manual Windows checklist (not yet run):

- Create Divide with B=0: open details, see node ID, B, original error and remedy.
- Connect it to Add: inspect Add and see the actual failed input/source ID.
- Create Extrude without a curve; use Number → Reroute → Extrude for wrong type.
- Connect Number(0) and Number(8.5) to Circle radius and segments.
- While recomputing, old details cannot be opened; after fixing the graph
  the old failure is no longer inspectable. Rename and select links normally.
- For an unknown kernel failure, keep the original message and say the input
  cannot be identified. The detailed input list and navigation remain intact.

No evaluator, error type, diagnostic API/schema, persistence, or canvas
badge/list filtering changes. No new dependencies. Do not interpret candidates
as a proven causal diagnosis.
