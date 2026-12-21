# GHX metadata contract audit (read-only fixture)

Baseline main: `b6e148016e1a7a6c5827b76f21647addb8bc2685` (2026-12-08).
This is a self-authored, **GHX-shaped** XML archive using the public
`Archive / Definition / DefinitionProperties / DefinitionObjects / Object /
Container / Attributes / Pivot` convention. It is **not** a Rhino-exported
or Rhino-opened compatibility certificate.

## Current behavior and acceptance boundaries

| Field | `ghx::inspect` | `ghx::convert` to native graph | GHX export |
| --- | --- | --- | --- |
| Supported object type and display name | explicit `component_guid`, `name` | maps type to limited NodeKind; nickname overrides display name | native GHX writer **absent** |
| NickName | explicit field, plus raw XML | maps to `Node.name` | unimplemented |
| Description | retained within serialized `details` and `source_xml` | **not modeled** (loss on conversion) | unimplemented |
| Pivot | parses numeric X/Y, retains original | `f32` native position; tolerances/precision differ | unimplemented |
| DefinitionProperties (document title, description, ID) | retained only as exact `source_xml` | **not modeled** | unimplemented |

The oracle and integration test prove the inspection report's raw XML is byte-for-byte
identical for input and JSON inspection output. That does **not** mean
`convert` followed by a native save can reconstruct GHX. There is no native
GHX serializer on audited main. The fixture intentionally isolates two known
Number Slider components and does not validate arbitrary components or wires.

## Isolation and existing work

- GHX inspection/port parsing in `src/ghx.rs` is unchanged.
- Does not modify wire fan-in/multi-output (#1123/#1117), unknown
  component mapping (#1100/#1453), native persistence (#1045), or
  separate GHX fixtures/export contract (#1234/#1569/#1571/#1572).
- Independent new path prefix `ghx-metadata-contract` avoids overlap
  with existing GHX fixture suites and workflows.
- No dependency or common workflow changes.
- All three test dimensions are separate: XML structural oracle,
  actual `ghx::inspect` JSON evidence, and limited `ghx::convert`
  native name/position evidence.

## Reproduction

```sh
python3 scripts/verify_ghx_metadata_contract.py
cargo test --locked --test ghx_metadata_contract
```

Dedicated CI verifies that the checkout matches the exact PR head SHA.
Check the Actions run for **this head**, not the base SHA, before marking as
verified. Physical Rhino or Grasshopper reopen, document-property editing,
native GHX writer, arbitrary plugin metadata, and f32-exact placement beyond
the fixture values remain unverified or unsupported.
