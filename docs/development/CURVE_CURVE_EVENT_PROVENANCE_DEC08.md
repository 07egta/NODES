# Curve-Curve intersection node: event provenance audit

Audit baseline: main commit 29305e2b9b9015ac1143966cab004438eed03623 (2026-12-08).

This is a focused node-contract and regression increment. It deliberately does not modify the intersection kernel, NURBS basis/evaluator, B-rep kernel, graph evaluator, port registry, persistence, or dependencies.

## Current call path and contract

The ExactCurveCurve node in src/nurbs_nodes.rs calls kernel_bridge::curve_curve and maps each returned P3 directly to Value::Point. The bridge API returns Vec<P3>; it does not return an event record or retain the two curve parameters in its public result.

The current bridge candidate path:
- extracts curve pieces and samples each degree-one piece once and higher-degree pieces at 12 times their degree;
- compares sampled segment pairs, then refines candidates on the corresponding exact pieces;
- accepts a refined pair using the existing 10 x ABS residual allowance;
- stores only the midpoint position and merges positions within 100 x ABS.

The last step is significant: event identity is spatially deduplicated after the two local parameters have already been discarded. A single position can correspond to multiple valid parameter pairs on a retraced or self-intersecting curve.

The node's current multi-port descriptor is Result: Point plus X/Y/Z: Number. X/Y/Z are coordinate projections, not curve parameters. There are no tA/tB, event-kind, or overlap-interval outputs.

## Independent regression cases

The new integration test file, tests/curve_curve_event_provenance_dec08.rs, uses exact degree-one NURBS and a rational quadratic semicircle. Expected points and parameter values are derived from the control points and knot domains, not from the production intersection result.

| Case | Independent expectation | Current point-only contract |
| --- | --- | --- |
| Two transverse crossings | P=(-1,0,0), (1,0,0), in A traversal order | Two point candidates |
| Analytic tangent | Lower unit semicircle touches y=0 at tA=tB=0.5, P=(0,0,0) | One point; no tangent classification |
| Reversed partial overlap | A interval [0.25,0.75] corresponds to B interval [1,0], endpoints x=1 and x=3 | One point candidate, not an interval |
| Repeated spatial visit | A(0.125)=A(0.875)=B(0.5)=(0,0,0) | Spatial dedup merges two distinct event pairs into one point |
| Shifted native domains | A domain [2,6] gives tA=3; B domain [-4,4] gives tB=2 at P=(2,0,0) | Point only; no native parameter outputs |
| Endpoint and miss | Shared endpoint is returned; separated parallel lines return empty | Point list / empty list |

The repeated-visit case is the key additional kernel reproduction beyond the existing broad CCX fixture work: two different parameters on A and the same parameter on B produce the same spatial point. The current API cannot preserve that multiplicity, regardless of how a node adapter labels the returned point.

## Why closest-parameter companions are not event provenance

A closest-parameter query returns one best parameter for a point. It cannot recover both A parameters in the repeated-visit fixture. Running separate companion nodes can also re-run the kernel and independently choose ties, so list lengths alone do not establish a stable point/parameter correspondence.

A node-only adapter must not claim to provide lossless tA/tB, tangent classification, or overlap intervals from the current Vec<P3> result. Doing so would silently invent information that the bridge has discarded.

A future event-bearing API should return one ordered record per event from a single solve, retaining at least:
- the intersection point and residual;
- native parameter on A and native parameter on B;
- crossing/contact classification, with ambiguity represented explicitly;
- oriented parameter intervals on both curves for overlaps;
- stable event ordering and piece/seam identity where needed.

For reversed overlap, the two endpoint pairs must remain corresponding and oriented; independently sorting both parameter intervals loses the endpoint mapping. GH runtime capture is still needed before claiming exact GH flattening or ordering parity.

## Existing work and coordination

- PR #843 is an unmerged kernel-only refinement branch based on the much older e42e2963f2fe9d5b41f4c5bdd6391bf9ac640b52. This audit does not depend on it and does not edit kernel_bridge.rs.
- PR #950 proposes broad node adapters, including closest-parameter companions, but is based on 3fcf10c7d256823d7da57dfde5fd212e77a98422 and is 120 commits behind the audited main. This increment avoids its production paths and does not adopt parameter reconstruction as event identity.
- PR #1239 already documents the point-only CCX limitation and broad analytic contracts. This increment adds a focused regression for distinct parameter pairs collapsing to the same position; it does not duplicate its fixture or claim GH runtime parity.
- Issue #1405 tracks lossless intersection outputs and event correspondence. This PR is a partial test/documentation handoff; it does not close the issue.

## Verification

Focused command: cargo test --locked --test curve_curve_event_provenance_dec08 -- --nocapture

The repository Check workflow runs formatting, all-target check, strict Clippy, all-target tests, and Linux/Windows builds on pull requests. Local Rust execution was unavailable in the authoring environment; the exact-head CI result must be used as the compilation and runtime evidence. No Rhino/Grasshopper executable or runtime capture was available, so GH ordering, overlap flattening, and native output parity remain unverified.
