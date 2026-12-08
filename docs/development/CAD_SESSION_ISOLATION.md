# Independent normal-CAD isolation (integration prerequisite)

Starting main: `b6e148016e1a7a6c5827b76f21647addb8bc2685` (2026-12-08).
Pinned stacked base: #1471 `0f0709de83fa3ecdfc2fdeb8e8bfe76d51000b61`
(on #1134). Main has neither independent scene nor normal-CAD viewport selection.
#1128's workspace shell still uses node selection; #1016/#1418 own separate
node-preview layers; #1471 explicitly has no renderer/picker integration.
#1673/#1680 provide management-list focus, not geometric selection.
#1801 audits this missing prerequisite. #1665 owns layer tree display.
No production layer, node-preview, persistence, geometry, or evaluator changes.
Do not merge into either main or the prerequisite branch.

## Implemented contract

CadIsolation is session state only. On begin, capture live, effectively
selectable CAD ObjectIds, not node IDs. Hidden (including inherited hidden),
locked, missing and duplicate IDs cannot broaden visibility. Empty/invalid
requests leave the mask unchanged; a valid request replaces it. Clear is
idempotent. Effective presentation always comes from the current scene and
only the visible bit is narrowed; no snapshot writes back to the document.
If all isolated objects disappear, keep isolation active (empty view) until
explicit release. Explicit layer edits during isolation are retained when
released, not rolled back. New objects outside the captured IDs stay masked.
IDs are document-local: clear before every document replacement.

## Required host integration (not implemented)

- One mask owned by the normal-CAD workspace/document, shared across views.
- Explicit Isolate selected / End isolation commands and active indicator.
  Empty selection disables entry; End stays available even if targets are gone.
- Use the filtered presentation for independent CAD drawing and picking
  before candidate ranking, and retain existing lock rules; never apply it
  to node-preview objects or node canvas selection.
- Clear before successful new/open/recovery/close and on leaving normal CAD;
  canceled/failed document operations must not clear the current mask.
- No persistent state, dirty flag, undo history entry or layer mutation from
  starting/ending isolation. Do not use an object-list selection as a substitute
  for the future viewport selection. Decide separately how any future renderer
  cache invalidation observes the visibility transition.
- Actual Windows GUI, multiview, picking, view cache invalidation, project
  replacement and mode transitions remain unverified until those owners are
  integrated. This PR is a tested-contract candidate, not a completed UI.

## Evidence

Run `cargo test --locked --test cad_session_isolation`. Five fixtures use
real scene APIs; they check byte-identical normal-copy save, restoration,
mixed flags, invalid requests, replacement, live changes, stale IDs and the
explicit reset contract. The dedicated workflow checks out the source SHA
and runs this target on Linux and Windows. No local Rust toolchain or direct
GitHub DNS was available; no local test passes claimed. Keep Draft pending
exact-head evidence and real integration.
