# Legacy viewport grid spacing baseline

Base: 7d44a8f736e82c39f534561ed6067e5a94395474. Draft; no merge.

Concurrent #1937 was submitted first and owns grid/orientation controls and actual UI, canvas snap, project, selection and picking fixtures. The initial branch candidate (7a72af5273f96cd2e869934863c491e6bba699b2) overlapped it and is fully removed from the final tree. #1171 owns fixed/adaptive manual interval settings and CPlane grid integration. Main has no editable 3D spacing setting; its ordinary grid adapts to zoom, and printer bed spacing is fixed at 10 mm. No new settings or duplicated UI.

This independent fixture uses actual viewport projection output, not a second renderer. Explicit expected 1/2/5/10/100 mm legacy intervals, translated camera, both themes, world X/Y axis positions; non-multiple-size custom printer bed, fixed 10 mm positions at two scales, unchanged outline/volume when hidden. It covers only the existing legacy main behavior. Reconcile intentionally changed display semantics when integrating #1171. The separate #1937 UI fixtures are the source of evidence for orientation and snap independence.

Run: `cargo test --locked --bin NODES grid_spacing_baseline_tests`. Existing project-level fixtures remain untouched. No toolchain/desktop available locally, so authored tests are not claimed passing. Required Check must be verified on the submitted SHA before integration.
