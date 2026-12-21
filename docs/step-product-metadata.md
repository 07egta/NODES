# STEP product metadata interoperability (#261)

This work extends the existing AP242 writer and Part 21 reader without a new geometry backend.
The new API is opt-in. Existing `ExportProduct`, `StepImport`, legacy export signatures and
IGES remain unchanged.

| Item | Status / scope |
| --- | --- |
| Product number, name and description | Authored PRODUCT fields; metadata reader and AP242 writer |
| Revision identifier and description | PRODUCT_DEFINITION_FORMATION fields; AP214 specified-source variant's common fields can be read |
| Definition identifier and description | PRODUCT_DEFINITION fields |
| Occurrence ID, name, description and reference designator | Direct local NAUO links; read graph preserves distinct repeated subassembly occurrences |
| Bodies, colours, rotations/translations and unit normalization | Existing geometry and presentation paths; stricter export check rejects non-rigid/perspective matrices instead of silently dropping them |
| Export schema | AP242, existing millimetre context; not a new AP214 writer |
| Arbitrary properties, PMI, external references, occurrence-specific colour overrides | Not implemented by this change |
| Multiple definition/formation revisions sharing one PRODUCT entity | Reader reports original entity identities; writer still creates a PRODUCT per supplied definition |
| Source-specific unit declarations and source-of-formation enum | Not retained by the new fields; existing geometry is normalized to mm |
| Control characters and supplementary Unicode in explicit product/occurrence fields | Rejected by this strict opt-in export until the existing string writer can encode them without loss (see #529) |

## API

- `step_read_product_metadata(text)` returns product-definition rows and direct occurrence
  relationships with file-local numeric entity IDs. It uses the existing bounded parser.
  Optional attributes distinguish `$` from an empty string. Malformed supported links or
  duplicate entity IDs are rejected. It is a metadata extraction API, not an EXPRESS validator.
- `step_export_products_with_metadata(products, root, header, metadata)` accepts one
  `StepExportProductMetadata` row per product and one occurrence row per child in that
  product's child order. Export rejects mismatched counts, unreachable metadata, duplicate
  specified sibling designators and unsupported characters.
- The pre-existing `step_import` / `step_import_document` APIs provide placed bodies and
  transforms. Read product metadata separately when authored IDs or descriptions matter.
  There is not yet an automatic reconstruction of part-local body geometry from the
  imported world-space body list or a document/UI integration of the metadata graph.
  A caller re-exporting an assembly must provide the correct part-local bodies, placements,
  names and metadata rows, not flatten world-space bodies into a new assembly.

## Verification

`cargo test --locked --test step_product_metadata` exercises an independently authored
AP214-style metadata fixture, AP242 multiple-part and repeated nested assembly export/import,
part numbers and revisions, quoted and BMP Unicode text, optional attributes, colours,
body bounds, volumes, sharing of a source item, malformed references and invalid placements.
The tests are new; compile/Clippy/fmt and execution must be checked by CI.
The fixture is synthetic and does not rely on a proprietary CAD SDK.

Public schema references: [PRODUCT](https://www.steptools.com/docs/stp_aim/html/t_product.html),
[PRODUCT_DEFINITION_FORMATION](https://www.steptools.com/docs/stp_aim/html/t_product_definition_formation.html),
[PRODUCT_DEFINITION](https://www.steptools.com/docs/stp_aim/html/t_product_definition.html),
[NEXT_ASSEMBLY_USAGE_OCCURRENCE](https://www.steptools.com/docs/stp_aim/html/t_next_assembly_usage_occurrence.html).
