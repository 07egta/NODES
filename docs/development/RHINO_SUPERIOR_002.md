# RHINO SUPERIOR Ω002 — stable output endpoint contract

Status: active, first increment only. Base main: `e0ba6a0db6947954963824bd88fcb2312ec690fe`.

## Coordination

Related issue #202 (P0), #78, #143, #155, #190, #195; open PR #212 covers Sets/Trees. Do not add Dispatch or other nodes in this increment. PR #14 and #17 were closed because their old bases conflict with main; their work is not merged. Preserve their lessons, do not overwrite their branches. The current `model.rs`, `engine.rs` and `cluster.rs` still use a single result per node. Consult `MULTI_OUTPUT_MIGRATION.md` and `OMEGA_NEXT_TASKS.md`.

## First increment

- Introduce a borrowed stable output endpoint (node ID + string key), with `result` as the sole currently supported key per the migration design. Old numeric-only connections are unchanged on disk.
- Explicit graph connection and result lookup reject an unsupported output key; do not silently use primary. Preserve existing validation, rollback, exact cache key/revision logic and error messages.
- Use one resolution path for standard, script and cluster consumed inputs. Distinguish a missing result from a failed result and an unsupported output key. Keep disabled nodes' successful empty tree distinct from absence.
- Add regressions to the existing access evaluation suite. No schema, registry, dependencies, Canvas or CLI modifications in this increment; these are subsequent coordinated changes.
- PR17 used numeric port IDs; string keys here follow the current migration proposal, not a claim of compatibility with PR17's experimental files. A persistent schema must be reviewed with #202 before implementation.

## Public research

- GH1 SDK: https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.igh-dataaccess/ — output addressing and item/list/tree distinction; GH1 name/index access is not a NODES serialization contract.
- GH1 Dispatch: https://grasshopperdocs.com/components/grasshoppersets/dispatch.html — independently expected A=[1,3], B=[2,4] for [1,2,3,4] and alternating true/false; no external oracle run.
- GH2 official index: https://www.rhino3d.com/docs/grasshopper2/specs/ — current official index, not proof of GH1 equivalence. https://www.rhino3d.com/stories/grasshopper-2/ distinguishes GH1 and GH2.
- https://developer.rhino3d.com/guides/grasshopper/ — data access and tree matching references. No third-party implementation copied.
- SolidCraft integration #48 is relevant to future geometric outputs, not this graph-only increment; no kernel changes or imported assets.

## Validation environment

Direct git network DNS fails and local cargo/rustc are unavailable; GitHub connector is available. Main combined-status endpoint returned no statuses and the PR-triggered workflow query returned no runs for this SHA; no claim of main CI passing. Run CONTRIBUTING gates in CI and check exact head; no unverified merge. Native GUI, performance and versioned GH oracle are not verified here.

AI: ChatGPT GPT-6.2.
