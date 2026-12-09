# NVIDIA KERNEL EVOLUTION Ω10 — projection acceptance

Base: 220d0c30b52ae1900881662f07766599eca42dcd. Source change: 6077e2f20d389a7fcb09a5fe545305cf76f79660.

## Upstream inventory (2026-11-29)

- NVIDIA USD BRep: 9701dd0cf4b8f4fe379290b3032e9407deb220df (release 1.0.2), Apache-2.0.
- solidcore: 70832f00054e0e17f490cace7a5cb454e4a40015, Apache-2.0.
- SolidCraft: 4ab81121651f8fffa80153a5fb743654667f05db, repository metadata Apache-2.0.
- Monstertruck: 467ac2f50bdca4dd75c6f3d220909443d8853d04, Apache-2.0.
- Truck: 117470c2e2a8ce184177c6d76b41c8dd5b1b2935, Apache-2.0.

## Modification and attribution

NVIDIA [SmPlane.cpp](https://github.com/NVIDIA-Omniverse/usd-brep/blob/9701dd0cf4b8f4fe379290b3032e9407deb220df/source/SMLib/src/SmPlane.cpp), DropPointFast: evaluates 3D gap before accepting a distance-limited solution. Existing NODES planar solver supports skew parameter bases; retained it and added a residual gate in Rust. No C++ dependency or verbatim C++ copied.

solidcore [eval/plan/uv.rs](https://github.com/tangency-labs/solidcore/blob/70832f00054e0e17f490cace7a5cb454e4a40015/crates/solidcore/src/eval/plan/uv.rs): adapted bounded nearest-seed partial selection, deterministic order and up to 32 Newton starts. NODES retains its first four solves and expands only for unsuccessful finite-gap queries. This is not a full port of the cached, knot-aware seed generator. Existing plane branch upstream also omits the gap check; no claim of an upstream fix.

SPDX-License-Identifier: Apache-2.0 (adapted upstream material)

Copyright (c) 2026 The solidcore contributors.
Copyright (c) 2020-2026 NVIDIA CORPORATION & AFFILIATES. All rights reserved.

See root LICENSE-APACHE and [solidcore NOTICE](https://github.com/tangency-labs/solidcore/blob/70832f00054e0e17f490cace7a5cb454e4a40015/NOTICE). No new dependencies. Original SolidCraft notices remain intact.

## Verification

Two kernel unit tests added: skew planar basis and tolerance boundary/invalid values; bounded deterministic seed selection. Existing cylinder projection tests retained. GitHub source reads and commit creation succeeded. No cargo/rustc in current environment, direct git network unavailable; compilation, formatting, clippy, runtime regressions, benchmark and SMLib executable comparison NOT run. Do not merge until CI and kernel-specific tests pass. Suggested commands: cargo fmt --all -- --check; cargo test -p solidcraft-kernel tess::uv::tests; cargo clippy --workspace --all-targets -- -D warnings. No performance or compatibility claim.

## Integration

Existing PRs #235, #286, #289, #290, #291, #296, #298 and #299 cover related numerical guards, native validation, NURBS, projection, Boolean, area quadrature, GPU and unified API. This focused change targets the existing internal tessellation UV solver rather than adding competing nodes or modifying serialization. Check conflicts with concurrent tessellation changes before integration. Next: verify actual difficult seam/helix fixtures and measure solve counts; evaluate knot-aware caching and strict grid budgets, then coordinate the node-facing integration with #299.
