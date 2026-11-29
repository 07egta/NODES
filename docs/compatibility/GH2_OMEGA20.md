# Ω20 GH2 data and input compatibility — first increment

Baseline NODES main: 220d0c30b52ae1900881662f07766599eca42dcd. Official index inspected 2026-11-29 JST:
https://www.rhino3d.com/docs/grasshopper2/specs/ (1419 entries, includes parameters).
The index verifies published names/categories, not detailed port contracts.
No GH2 runtime oracle or individual component GUID/port metadata was obtained.
Related PRs identified by title/search: #14 (multi-port), #10 (coverage audit),
#147 (scalar/catalog), #222 (tree contracts), #294 (bounded optimisation).
No unrelated or unverified PR was merged.

## Quaternion operations

| Official entry or local extension | NODES ID | Status | Limitation |
| --- | --- | --- | --- |
| Quaternion From Coefficients | gh2_quaternion_coefficients | PARTIAL | Branch of four Number values, no native port |
| Quaternion From Rotation | gh2_quaternion_axis_angle | PARTIAL | Axis-angle only; radians, origin |
| Unitise Quaternion | gh2_quaternion_unitise | PARTIAL | Coefficient adapter |
| Invert Quaternion | gh2_quaternion_inverse | PARTIAL | Coefficient adapter |
| Quaternion Lerp | gh2_quaternion_nlerp | PARTIAL | Explicit shortest-path normalised lerp; GH semantics not verified |
| Quaternion Slerp | gh2_quaternion_slerp | PARTIAL | Shortest-path unit rotations, t in [0,1] |
| Quaternion Distance | gh2_quaternion_distance | PARTIAL | Local angular metric in radians; GH metric unverified |
| Rotate points (NODES extension) | gh2_quaternion_rotate_points | IMPLEMENTED_UNVERIFIED | Points only; not a claim of GH2 parity |
| Classify Quaternion / Dissect Quaternion / Quaternion From Orientation / Quaternion Standard / Rotate Towards / Rotation From Quaternion | — | UNKNOWN | Individual official specifications and mapping pending |

## Remaining candidate ledger

Each item below is verified as an index entry unless explicitly noted. UNKNOWN
means not audited against the current code; it does not imply missing. None of
these are counted as complete based on names alone.

| Category | Entries | Status / dependency |
| --- | --- | --- |
| Params / Data | Identifier, Meta Data, Tuple | UNKNOWN; native heterogeneous values and persistence |
| Params / Geometric | Curve Locus, Surface Locus, Graph, Region, Field, Deform, Point N, Mesh Facet | UNKNOWN; native payloads, access rules, geometry identity |
| Params / Numeric | Function, C-Distribution, D-Distribution, Date, Time, Complex | UNKNOWN; native scalar/function representations |
| Params / Input | Gradient Editor, Function Editor, Complex Picker, Constant Picker, Preset Picker, Numberline, Protractor | UNKNOWN; editor state, stable parameter IDs, typed ports |
| Params / Util | Data Recorder, Geometry Stash, Value Tracker, Log Record, Relay, Listen, Shout | UNKNOWN; explicit state, deterministic evaluation, cycle and resource policy |
| Params / Util | Unit System, Absolute Tolerance, Relative Tolerance, Angular Tolerance | UNKNOWN; document settings and scoped unit/tolerance contracts |

## Local contract and verification

- Quaternion order: w,x,y,z. A branch contains exactly one coefficient tuple;
  constructors require one scalar per input branch, not flattened batches.
- The evaluator uses existing ordinal branch matching; quaternion adapters use
  List and SingleItem access, validate cardinality and reject zero/invalid
  rotation inputs. q and -q represent the same rotation for interpolation/distance.
- Stored projects persist existing graph parameters and connections; quaternion
  outputs are recomputed, not persisted as independent payloads. Existing IDs
  and schema version unchanged. Native Value/DataType, conversion, typed
  serialization and tuple isolation are explicitly **not implemented**.
- UI registration uses existing NodeKind::all, NodeSpec and category icon
  fallback; Japanese labels and English descriptions/search terms included.
- Sample: examples/gh2-quaternion-rotation.morph (Z axis 90°, (2,0,3) → (0,2,3)).
- Tests added: tests/gh2_quaternion.rs, expected numerical values, invalid
  inputs, antipodal rotations, scaled normalization, cancellation,
  graph serialization and branch/cache repeat.
- No local cargo/rustc or GitHub network clone available in this execution
  environment. These tests and the native GUI remain **NOT RUN**. Require
  cargo fmt --check, clippy, cargo test --all-targets and existing CI gates
  before merging. No verified or fully compatible counts have been increased.

Next: native Value/port type migration coordinated with multi-port work,
including exhaustive matches, semantic cache equality, persistence migration,
graph API, generic data operations, preview and diagnostics. Then Function,
Tuple and Point N with independent fixtures before declaring full implementation.
