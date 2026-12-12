# Component registry contract and compatibility audit

## Scope

This maintenance tool reads the compiled `NodeKind` registry, persisted ID
encoding, declared ports, and existing reference inventories. It does not
change node evaluation, GH/GHX parsing, search, Data Tree, or project
migration. It does not use Rhino or execute GH components.

- `examples/component_registry_audit.rs`: deterministic JSON export and
  validation, using the production registry and public GHX inspector.
- `component_id_lock.json`: append-only compatibility baseline for every
  persisted ID, the four existing hidden library aliases, the two known
  legacy input aliases, and the six existing GHX candidate GUIDs.
- The older `coverage_inventory` exporter remains unchanged for consumers of
  its existing schema. The new audit includes actual declared explicit-port
  metadata and distinguishes library entries, hidden legacy kinds and
  definition-only Cluster. It does not substitute a stale exported inventory
  for the compiled registry.

## Run

From the repository root (Rust 1.88+, no new dependencies):

```sh
cargo test --locked --example component_registry_audit
cargo run --locked --example component_registry_audit -- --source-revision "$(git rev-parse HEAD)" > component_registry_report.json
```

PowerShell:

```powershell
cargo test --locked --example component_registry_audit
$revision = git rev-parse HEAD
cargo run --locked --example component_registry_audit -- --source-revision $revision | Set-Content -Encoding utf8 component_registry_report.json
if ($LASTEXITCODE -ne 0) { throw "Component registry audit failed" }
```

The audit emits the JSON even when structural checks fail and returns a
nonzero exit code. Existing all-targets CI runs the example's unit tests.
A supplied revision is provenance from the caller, not proof of a clean
worktree. No external download is necessary for this audit.

## How to interpret the output

- **Errors**: invalid/missing/duplicate registry IDs, lost locked IDs,
  invalid ports/defaults, missing essential metadata, inconsistent
  library visibility/aliases, malformed or duplicate catalog GUIDs,
  dangling mappings, and changed locked GHX candidate identities.
- **Warnings**: empty keywords, descriptions needing manual review,
  absent access metadata, and ambiguous or inconsistent GH2 review links.
  These deliberately do not block registration. A heuristic cannot decide
  whether a description is mathematically sufficient.
- **new_since_lock**: additive registrations, not failures. Append their
  canonical IDs to the lock after reviewing their registration and save
  compatibility. Never remove historical IDs or silently remap hidden nodes
  to their library replacements. A replacement is a discovery hint, not a
  guaranteed lossless migration.
- **registered_without_catalog_or_ghx_reference**: native registered IDs
  with no link in these particular inventories. Many are NODES-specific or
  not yet audited. This is not a count of missing GH implementations.
- **GH1**: curated candidates and GHX candidate recognition are separate
  evidence. GUID recognition is not conversion, evaluator compatibility or
  GH reference verification.
- **GH2**: official documentation public identifiers and curated GUIDs
  remain separate from GH1. An exact name/category match without a GUID
  is only a review hint. The official index includes parameter entities.
  Unknown fields stay unknown. No reference compatibility status is
  upgraded by this audit.
- **Ports**: static input metadata and the existing explicit-port API are
  exported. Cluster instance ports depend on its definition. No evaluation
  or dynamic ports are synthesized by the audit.

When adding a node, add its kind and registration together, provide a
complete specification, and run the audit. When retiring one, keep the
serialized ID and its behavior, document the visible replacement, and
update the alias lock. For a GH mapping, record family, build, documented
identifier and evidence; never invent an identifier from a name. Existing
VERIFIED-catalog oracle checks remain in `tests/grasshopper_coverage.rs`.

## Initial compatibility report (static source/catalog review)

Base: [`3fcf10c7d256823d7da57dfde5fd212e77a98422`](https://github.com/07egta/NODES/commit/3fcf10c7d256823d7da57dfde5fd212e77a98422).
The counts below were computed by reading the pinned enum, all/library
registration policy, GHX candidate match arms and JSON inventories. They
are **not** an execution of the Rust example or a GH reference comparison.

| Item | Count |
| --- | ---: |
| Declared and registered IDs (including Cluster) | 817 |
| Entries in NodeKind::all | 816 |
| Visible library entries | 812 |
| Hidden legacy kinds | 4 |
| Definition-only Cluster | 1 |
| Existing locked GHX candidate GUIDs | 6 |
| GH1 curated candidates / no mapped ID | 101 / 59 |
| GH2 curated candidates / no mapped ID | 35 / 21 |
| GH2 official index entries | 1,419 |
| GH2 official entries with a unique curated review link | 35 |
| GH2 official entries without a unique curated review link | 1,384 |
| Registered IDs without catalog/GHX reference | 774 |

All 817 baseline IDs are unique in the static scan; the historical
299-row exported inventory is a subset. All alias targets and existing
catalog-mapped IDs were found in the baseline ID set. The six GHX GUIDs
match the actual candidate match arms (two GUIDs map to Addition).
No GH2 official row declares a direct NODES ID in this pinned export.

Existing work reviewed: #405 (Curve/Surface scope), #372 (coverage-driven
Flow/Pull work), #348 (merged prior coverage gate), #242 (closed runtime
audit), and open PRs #857, #895, #888, #871, #886 and #809. No files from
those open PRs are edited here. Their later registrations and catalog
updates are expected to be audited additively.

Validation limits: the implementation and tests require the existing Rust
build/CI. The authoring environment had no Rust compiler or Git network
access; the source/catalog consistency checks above were performed through
the repository connector. Formatting, Clippy, compilation and test execution
are not asserted to have passed. A GHX source-literal scan supplements the
locked GUID probes but cannot discover identifiers computed externally or
declared in a different module; extending the mapping architecture requires
extending that audit boundary explicitly.
