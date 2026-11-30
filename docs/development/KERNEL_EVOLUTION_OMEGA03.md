# KERNEL EVOLUTION Ω03 — native solid validation and solidcore migration boundary

2026-11-29 JST / base `b7cce51949ef229eb655bd004d87ee9880d739ac`. This branch is a first safety increment, not a completed solidcore migration.

## Audit (source review only)

- NODES currently vendors SolidCraft 0.26.0's truck-based `sc-geom`, `sc-kernel` and `sc-sketch`, as recorded in [SOLIDCRAFT_CHANGES.md](../SOLIDCRAFT_CHANGES.md). Existing immutable Body, operation histories, provenance, face removal, shell, thicken, heal, mass and STEP paths should be reused.
- [solidcore source snapshot](https://github.com/tangency-labs/solidcore/tree/43d01b8d600dcc88142fbe6a1314434e3d1fa08a) is a separate SMLib-derived pure-Rust backend, Apache-2.0; retain LICENSE, NOTICE and attribution on adoption. Its repository is an automatic mirror of SolidCraft/solidcore, not an independent upstream.
- [solidcore topology](https://github.com/tangency-labs/solidcore/blob/43d01b8d600dcc88142fbe6a1314434e3d1fa08a/crates/solidcore/src/topology.rs) has typed arena IDs for vertices, edges, loops, faces, shells and use records. [Integrity checking](https://github.com/tangency-labs/solidcore/blob/43d01b8d600dcc88142fbe6a1314434e3d1fa08a/crates/solidcore/src/topology/integrity.rs) checks live references and cached links. Arena IDs alone do not establish persistent semantic IDs across edits or reloads.
- The [SolidCraft snapshot](https://github.com/tangency-labs/solidcraft/tree/c0863c547072b733931cb8c3977ae70b96bdf94a) has a `crates/smlib` wrapper (workspace MIT OR Apache-2.0 source; verify per-file and dependencies when importing). Its `check.rs` already has Basic, Geometry, All, stitched and local checks, and `lib.rs` describes immutable input/error/panic handling. Reuse these instead of duplicating them. The wrapper also depends on solidcore-ops, solidcore-record and SolidCraft geom/profile crates; do not copy UI or branding.
- Upstream [plan/STATUS.md](https://github.com/tangency-labs/solidcore/blob/43d01b8d600dcc88142fbe6a1314434e3d1fa08a/plan/STATUS.md) explicitly dates its 261-unit snapshot to 2026-10-23 (199 green and 61 partial among 260 tested units; 4,186 deferred cases). These are historical upstream results, not current NODES measurements. Face/edge/vertex stubs, trimming cache, Boolean and offset coupling were known blockers. [Current progress site](https://tangency-labs.github.io/solidcore/) and upstream issues still require a separate exhaustive audit. Golden agreement is not mathematical proof.

## Reuse map and priorities

| Area | Existing NODES | solidcore / SolidCraft candidate | Remaining work |
|---|---|---|---|
| Native topology | Body, checked Boolean, topo | topology + integrity, wrapper check | closed shell is necessary, not sufficient; geometry gap and self-intersection audit |
| Stable IDs | history, FaceSource, provenance | typed arena IDs, wrapper history | semantic identity mapping, split/merge ambiguity, serialization/reload |
| Combine/split | boolean, boolean_checked, splitface | boolean, wrapper ops/split | certified result vs empty vs failure; tangent/disjoint/nested cases |
| Face replacement | remove_faces, surface trim/extend | topology/ops, wrapper check | exact replacement/retrim/sew and rollback |
| Shell/thickness | shell, thicken, offset | offset, wrapper ops | wall-touch, thin face and curved offset corpus |
| Healing | heal, sew | heal, integrity | gap budget, small-edge topology and no destructive healing |
| Mass properties | measure_mass (adaptive tessellation) | mass, wrapper measure | analytic/integral oracle, signed volume and centroid uncertainty |
| Nonmanifold | mesh checks, shell condition | topology validation | edge/vertex links and geometry checks independent of display |

## Change in this PR

Reuse the existing checked Boolean closed-native-shell predicate instead of inventing a second topology engine. Cache the predicate for a BrepValue, distinguish it from the watertight preview, refuse nonnative/open inputs for exact Boolean and shell, and refuse open/nonnative outputs from Boolean/shell/thicken. Open B-rep sheets remain valid values; mesh-only imports still retain their historical display and volume behavior. The existing faceted Boolean preview cannot upgrade a nonclosed native candidate. A closed-shell report does not certify geometric coincidence, manifold vertex links, self-intersection, operation accuracy, or mass.

## Verification / migration gate

No local Cargo/rustc or direct GitHub network in this execution environment; no Rust tests, fmt, clippy, upstream goldens, model rendering, or Windows tests run here. Source inspection and GitHub write are separate from runtime evidence. Candidate integration tests: `cargo test --locked --test kernel_evolution_omega03`, `cargo test --locked --test nurbs_kernel`, `cargo fmt --all -- --check`, `cargo clippy --all-targets --locked -- -D warnings`, then CI's full suite. Check crossing cylinders, STEP roundtrip, curved shells and prior SubD thicken tests before merge. Keep changes as a draft pending green CI; no unverified merge. This does not implement solidcore itself.

Next: pin a compatible upstream revision and notices, verify MSRV and full dependency graph, build a separate backend adapter with immutable operation transactions, map topology/identity and structured error types, test old/new exact representations (including roundtrips and no lossy faceted fallback), and only then route selected nodes. Use analytic box/cylinder/Steinmetz and hollow-box oracles, seam/degenerate/gap/nonmanifold fixtures and seeded tolerance perturbations. Preserve saved node IDs and project compatibility. Do not change kernel backend globally before independent differential evidence.
