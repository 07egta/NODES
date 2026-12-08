# Numeric transform panel: independent scene host increment

Starting main: b6e148016e1a7a6c5827b76f21647addb8bc2685. During this task #1884 and #1886 appeared with overlapping panel components. Use #1884 (540c9945b0cef30a0d480db4e242b20df9a2b267) as the base and merge the pinned scene/presentation prerequisite #1471 (0f0709de83fa3ecdfc2fdeb8e8bfe76d51000b61). The #1884 UI, #1137 adapter, #1471 layer implementation and existing save/math algorithms are unchanged. This is host-only integration; do not merge this stacked draft into either upstream or main before coordinated review.

## Contract

Edit > CAD 数値変換. Explicitly choose 1–64 independent objects by stable IDs in the modal (not viewport selection); duplicates in names remain distinct. Then use the existing #1884 panel for XYZ relative mm, pivot/axis/signed degrees, uniform/XYZ positive scale, validation, Confirm and Cancel. The host captures the selection and immutable Project, creates a fresh stamp even at equal counts, and runs the existing adapter on a single bounded background candidate. Confirm does not publish until all scene replacements validate, the adapter accepts the current stamp, and the live document and IDs are unchanged. Cancel/Escape/document replacement/Undo/Redo refuse late results. The app EditTracker handles the single scene history entry; graph evaluation is not requested by this scene-only edit.

Existing nonidentity placements are refused (no public world composition contract); never reset placement or introduce matrix math. Locked, hidden, deleted, unsupported and failed targets reject the entire batch. Generation links, object IDs, attributes and reference snapshots are preserved; explicit source refresh may replace the edit. No renderer or shared viewport selection integration is claimed. App host uses a small separate bounded worker because the main evaluation worker serves graph evaluations and #1106's session host is not integrated. Reconcile after the unified CAD host lands.

## Fixtures

- cargo test --locked --bin NODES numeric_transform_host -- --test-threads=1
- cargo test --locked --lib direct_edit_panel::tests
- Analytic ordered two-point Move/Rotate/Scale through the existing adapter, actual EditTracker three single-step Undo transactions and Redo, unchanged graph and object metadata; invalid/hidden/locked/missing/placed targets, duplicate/empty selection, stale stamp or snapshot, cancellation before input and after a result, no late publication. The parent supplies actual egui pointer and numeric-input fixtures; this host fixture is not a physical Windows GUI test.
- Windows manual gate: open a document with two independent identity-placed objects, select them through Edit menu, type signed fractional mm then 90 degrees and positive scale. Cancel before and during candidate preparation, verify no change. Confirm and verify one Undo step, stable object identities and attributes. Test hidden/locked and nonidentity placement refusal. Reopen the document while a candidate is pending; verify no stale publication. Verify native scene renderer/selection after upstream integration.

Local cargo/rustc/rustfmt unavailable and direct git clone DNS fails. Authored tests, formatting, check, strict Clippy and actual Windows desktop behavior are unverified. Check exact-head push and head-associated PR actions separately; queued is not success. Keep Draft. No Gumball, CPlane, geometry algorithms, codecs, persistence schema, dependencies or CI changes.
