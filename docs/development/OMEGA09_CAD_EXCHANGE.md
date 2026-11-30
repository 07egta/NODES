# Ω09 — CAD exchange: strict import and conformance

## Current scope

NODES uses the existing SolidCraft-derived Rust B-rep kernel and vendored truck STEP writer. No new upstream source or dependency is introduced in this change.

| Format | Existing path | Remaining work |
| --- | --- | --- |
| STEP AP203/AP214 | Kernel reader supports geometry subsets | External conformance fixtures and native AP203/AP214 writers |
| STEP AP242 | Kernel reader and AP242 B-rep writer | External conformance and richer metadata |
| IGES | 5.3 B-rep translation and writer | Additional entity coverage and validation |
| STL / OBJ | Mesh import in src/import.rs; STL export | Keep mesh semantics separate from exact B-rep |
| USD B-rep / 3MF / GLB | Not implemented by this change | Audit current adapters, implement and validate missing paths |

Strict document import APIs return the existing StepImport type before flattening into graph values, retaining names, source IDs, product tree, instance placements, colors and body data provided by the reader. Node imports now reject any reported warning rather than silently returning a subset. Some otherwise usable files (including intentionally open shells reported as warnings) will be rejected: this is a conservative first policy, not a complete lossless-import guarantee. The permissive kernel API remains available for inspection. The exact writer uses B-rep rather than exporting the display mesh. IGES body color is now passed to the existing writer.

The STEP index reports unsupported/missing items in shape representations and malformed mapped items encountered during traversal. This does not validate every EXPRESS entity, attribute, detached object, or IGES directory entry. Some repairs in the underlying kernel are not reported as warnings; strict diagnostics are not certification of mathematical equivalence.

## Regression commands

```sh
cargo test --test cad_exchange_regressions
cargo test --test step_io
cargo test --test nurbs_kernel
cargo fmt --all -- --check
```

The new root integration tests generate their own fixtures: duplicate IDs, a mixed supported/unsupported representation, repeated STEP and IGES conversion, colored and placed assembly instances, IGES body color, and centimetre normalization. They are not external CAD compatibility evidence.

## Interoperability fixture plan

Collect original or redistribution-permitted fixtures, with producer name/version, declared units, coordinate conventions, source license, and expected metrics. Do not commit proprietary customer files or claim a producer generated a synthetic fixture.

| Producer | Required examples |
| --- | --- |
| Rhino | trimmed rational NURBS, periodic surface, multi-body AP214/AP242, IGES |
| Fusion | AP242 assembly, rotated instance, color, mm/inch |
| FreeCAD | AP203/AP214/AP242 where available, analytic primitives, voids, fillets |
| Plasticity | STEP curved blends, trimmed surfaces, multi-body |

For each fixture: validate reference integrity, solid/shell count, closure, oriented topology, unit scale, assembly transforms, body/face attributes, sampled analytic/NURBS deviation, volume, area and bounds across at least three round trips. Separate known healing operations from unsupported geometry; never silently triangulate an exact CAD export. Add parser resource budgets and malformed-input cases. Measure wall time and peak RSS on large assemblies separately from correctness.

## Upstream candidates and licensing

Repository metadata identifies monstertruck, solidcore and usd-brep as Apache-2.0:
- https://github.com/virtualritz/monstertruck — compare Rust STEP/B-rep facilities and pinned dependencies.
- https://github.com/tangency-labs/solidcore — evaluate exact Rust B-rep exchange compatibility; avoid a second divergent topology model.
- https://github.com/NVIDIA-Omniverse/usd-brep — investigate USD schema and B-rep data model; port only compatible, audited functionality to Rust.

Before adopting code, inspect the actual pinned revision's LICENSE, NOTICE, nested source and third-party terms; retain required attributions and document modifications. No new code from these three repositories has been copied in this PR.

## Not completed

Native AP203/AP214 export, standalone curve/surface preservation at the application level, comprehensive unsupported-entity errors, assembly-preserving graph export, USD B-rep integration, new mesh format adapters, explicit healing report, performance benchmark, and actual external CAD round-trip tests. The new document APIs preserve available metadata for future graph integration, not the full assembly round trip.
