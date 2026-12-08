# CAD reference picker pointer identity follow-up

Depends on #1866 (`26ee640a430c68d598581670eb38904a19d0b7a3`),
which uses #1864's shared typed assignment and the scene APIs in
#1222 / #1134. No duplicate assignment adapter or picker.

A virtualized CAD object list may shift if an object is removed between
pointer press and release. The picker now scopes each choice by the
existing document ObjectId instead of the transient row position.

The existing canvas fixture is extended with actual egui RawInput
submenu confirmation and explicit cancellation, removal of a pressed
choice while an identically named replacement row moves into its place,
and document replacement with reused node/object IDs. Observe graph,
scene reference records and evaluator results. Parent operation tests
already cover wrong-type and missing-target rejection.

No changes to Bake, topology naming, geometry types, evaluator or
file format. One inherited whitespace-only rustfmt failure in tests/cad_scene.rs is corrected exactly as reported by Check 47938171922 (job 147044301748).
The tests are authored, not yet executed; Windows desktop interaction
and exact-head CI must be verified before integration.
