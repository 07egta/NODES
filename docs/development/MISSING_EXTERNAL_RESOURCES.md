# Missing external resource regression (current native main)

Pinned starting main: `ce63f51c848f4d91eea199396165a292f2e11f2d`.

## Scope

The native `.morph` v1 project records import node paths in `Node::script`.
Project decoding validates the graph structure, not the existence of paths. Evaluation resolves imports separately, so a missing file is a node-local error and a downstream output using that failed source is also an error. Unrelated nodes remain evaluable.

The fixture in `tests/missing_external_resources.rs` exercises:

| Source in otherwise-valid project | Expected missing-reference behavior |
|---|---|
| STL, OBJ, 3MF mesh imports | Project opens; import and its dependent output report errors; independent number remains 42 |
| 3DM mesh import | Same; uses the existing mesh importer |
| STEP exact B-rep import | Same; no silent mesh fallback |
| 3DM exact B-rep import | Same; distinct from the mesh importer |
| OBJ initially missing then restored at exactly the saved path | Re-evaluation with a fresh evaluator succeeds; unchanged project bytes and independent number remain |

These are **external geometry** references, not image resources. The native-main tree does not expose a project-backed external-image import contract; claiming an image test here would falsely expand support. This fixture intentionally does **not** test the unmerged external-link store in PR #1077 or the unmerged lockfile/relink layer in PR #1484.

## Test command

```sh
cargo test --locked --test missing_external_resources
```

## Non-goals / limits

- No new resource manager, auto-relink, file watcher, file-format codec, schema changes or project migration.
- Does not claim automatic refresh in the **same** evaluator instance after file repair: cache invalidation of external paths is a separate concern.
- Does not claim Windows GUI integration, image support, corrupted-file behavior, or support from unmerged PRs.
- CI results must be checked against the PR **head SHA**, not only its branch name.
