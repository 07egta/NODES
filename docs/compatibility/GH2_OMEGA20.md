# Ω20 GH2 compatibility checkpoint / 互換性台帳

- Baseline: `b7cce51949ef229eb655bd004d87ee9880d739ac` (main).
- GH2 reference: [official index](https://www.rhino3d.com/docs/grasshopper2/specs/), [build metadata](https://www.rhino3d.com/docs/grasshopper2/), build 9.3.26332.6001, export 2026-11-28. Index includes 1,419 parameters/components. Individual component ports/defaults and GH1-vs-GH2 changes are not fully audited; no claim of GH parity.
- Current NODES evidence: `src/model.rs` Value/DataType and NodeKind::all; `src/node_access.rs`, `src/engine.rs`, `docs/ARCHITECTURE.md`, existing `NODE_COVERAGE.md` and `docs/compatibility/gh_catalog.json`.
- Candidate PR search: Grasshopper (including #201/#213/#214/#215/#216), GH2 (including #10/#14/#147/#222), and complex-specific terms (no matching PR returned). Search index may be incomplete. No prior PR was merged in this branch.
- Shared model changes are deferred: `Value` and `DataType` have no dedicated GH2 function, complex, or N-point payload at this baseline. Do not represent a number-pair wire as a native Complex port or call this full GH2 compatibility.

## First implementation: complex inputs and arithmetic

| GH2 index name / NODES extension | NODES ID | status | limitation |
|---|---|---|---|
| Complex Picker | gh2_complex_picker | PARTIAL | numeric parameters, no graphical complex-plane picker |
| Complex Polar | gh2_complex_polar | PARTIAL | branch pair; angle radians, no GH port/default oracle |
| Complex Conjugate | gh2_complex_conjugate | PARTIAL | branch pair, not native Complex |
| Complex Real/Imaginary; Dissect Complex | gh2_complex_real / gh2_complex_imaginary | PARTIAL | separate scalar nodes, no multi-port parity |
| NODES extension: complex add | gh2_complex_add | IMPLEMENTED, UNTESTED | ordinary finite f64 addition |
| NODES extension: complex multiply | gh2_complex_multiply | IMPLEMENTED, UNTESTED | rejects nonfinite intermediates/results; no scaled cancellation recovery |
| NODES extension: modulus | gh2_complex_magnitude | IMPLEMENTED, UNTESTED | hypot |
| NODES extension: argument | gh2_complex_argument | IMPLEMENTED, UNTESTED | atan2; zero rejected |
| Complex parameter | — | MISSING native type | future typed Value/port migration |
| Binet Formula, Complex Map, Roots Of Unity | — | UNKNOWN | individual specs and existing mappings not audited |

Each branch contains exactly two numbers in [real, imaginary] order. Constructors require exactly one scalar per matched branch, so users can graft a sequence first. Unary/binary arithmetic consumes whole branches via the existing ordinal matching contract. Empty/malformed pair, wrong cardinality, zero argument and nonfinite arithmetic return errors; no silent truncation. Numeric data inherits existing tree, clone, and cache handling. The project saves numeric inputs and stable node IDs, then recomputes values on reopen. Flattening a tree of pairs loses grouping, so do not flatten multiple pairs into one branch. Native type checking and typed literal persistence remain missing.

Example: open `examples/gh2-complex.morph`. (3+4i) × (3−4i) = 25+0i; extraction yields 25. Japanese node labels and English search terms are provided via NodeSpec.

## Remaining Ω20 candidate audit

Status means native functionality, not name matching. BLOCKED means the required dedicated payload is not present in baseline Value; PARTIAL means related NODES functionality exists but cannot prove GH2 equivalence. UNKNOWN means inspect exact official component and code before deciding. No row is VERIFIED.

| Official index candidate(s) | Native status | Evidence / next task |
|---|---|---|
| Function; Function Editor | BLOCKED / PARTIAL | expression / graph mapper exist; typed immutable function and editor absent from Value |
| Graph | BLOCKED | add graph payload, stable vertex/edge identity |
| Region | BLOCKED | typed planar region, loops and holes |
| Field | PARTIAL | generative field computations; first-class field absent |
| Deform | PARTIAL | existing deformation operations; first-class transform payload absent |
| Tuple | BLOCKED | heterogeneous grouped item requires recursive bounded type |
| Quaternion (Transform/IJK family) | BLOCKED | typed rotations absent; individual official specs still to review |
| Point N; N-Point; N-Dissect Point | BLOCKED | current Point is fixed 3D |
| Curve Locus; Surface Locus | BLOCKED | durable parameter/geometry reference contract |
| Mesh Facet | BLOCKED | facet identity and mesh ownership contract |
| C-Distribution; D-Distribution | BLOCKED | typed distribution, validate parameters and evaluation |
| Date; Time | BLOCKED | explicit calendar/time-zone semantics |
| Meta Data; Identifier | BLOCKED | stable metadata and identifiers, do not use transient node ID |
| Gradient Editor | UNKNOWN | inspect existing colour/gradient tooling and editor semantics |
| Constant Picker | PARTIAL | individual mathematical constants already registered; picker not confirmed |
| Preset Picker; Numberline; Protractor | UNKNOWN | verify controls against native UI and official behavior |
| Data Recorder; Geometry Stash; Value Tracker; Log Record | UNKNOWN | explicit capture/retention/reset semantics, no implicit mutable cache |
| Relay | PARTIAL | Reroute exists; exact GH2 relay behavior unverified |
| Listen; Shout | UNKNOWN | scope, cycle detection, deterministic dependency graph |
| Unit System; Absolute Tolerance; Relative Tolerance; Angular Tolerance | UNKNOWN | verify document settings and dimension conversions, no invented Rhino defaults |

## Verification status

Tests added in `tests/gh2_complex_tests.rs` for graph persistence roundtrip and warm cache, numeric expected values, invalid inputs and cancel, branch access and cardinality. Not executed: this environment cannot resolve github.com for local checkout and Cargo is not installed. Request CI on the draft PR; do not merge without passing fmt, strict Clippy, all-target tests and required checks. Native desktop interaction and reference GH2 numerical/port oracle not run. No dependency added.
