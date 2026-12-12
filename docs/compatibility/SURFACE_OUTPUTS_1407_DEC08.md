# Surface output contract audit — #1407 / #692 / #405

Pinned main: `29305e2b9b9015ac1143966cab004438eed03623`. Partial handoff; do not close issues or merge independently. No changes to shared NURBS, evaluator, Value/DataType, registry, persistence, existing ports, or existing contributor branches.

## GH1 public signature vs. main

Public component catalog (GH1-style Grasshopper Docs; not Rhino execution, GH2 parity, or a guarantee of exact native behavior):

| Component | GH1 outputs in order | Pinned main / existing work |
|---|---|---|
| [Evaluate Surface](https://grasshopperdocs.com/components/grasshoppersurface/evaluateSurface.html) | P Point, N/U/V Vector, F Plane | EvaluateSurface produces Point; SurfaceDirection selects raw derivatives/normal as Point. #1119 grouped P/N/U/V, #1240 pole fallback, #1001 selector frame, #1020 native UV. No native graph Plane/Vector. |
| [Surface Closest Point](https://grasshopperdocs.com/components/grasshoppersurface/surfaceClosestPoint.html) | P Point, uvP Point, D Number | SurfaceClosestPoint produces P; SurfaceClosestUv is two normalized numbers. #1001 analytic UV and distance, #1119/#1241 grouped outputs/fixtures, #1294 distant seeds. Trimmed face is not mathematical Surface. |
| [Surface Curvature](https://grasshopperdocs.com/components/grasshoppersurface/surfaceCurvature.html) | F Plane, G/M Number | Separate scalar nodes; #1119 grouped scalars, #1020 primitive and #1297 saddle/principal oracles. |
| [Principal Curvature](https://grasshopperdocs.com/components/grasshoppersurface/principalCurvature.html) | F Plane, C1/C2 Number (magnitude max/min), K1/K2 Vector | Main signed ascending scalar list and Curve display lines; #1001 optional magnitude ordering, #1297 analytic direction tests. Umbilics have no unique directions. |
| [Surface Frames](https://grasshopperdocs.com/components/grasshoppersurface/surfaceFrames.html) | F Plane, uv Point, inputs U/V segment counts | Main DivideSurface gives point grid with point counts, #886 adds segment-count and selector modes; paired typed Plane output and GH tree layout not present. |
| [Boundary Surfaces](https://grasshopperdocs.com/components/grasshoppersurface/boundarySurfaces.html) | S Surface | GH1 catalog explicitly says planar. #1140 owns planar polygons including holes/islands; #1298 independent Patch/boundary fixtures. Curved boundaries/nonplanar fill in #692 are a separate NODES extension; no claim of GH equivalence. |
| [Flip](https://grasshopperdocs.com/components/grasshoppersurface/flip.html) | S Surface, R Boolean | #989 owns exact U/V reversal; no guide or Boolean result there. New node-local typed S/R adapter uses existing transpose. |
| [Transpose Surface](https://grasshopperdocs.com/components/grasshoppersurface/transposeSurface.html) | S Surface, U/V Domain | Main has exact planar/open NURBS transposition, normalized public evaluator; #1001 owns independent domain selector. New node-local S/U/V adapter reports the resulting native intervals. |

## New implementation boundary

`surface_orientation_outputs` only: reuse Surface::transposed, Surface::normal and validated exact_form. No resampling, control-point reconstruction, graph type aliases, registration, or changes to the legacy SurfaceTranspose node. Native interval results are distinct Rust structs and bool, not graph Values. U/V intervals are swapped native knot domains for supported clamped NURBS; plane uses [0,1]. Surface::evaluate still accepts normalized coordinates. Flip is exact transposition (not reflection); on a regular point the normal reverses. Guide matching compares normals at the normalized chart centers, not closest spatial points; perpendicular/ambiguous normals fail at |dot| <= 1e-12. This is an explicitly chosen local policy, not a verified GH guide algorithm. Analytic rotational/closed-U surfaces cannot be transposed; matching guides may produce an unchanged surface. Arbitrary trimmed B-rep and native Plane/Vector/Boolean/Domain graph port types remain open.

## Existing PR coordination

Actual changed paths were inspected for #1119 #1240 #1241 #1294–#1301 #1304 #1140 #1001 #1020; relevant hunks for #1119 #1001 #1020 #989 #886 were reviewed. #1302/#1303 are mesh topology/smoothing, outside scope. No duplicate production changes to those modules. Main's `src/lib.rs` is the only existing file changed; insertion next to surface_nodes, distinct from #1119's standard_outputs insertion. Not an exhaustive search of all open PRs.

Observed head / Check outcomes before this increment:
- #1119 293c4e4f34177474384d64fab5f36b9f730dd38c: [failure](https://github.com/07egta/NODES/actions/runs/47938938045).
- #1240 1841a96eae7d764649bd1d3bdfb857c6d0a5c6ce: [failure](https://github.com/07egta/NODES/actions/runs/47939219850).
- #1241 11650ebe7aebc1449e33b2503032bb7099e109e8: [failure](https://github.com/07egta/NODES/actions/runs/47939245942).
- #1294 d15621ae53f1c641771a1167828b8d773422faee: [failure](https://github.com/07egta/NODES/actions/runs/47944007305).
- #1297 b615832e34b79dd987a022162b21d5f2c6208174: [success](https://github.com/07egta/NODES/actions/runs/47944163375).
- #1298 d5e44c90f916f2eb8c0f402754f0287f8a5885b7: [failure](https://github.com/07egta/NODES/actions/runs/47944179044).
- #989 current head b2e0a31372455488b1180285157962dd4c1034a8 is 90 commits behind current main; latest Check run [48020319680 is queued](https://github.com/07egta/NODES/actions/runs/48020319680). Earlier head 7f7c154348dc86b66fbe478deb49e1fe98a5da88 failed at formatting before compilation/tests.

## Verification

Five authored integration-test functions: non-unit native knot intervals and independent rational formula with first derivatives; transposed point/tangent/normal correspondence; skew plane orientation and double flip; translated parallel/opposite/perpendicular guides and Boolean results; analytic saddle point/tangent/normal mapping plus signed H and K; unsupported sphere transposition, no-op sphere with aligned guide, cancellation. Absolute tolerance 1e-10 on these small fixtures only, not a general numerical error bound. Run:
```sh
cargo fmt --all -- --check
cargo test --locked --test surface_orientation_outputs_dec08
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```
Rust tests have not been executed locally in this session. PR #1454 current head 9933410623cb4b1af027c438db5015d1bdcbf0f8 has [Check run 48020809009 queued](https://github.com/07egta/NODES/actions/runs/48020809009); Windows is gated on Linux. Require both exact-head jobs and record the actual tested merge SHA; do not mark complete from an earlier head. GH1/GH2 runtime comparison, graph port types and full tree wiring are not verified.
