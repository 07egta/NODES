# Ω092 — CLI evaluation budget

- Owner: ChatGPT, 2026-11-29 JST.
- Baseline main: `ab17547975373da0faecff34fb2eb3cfb9d5b12a` (main CI [46224023149](https://github.com/07egta/NODES/actions/runs/46224023149) was running at inspection).
- Branch: `omega100/092-cli-evaluation-budget`.
- Scope: console entry point, existing CLI process tests, CLI documentation. No dependencies, shared graph schema, geometry kernels, or GUI changes. #197 covers scenario fixtures, #202 owns multiple-output migration; do not duplicate those changes.
- Current CLI already shares graph_api and persistence with the core, validates untrusted graphs, provides transactional edits, and combines explicit Output meshes. Its checked_evaluate currently supplies a constant false cancellation callback.
- Implement optional cooperative evaluation budget in milliseconds, including deterministic zero-budget cancellation and structured failure before save/export. Preserve existing command syntax and exit codes. It is not a hard wall-clock process limit, a sandbox, or cancellation of file I/O. Keep capability restrictions unchanged.
- Reference: [Rust Instant](https://doc.rust-lang.org/std/time/struct.Instant.html) for monotonic elapsed-time measurement; [Grasshopper developer guides](https://developer.rhino3d.com/guides/grasshopper/) and [GH2 overview](https://www.rhino3d.com/stories/grasshopper-2/) distinguish GH1 and GH2; [GH2 component catalog](https://www.rhino3d.com/docs/grasshopper2/specs/) is a public comparison reference, not evidence of CLI equivalence. No Rhino/GH source or SDK adopted; no GH compatibility claim.
- Local shell cannot resolve GitHub and has no cargo/rustfmt on PATH. GitHub connector used for branch/commits; native tests pending CI. No merge until current SHA passes gates.
- Follow-ups beyond this focused PR: explicit output selection/batch manifests, reproducible result digests excluding timings, multi-port migration #202, hard process deadlines and explicit external cancellation.
