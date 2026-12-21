# Point-only XYZ exchange audit (2026-12-09)

Base: `ce63f51c848f4d91eea199396165a292f2e11f2d`. Draft only; do not merge. Tests only; no production changes.

## Current main, not future format promises

| Route | Points / coordinates | Color | Normals |
| --- | --- | --- | --- |
| `point_cloud::parse_xyz` / `write_xyz` | UTF-8 whitespace-delimited exactly 3 finite f64 columns; ordered duplicates; +/-1e9 coordinate bound; at most 1,000,000 points | Not supported; extra columns rejected | Not supported; extra columns rejected |
| PLY | Existing binary mesh exporter, not a standalone point-cloud reader/writer contract | Optional body palette, not scan attributes | Not established for point clouds |
| LAS / E57 | No supported point-only codec established on this base | Not claimed | Not claimed |

Sources: [point_cloud.rs](../../src/point_cloud.rs), [POINT_CLOUD.md](../POINT_CLOUD.md), [stl_export.rs](../../src/stl_export.rs), [import.rs](../../src/import.rs). XYZ is a dialect, not a universally standardized RGB/normal schema. No unit conversion, transform, deduplication, mesh reconstruction, color invention or normal estimation is part of this audit. XYZ is an in-memory byte/stream API, not a GUI file-picker workflow.

## Coordination

- #1951 owns CG mesh OBJ/PLY cross-format fixtures; #1166, #1435, #1720 cover PLY import and attributes; #1429 covers E57; #806 proposes attributed clouds. These are not assumed available in main.
- #1526 owns out-of-core XYZ inspection and lexer sharing; these tests exercise only existing bounded parse/write APIs. #804, #1310, #1316, #1508 own point-cloud algorithms. No shared paths changed and no unmerged dependency.

## Fixtures

Synthetic authored `tests/fixtures/xyz_point_cloud_contract/scan.xyz` with six records, including duplicate coordinates, signed zero, scientific notation, f64 precision, smallest positive normal f64, bounds, whitespace and comments. Tests use independently enumerated bitwise coordinate oracles and decode emitted records separately from the production reader. Also cover CRLF, empty/single cloud, invalid and attributed records, immediate cancellation, invalid export prevalidation, exact count limit and one above. The input is original synthetic data, not copied from a scanner or a third-party file.

Run `cargo test --locked --test xyz_point_cloud_contract`, then standard Check (fmt, clippy, all targets, Linux and Windows). No Rust/Cargo or direct GitHub clone in authoring container; compilation and product execution are not yet verified. CI observations must identify the exact candidate head and distinguish a queued run from a pass. No claim of actual scan compatibility beyond the tested contract.
