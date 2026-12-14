# Persistent CAD layer presentation — #1067, #679, #680 (partial)

Stacked on #1134 head `99aa98472eab0354d94b3a14da100149f8d5b67a`, not main. Main audited:
`29305e2b9b9015ac1143966cab004438eed03623`. This branch does not modify
the upstream branch, geometry codec, drawing/BOM, GPU or viewport implementation.

## Contract

- Independent scene layer definitions are optional and stored through the existing
  Project/CadScene normal copy codec; even empty explicit layers survive reload.
  New paths are slash-separated (max 32 segments, 512 UTF-8 bytes, 1024 definitions).
  No reinterpretation or normalization of malformed legacy object layer names.
  Default/old files omit empty additions; new fields may be rejected by old builds.
- Visibility is AND and lock is OR across ancestors and object flags. Closest
  explicit ancestor color/line type wins; an object opts into layer color, otherwise
  its exact RGBA is retained. Object line override is optional.
- Reuse existing scene IDs and atomic candidate validation/size bounds; geometry
  revisions and reference snapshots are unchanged by presentation edits.
  Direct geometry replacement, transform and deletion refuse effective locks.
  Management edits can explicitly unlock or reassign even locked objects.
  Hidden-but-unlocked direct IDs remain available; geometry exports ignore display.
- Normal Display menu edits stored independent scene attributes. It is deliberately
  labeled as not yet connected to independent-object rendering. Existing node
  preview layers in #1016/#1418 must not be treated as these object layer paths.
  Atomic subtree rename/reparent validates destination, collisions and limits;
  GUI permits adding/editing/removing opaque attribute strings. No attribute
  namespace migration, geometry revision changes or renderer line-pattern algorithm.

## Integration gates

| Gate | Evidence required |
|---|---|
| #1016/#1418 | Preserve existing session node-layer selection and cage guards; add independent object IDs to normal selection, honor effective visibility/lock before picking, do not remap IDs |
| #1134/#1319 | Normal-copy round trip, object attributes, reference/geometry unchanged; resolve old branch conflicts first |
| #1170 vs #1090/#1135 | Choose one shared viewport implementation; preserve four Japanese display modes, old wire shortcut, independent grid/depth; no duplicate merge |
| #679 | Prior-version independent image oracle for shaded/wire; actual hidden-line semantics and translucent ordering; explicit saved-style migration still missing |
| #680 | Real XYZ clipping/render/selection, screenshot, identical source STL and measurements; section stays session-only and does NOT enter project JSON |
| #1067 | Actual CAD renderer uses effective visibility/color/line and selection; camera/style save, object selection STEP/STL, Windows screenshot, integration with existing drawing/annotation APIs (drawing/BOM outside scope) |

## Verification

Run `cargo test --locked --test cad_layer_presentation` and
`cargo test --locked --bin NODES layer_editor_pointer_actions_commit_and_reload`.
Then repository Check: fmt/check/strict clippy/test and Windows build.
No local cargo/rustfmt or direct GitHub DNS available. The headless layer-editor pointer + normal-copy fixture
and Rust tests are authored, not claimed executed. Actual Windows UI unverified.

Manual Windows QA (not executed):
1. Load a #1134 project with independent CAD objects A and B. Open 表示 →
   CAD レイヤー・属性（作品保存）. Create 製品/外装, assign A, keep B separate.
2. Hide/lock 製品, set RGBA, choose dashed line. Child effective flags must inherit.
   Move the subtree to a different valid parent, verify object IDs and opaque
   attributes, and reject moving over an existing destination. Unlock parent
   and verify A's own flags/overrides remain. Check geometry APIs
   refuse locked A; do not confuse stored presentation with rendered pixels.
3. Save, close, reopen. Compare layer paths, effective flags and exact metadata.
   Undo/Redo should restore stored styles, not geometry. Verify no new graph node.
4. After integration with #1170, change display style and section plane X/Y/Z.
   Compare screenshots, actual picking, full measurements and exported STL bytes.
   Reopen and verify section reset (not a saved presentation field).

Existing head CI audit: #1134 Check 47842729121; #1170 Check 47843457045;
#1418 Check 48012877947 each failed formatting, Windows skipped. This stacked
branch incorporates the two known #1134 rustfmt fixes only, and needs new CI.
