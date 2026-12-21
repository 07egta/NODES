# Checked spatial deformation (2026-12-07)

Base: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`. Scope: nonlinear point/curve/mesh maps, not affine transforms or SubD edits.
Reference: Rhino 9 public UDT feature overview (https://docs.mcneel.com/rhino/9/help/en-us/seealso/sak_udt.htm).
PR #219 was closed without merging; #372 introduced Flow and open #820 owns its rail-frame correction. Keep gh_flow.rs unchanged. #896/#979/#995/#999/#994 touch shared engine/generative sources: modify only the existing nonlinear dispatch arms and associated private bounds helper; no shared affine changes. Issue #259 is a wider geometry tracker, not closed by this work. Issue #666 local radial deformation and #724 SubD Forms are separate.

Plan: independent checked local-frame axial maps (Bend, Twist, Taper, Stretch), bounded 8-corner spatial cage, preserving topology and explicit sampled-curve semantics; wire existing Bend/Taper/Twist nodes to them without changing saved port keys. Stretch/cage are initially Rust API only, not new graph nodes. Exact B-rep/NURBS refitting and global mesh self-intersection certification are not part of this increment.

Native Cargo, rustc, and direct GitHub DNS are unavailable in this environment. Use GitHub connector and draft PR; no unmeasured performance or compatibility claims. 

## Implemented increment

- Public Rust API: `nodes::nodes_shape::deformation::{Frame, AxialMap, AxialKind, Profile, CageMap, CageBoundary}`. Validate finite nonparallel axes, finite positive intervals, strength in [0,1], and parameters before mapping.
- Bend: signed circular centreline; stable sinc/cosc expansion near zero, no enormous constructed circle radius, conservative inner-radius guard, reject full turns. Start side fixed; distal tangent continuation is rigid for fixed cross sections. Centreline tangent is continuous at the two bounds; no blanket C1 claim for off-axis points.
- Twist: arbitrary local axis; radial distance retained, linear or smoothstep progression; endpoint angle held outside the interval. Taper: positive endpoint scales, linear or smooth profile, start/end scale held outside. Stretch: fixed start, distal translation, positive local axial derivative; reject smoothstep compression that would reverse the map.
- Cage: eight local corner displacements, trilinear interpolation and optional fixed-exterior smooth window. Clamp mode extends the boundary displacement; Fixed mode attenuates the field to zero at all faces (offsets are coefficients in that mode). A conservative Frobenius bound on the displacement gradient below 1 is a sufficient mathematical injectivity condition. This rejects some valid large deformations, and is not an interval-arithmetic certificate.
- Connect legacy Bend, Twist, Taper and TaperScale to the checked APIs. No saved graph ID or input-key changes. Stretch/Cage remain API-only until independent graph registration/UI work is coordinated.
- Preserve mesh vertex/triangle ordering and curve closure. Zero strength/identity maps retain shared exact curve representation without refitting; nonidentity maps deliberately discard the precise basis and return a sampled curve. Reject unsupported precise surfaces/B-reps/solids/cages instead of pretending to preserve them. Bound output allocation, check finite input/output, validate mesh triangles and relative facet collapse, detect coincident curve edges, support cancellation without partial output.
- No changes to affine maps, Gumball, SubD editing, NURBS evaluation, IO or Flow implementation. Global self-intersections, undersampling/inverted faceted triangles, and exact freeform geometry fitting are not certified by these checks. No new dependencies.

## Verification and reproducibility

`tests/checked_spatial_deformation.rs`: eight active regression tests (signed analytic arcs, tiny angles, arbitrary frames, continuity, stretch derivative, cage boundaries and hidden folds, mesh/curve contracts, cancellation and legacy graph ports) and one ignored release timing benchmark (100,000 points per map). Native Rust compilation, formatting, clippy, Rust tests and Windows/GUI verification are **not run locally**.

Independent numerical oracle executed in Python (not Rust): mpmath 75 decimal digits; Python random.Random seed 20261207; 3,000 samples with span 10^uniform(-4,6), signed angle 10^uniform(-13, log10(5.5)), axial position span*uniform(0,1), radial position span*uniform(-0.08,0.08). Compare cancellation-resistant displacement formulation against high-precision circular arc x*cos(theta)+(span/angle)*(1-cos(theta)), z=(span/angle)*sin(theta)-x*sin(theta), normalized by span. Max component error 2.113e-16; legacy formula difference 3.731e-16 for abs(angle)>1e-6. Verified positive smooth stretch derivative over 10,001 parameter samples for factors 0.34, 0.5, 1, 2, 10 and negative derivative for factor 0.2. Checked cage counterexample offset 1e-180 over width 1e-200 (gradient 1e20; naive squared norm underflows). These are math checks, not compiled Rust results or Rhino comparisons.

Run once toolchain available:
```sh
cargo fmt --all -- --check
cargo test --locked --test checked_spatial_deformation
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --release --test checked_spatial_deformation spatial_maps_100k_sample_benchmark -- --ignored --nocapture
```

Keep PR #1071 draft until actual Check CI at final head passes; no measured Rust performance or Rhino 9 parity claim. Future follow-up: coordinate graph nodes for Stretch/Cage, richer cage lattice, exact shape refitting with certified tolerances, faceted self-intersection checks, and verify Flow with #820.
