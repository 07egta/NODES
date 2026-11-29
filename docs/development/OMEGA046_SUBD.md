# Ω046 — SubD crease safety and bounded refinement

2026-11-29 JST. Starting main: e0ba6a0db6947954963824bd88fcb2312ec690fe. Draft PR #221, branch omega100/046-subd-crease-safety. Implementation checkpoint: 4ee9a3d46adcb36e3f89706f73becab43e10d9b7. Main moved during development; review against current main before merging. Related integrated PR #48 supplies the existing Cage/EditOp/T-spline bridge; mesh PRs #99, #196, #215 were outside this scope. No new dependencies, shared node IDs/ports, registry, or SolidCraft vendor changes.

## Implementation and design decisions

- Retain the existing control vertices, polygon faces and derived preview, and the existing persisted EditOp JSON history in the cage-edit node. Do not substitute mesh smoothing for the cage. Existing grid and T-spline paths are distinct spline representations.
- Permanent hard creases stay separate from finite sharpness s in [0,10], stored on undirected control edges. Finite edge rule: w = min(s,1); blend smooth edge point and midpoint by w. Child edges receive max(s-1,0), zero tags are removed. For vertices use (1-w2)S + (w2-w3)C + w3 P, with w2/w3 the second/third largest clipped incident tags, S the smooth Catmull-Clark mask, C the two-crease mask, P the corner. Boundary and hard edges have unit mask weight. Single-edge darts use the smooth vertex rule; hard corner/crease and unweighted paths remain direct. This mixed-weight rule is an independent NODES design, not an assertion of OpenSubdiv or Rhino numerical parity. Strength 10 is finite here, not infinity. The default UI input is 1.5.
- Finite crease edit is available in the existing cage editor, persists as the additive JSON operation "semi_sharp", replaces a selected hard tag, and weight zero clears selected tags. Hard crease overrides finite tags. Global Uncrease removes both. Existing saved operation names remain unchanged; older releases cannot be assumed to read the new operation. Corrected dart geometry may intentionally change old one-crease results. Grid cages become general cages when tagged, as with existing hard crease; true T-spline cages reject such edits instead of silently losing their representation. Extrusion preserves original edge tags, not new rim tags. Move and refinement preserve/propagate tags. Relax protects tagged endpoints; brush fingerprints include finite tags without altering legacy empty-tag fingerprints.
- Bound general subdivision growth by actual polygon corner counts before allocating output, rather than assuming all faces are quads. Enforce 50,000 control vertices, 120,000 preview faces, 250,000 preview vertices, and cooperative cancellation in the relevant loops.
- ACC NURBS/B-rep conversion currently has smooth-only patch construction. Reject conversion while explicit crease tags remain rather than return silently rounded geometry. Use the existing mesh output for a finite-level preview. This is an intentional safety/behavior change. General preview remains at most three subdivision levels, not a true limit evaluator; high finite sharpness may therefore appear hard in that preview.

## Public references and comparison conditions

- https://www.rhino3d.com/features/ — Rhino product feature scope.
- https://docs.mcneel.com/rhino/8/help/en-us/seealso/sak_subd.htm — Rhino 8 smooth/crease/corner/dart classification and boundary creases.
- https://docs.mcneel.com/rhino/8/help/en-us/commands/crease.htm — Rhino 8 soft creases use a different model; even 100% soft crease is not a hard crease.
- https://www.cs.rpi.edu/~cutler/classes/advancedgraphics/S09/papers/derose_kass_truong_98.pdf — DeRose, Kass and Truong (1998), mathematical sharpness and subdivision rules.
- https://opensubdiv.org/docs/subdivision_surfaces.html — public OpenSubdiv subdivision/limit and semi-sharp concepts. Its conventions (including infinite sharpness) are not copied as NODES semantics.
- https://www.graphics.stanford.edu/~niessner/papers/2012/3feature/niessner2012feature.pdf — published feature-adaptive subdivision, fractional interpolation and decay concepts.
- https://www.microsoft.com/en-us/research/publication/approximating-catmull-clark-subdivision-surfaces-with-bicubic-patches/ — Loop/Schaefer technical report (published work 2008), approximate bicubic patches near extraordinary regions. No crease guarantee for current ACC path.

References are mathematical descriptions and public product documentation, not copied implementation. Rhino 9 new-feature page could not be retrieved reliably; no Rhino 9 or GH1/2 behavioral oracle was run.

## Verification and evidence

Six regression tests added to tests/nurbs_kernel.rs and tests/persistence_tests.rs: dart/crease/corner masks and child edges; open boundary and replay; conversion error/cancellation; fractional masks, decay, override and invalid weights; extraordinary vertex convergence; actual project save/reload/re-edit and downstream mesh evaluation. Tests are added, not yet claimed passing.

Independent mathematical reference: exact rational arithmetic (Python fractions, development-only, no application dependency), 40 mm cube, control vertex 0 at (-20,-20,0), oriented quads, valence 3. Expected first-level counts V=26, F=24; smooth/dart vertex (-100/9,-100/9,80/9); two hard creases (-15,-15,0); three hard creases (-20,-20,0). Smooth edge midpoint stencil gives (0,-15,5), hard (0,-20,0), half-weight (0,-17.5,2.5); half-weight two-edge vertex (-235/18,-235/18,40/9). Limit vertex (-10,-10,10); successive infinity-norm errors 10, 10/9, 5/27, 5/162 mm (level 3 approximately 0.030864 mm). This is a reference computation, not a measured Rust result or a whole-surface error bound.

Local environment lacks cargo/rustc/rustfmt and direct GitHub DNS access; GitHub connector is available. No local Rust compilation, fmt, Clippy, tests, GUI launch, performance measurement, or external Rhino oracle. Earlier branch CI runs were superseded by subsequent commits; verify the actual head on GitHub Actions. No main push, force push or merge.

## Resume

1. On the current PR head, run CONTRIBUTING.md gates: cargo fmt --all -- --check; cargo check --all-targets --locked; cargo clippy --all-targets --locked -- -D warnings; cargo test --all-targets --locked; cargo build --release --locked --bins. Inspect Windows and Linux Check results. Correct failures in focused commits, then re-check the merge base and conflicts.
2. Open Windows cage editor: box -> cage edit -> mesh, select edge, set finite crease 1.5, subdivide twice; save/reopen .morph and edit again. Verify hard/finite overrides, zero removal, undo/redo, preview and conversion error. Validate .morphpart and CLI separately.
3. Next independent units: arbitrary manifold cage and topology/semantic IDs, sphere fixture and pathological valences, adaptive/true limit evaluation with patch UV/derivatives/normals and bounded approximation error, crease-aware NURBS conversion, Windows speed/memory measurements. Explicit vertex/corner sharpness and external Rhino/GH numerical comparisons remain unimplemented/unverified. Coordinate shared persistence/registry changes with other branches.
