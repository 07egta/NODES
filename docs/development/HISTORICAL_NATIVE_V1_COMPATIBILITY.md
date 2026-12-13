# Historical native v1 project compatibility

Inspected main: `ce63f51c848f4d91eea199396165a292f2e11f2d` (2026-12-09). Scope: ordinary desktop/native `persistence::load` and separate-path `save`, not GH/GHX, experimental tagged v2, or GUI automation.

## Provenance and expected results

The six files in `tests/fixtures/historical_native_v1/` are copied by **original Git blob SHA**, unedited and not regenerated from current templates. They span the original Morphlet 0.1.0 import to the later development fixtures. Git blob identity, source JSON inspection, and current decoder source were checked; Rust runtime results remain pending until CI runs the tests. These are repository examples/fixtures, not private user projects.

| Frozen file | Original commit/path | Original blob | Authored data to retain | Runtime |
| --- | --- | --- | --- | --- |
| `morphlet-02.morph` | [8573075 / examples/02.morph](https://github.com/07egta/NODES/blob/857307537096a86340f55dd8bed47bca8bffd87b/examples/02.morph) | `4cacafba27cb9f3fcc704921ec38ede0cc1fe451` | 4 nodes; sphere / move / radial array / output | Not yet run |
| `morphlet-03.morph` | [8573075 / examples/03.morph](https://github.com/07egta/NODES/blob/857307537096a86340f55dd8bed47bca8bffd87b/examples/03.morph) | `4009faf2c45de2d840c5c0ab4b7e6776471f6a8d` | 4 nodes; star / extrusion / twist / output | Not yet run |
| `circle-divisions.morph` | [6054b59 / examples/curves/11-circle-divisions.morph](https://github.com/07egta/NODES/blob/6054b591376c9d70ef7ea780261455dd3e18a8fa/examples/curves/11-circle-divisions.morph) | `e5ba842db68b3ec798a8914d378912176deeafe1` | 3 nodes; one source, two consumers | Not yet run |
| `gui-signed-zero.morph` | [25f981b / docs/development/omega-gui-signed-zero.morph](https://github.com/07egta/NODES/blob/25f981b794e3e0f037cd664915ce144347b49f40/docs/development/omega-gui-signed-zero.morph) | `f176dcf32b024e2c93275a35e4fca26edc7a24e8` | 2 nodes; negative zero and dormant +0.0, nonintegral viewport | Not yet run |
| `schwarz-p.morph` | [df9daf6 / examples/implicit/schwarz-p.morph](https://github.com/07egta/NODES/blob/df9daf6901603dd4423693f4de0ed68089eaf2b2/examples/implicit/schwarz-p.morph) | `3cbc3bff6b0dc40128c605faa3f677ecdee9da42` | 2 nodes; legacy library alias remains serialized | Not yet run |
| `short-knot-span-baked.morph` | [adc37ea / tests/fixtures/short-knot-span-baked.morph](https://github.com/07egta/NODES/blob/adc37eaeb0274f7fbdadf25205a947d9064080b5/tests/fixtures/short-knot-span-baked.morph) | `77c85ca29c0383096b878100f1a463044e2dd622` | 2 nodes; baked branch, NURBS knots/weights/control points, signed zero | Not yet run |

## Field compatibility matrix

The expected contract is based on the pinned `src/persistence.rs`, `src/model.rs`, and `src/compatibility.rs`; it is not a claim that all historical documents are supported.

| Field / format | Current behavior from source | Loss / boundary | Fixture coverage |
| --- | --- | --- | --- |
| v1 header, project name, node ID/kind/name/order, next_id, input key/source and preview | Deserialize into current model; save v1 | No authored fields expected to disappear in the six frozen files | Exact full JSON semantic comparison after save-as and reopen |
| Node parameters | f64, float_roundtrip enabled | No precision loss expected for the finite fixture values; -0.0 distinct from +0.0 | All six, explicitly signed-zero GUI and baked data |
| Canvas pan, zoom, node position | f32 in persisted model | Decimal formatting can change; compare f32 storage bits | All six |
| Baked tree data and links | Existing optional baked payload | No authored payload changes expected for the frozen NURBS fixture; this is a serialized-data check, not proof of geometric equivalence | Baked fixture |
| Removed library shelf aliases | Enum variants retained; shelf omits obsolete aliases | Alias remains loadable, no rename expected for Schwarz P | Schwarz P fixture |
| Missing later optional fields | Missing controls, clusters, groups, notes, script, cluster reference, off, baked default empty/none/false | Absent in original; not recovered data; empty defaults are omitted on save | Six documents (baked present in one) |
| Legacy ClosestPoint input names | points -> candidates, targets -> queries; associated tree-port parameter keys normalized | Old spelling replaced; conflicts are rejected, not overwritten | Source review only; migration-specific tests/implementation in existing PRs |
| Obsolete list-only __data_matching option | Removed for nodes meeting both ordinal/list-access conditions, after validation | Stored option is intentionally dropped; source says it was ignored | Source review only; no verified historical example with this option selected |
| Unknown root/node/graph fields, unknown enum, unsupported schema version | Strict deserialization / schema check; reject instead of silently dropping | Cannot open incompatible file via ordinary reader. Original bytes should remain untouched on rejection; not editable placeholders | Existing malformed/reference integrity coverage, not retested here |
| Formatting / whitespace / map key order | JSON serialized anew | Byte-identical saved copy not promised; original fixture bytes must remain unchanged | All six |
| GUI view beyond persisted pan/zoom, full evaluated geometry parity, unknown plug-in nodes, tagged v2 | Not established here | Cannot claim compatibility for untested data | Out of scope |

## Regression and isolation

```sh
cargo test --locked --test historical_native_v1
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

Each case copies its frozen original to an isolated temp directory, loads it through the actual file API, saves to a separate new file, compares all authored JSON fields (arrays in order, small numeric IDs and f64 bits, f32 view/position precision), reopens the copy, and checks the original bytes are unchanged. No new schema, dependency, persistence implementation, GUI, evaluator, or existing fixture edits.

Existing `tests/persistence_tests.rs` already opens/evaluates shipped examples and synthetic old graphs, so this suite does not repeat evaluator tests. Related open drafts #939/#1209 own native v1 migration and nested/baked integrity; #1117/#1118/#1225/#1448 own PortId/tagged-v2 integration; #1179 owns a synthetic merge-gate preservation fixture; #1598/#1675 cover tagged identity/roundtrips; #1820 covers malformed references. The new scope is frozen **actual historical source blobs**, full authored-field comparison through the ordinary v1 file API. No changes to those PRs. Searches cannot rule out all concurrent work.

## Verification status

Local Rust/Cargo/rustfmt unavailable and direct Git DNS resolution failed in this runtime. Six regression cases authored, not executed locally. A scoped CI job checks out the exact PR head (not the merge ref), checks formatting, and runs this integration test on Linux. The existing Check workflow separately tests the PR merge checkout on Linux/Windows. Record actual run state and exact head SHA in the Draft PR; do not equate pending CI with a pass. Windows GUI and historical binary execution are not certified.
