# GH component evidence runner

## Scope (2026-12-07)

Base: `f19b5ba7308be052fc06a8657c065667c6e0b027`. Related #405 (Curve/Surface, not closed), #372. Existing registry/catalog tests `tests/grasshopper_coverage.rs` establish metadata invariants, not measured Grasshopper parity. #948 owns registration audit, #865 owns Data Tree conformance properties/benchmarks, #944 owns practical design workflow fixtures, #886 owns curve/surface implementation. This effort owns only the independent component-case fixture, runner and report; no dependency on those branches.

No Rhino/GH installation or archived actual reference run has been identified here. Spec-derived expectations, NODES-only contracts and real Grasshopper captures are separate evidence classes. A matching test is never a whole-component compatibility certificate. The historical curated GH1 catalog contains 101 candidates, not all GH1 components; GH2 is a separate family.

Initial state: runner and fixtures in development; no Rust execution or reference capture claimed.
