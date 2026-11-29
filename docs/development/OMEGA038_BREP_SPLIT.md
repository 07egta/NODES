# Ω038 — B-rep split / section

Base: `e0ba6a0db6947954963824bd88fcb2312ec690fe` (main at inspection, 2026-11-29 JST).

Scope: preserve both sides of plane splits using the existing SolidCraft kernel; reject silent loss of disconnected pieces; add regression fixtures in `tests/nurbs_kernel.rs`. Inspect native topology and section DTO before introducing any new shared types. No node IDs, persistence schema, dependency, vendor source, or other agents' branches changed in the first increment. Coordinate with Ω031–037, PR #153 (intersection), #216 (curve/surface), #99 (mesh topology); this is not mesh repair or Boolean redesign.

`AGENTS.md`, `CONTRIBUTING.md`, `Cargo.toml`, `NODE_COVERAGE.md`, `ROADMAP.md`, `docs/ARCHITECTURE.md`, `docs/development/STATUS.md`, `docs/SOLIDCRAFT_CHANGES.md` inspected. Main Check 46223150981 was running at inspection. Existing SolidCraft 0.26.0 MIT/Apache-2.0 bridge and `split_by_plane` reused; section DTO is result-local, not persistent references. Local environment has no cargo/rustc and cannot resolve github.com; changes are through GitHub connector, local Rust gates unavailable. Keep draft pending actual CI.
