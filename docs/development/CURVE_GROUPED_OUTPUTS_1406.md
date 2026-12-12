# Curve grouped-output checkpoint (#1406, #405; partial)

Base: PR #1283, head 04a58a44338a23beb0e85f0fb2e3b81b5e7ece4a. This is a stacked Draft, not a replacement for that PR or a merge into main.

## Actual overlap review

- #1119 owns grouped tree matching and non-routable node-local descriptors; #1238 owns Evaluate Curve native-domain P/T/A; #1285 supplies global closest-point fixtures. Do not duplicate those adapters.
- #1283 fixes point-only division interval counts. This patch extracts that exact loop for both point-only and grouped consumers; no new inversion or geometric solver.
- #1002 owns batch inverse arc-length optimizations and touches the same legacy division arm. Integration must replace the shared parameter visitor's inverse calls with its cursor after both are reviewed, not run two searches or merge conflicting hunks blindly.
- #886 owns native-parameter analysis and Frenet axes; #1140 owns curve split-at-curve, project-to-plane, extrema, side and section tween. These are not reimplemented here.
- #1284/#1286/#1287/#1288/#1289/#1290/#1291/#1292/#1293 cover offset, containment, interpolation, continuity, surface iso, joining, roots, closed split/trim and tangent extension respectively; avoid their kernels.

## Public signature comparison

GH1 Divide Curve: C/N/K -> P/T/t; Divide Length: C/L -> P/T/t; Torsion: C/t -> P/T. References:
- https://grasshopperdocs.com/components/grasshoppercurve/divideCurve.html
- https://grasshopperdocs.com/components/grasshoppercurve/divideLength.html
- https://grasshopperdocs.com/components/grasshoppercurve/torsion.html
- https://www.rhino3d.com/docs/grasshopper2/specs/0000000068544e2ca19d2908e6983dba.html (GH2 uses loci and a partial-interval switch, not the identical signature)

The new node-local grouped adapters expose stable proposed IDs 4/5/6 for Points/Tangents/Parameters and 4/5 for Torsion Point/Torsion. IDs 0–3 remain reserved. All division lanes use the same ordered normalized inverse parameters, with native active-domain coordinates returned in the third lane; no inverse closest-point query. Reversed domain coordinates may descend. Tangent lane uses the existing native-right knot convention; GH's kink-side choice is not certified. Legacy single-point lane does not compute tangents and retains its original count/closed-seam behavior. The grouped count additionally rejects fractional counts. Torsion input is still normalized (legacy NODES contract), not GH1 native-domain input. Native Vector/Plane and GH2 locus types are absent.

The helper is intentionally not registered in the graph. #1119 can delegate ports(kind), input_count=2 and item_values(kind,args,stop) to grouped_curve_ports/run_grouped_curve_item once the shared graph contract is ready; no second Data Tree evaluator is introduced. Empty branches, per-port downstream wiring, persistence, independent error publication, Kinks, Perp Frame transport and real GH runtime comparison are still pending. Do not close #1406/#405/#690/#662 based on this patch. In particular #1140 is still a partial unmerged implementation of #690/#662.

## Tests and CI

New independent integration fixtures: rational nonuniform line (analytic Mobius clock), reversed direction and fixed-length remainder; shifted-domain exact rational quarter circle and closed circle seam; analytic helix torsion 3/13 including reversal; malformed/cancelled input. Coordinate tolerance 1e-9 in these small-scale cases, not a general kernel accuracy claim. Parent Check 47943607744 failed on two rustfmt hunks only; apply those observed corrections in this stack without editing the parent branch. Local Rust/real GH execution unavailable; run cargo test --test curve_grouped_outputs_1406 and cargo test --test curve_division_contracts, fmt, Clippy and full Windows/Linux Check on the new exact head. Do not interpret the parent's failure/skipped jobs as a passing build.
