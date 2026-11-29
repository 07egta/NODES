# Ω067 — ケージ操作ギズモ

Base: `ab17547975373da0faecff34fb2eb3cfb9d5b12a` (main, 2026-11-29 JST). AGENTS, CONTRIBUTING, Cargo.toml, coverage, roadmap, status and architecture reviewed; their content and cage/viewport/app sources were unchanged from e0ba6a0. Open PR #181 (precision input) and #211 (UI polish) touch app.rs, so avoid app/model/schema/registry changes. #183 and #218 concern other subsystems. No matching open gizmo PR found at search time. ChatGPT is the sole implementer in this session.

## Scope
Existing `src/cage_edit.rs` records `EditOp` in the cage-edit node script and already supports multiple picks, XYZ numeric movement, scalar scale and face extrusion. Viewport consumes picks/drags. Improve constrained movement, precision and safe cancellation in this path before extending to arbitrary graph parameters. Keep existing edit serialization and evaluation path. Avoid duplicating geometry in a separate mutable document. Arbitrary point/number binding, local frames, rotation, NURBS U/V/N and general B-rep extrusion are separate pending work.

## References and independent mathematics
- [Rhino 8 Gumball official behavior](https://docs.mcneel.com/rhino/8/help/en-us/commands/gumball.htm): axis/plane translation, numeric entry, rotation/scale, fine adjustment; behavior only, not implementation or icons. Rhino 9/GH2 equivalence not claimed.
- Screen-axis least squares: for projected direction u and screen delta d, t=(u·d)/(u·u). Reject degenerate projections instead of amplifying noise; world plane movement solves a two-column linear system. Use deterministic independent fixtures, not proprietary implementation.

## Validation
Local checkout is unavailable (container DNS cannot resolve github.com, no cargo on PATH). GitHub connector is available and authorized; branch commits/PR only. CI and native interaction evidence are pending; no merge or compatibility claim. Follow CONTRIBUTING quality gates and test on native Windows before review-ready.
