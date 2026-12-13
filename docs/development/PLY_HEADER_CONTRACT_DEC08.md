# PLY header and mixed-record boundary audit (2026-12-08)

Base: b6e148016e1a7a6c5827b76f21647addb8bc2685. No production change; this is independent from #1166 (native importer), #1435 (attribute fixtures and direct typed RGB probe), #1224 (placement), #1260 (test isolation), and #1316 (point-cloud sampling). Their changed paths were checked for the principal PLY/export owners. This is not an exhaustive audit of every open PR.

## Main versus proposed import

| Contract | Main source | #1166 candidate source, not merged |
| --- | --- | --- |
| Native PLY input | No extension registration | ASCII, little- and big-endian PLY 1.0 triangle meshes |
| Pure point cloud | Not supported by native import/export | Requires positive triangle face count; no attributed cloud |
| Mixed indexed records | Encoder permits unused vertices or a no-face body when another body has a valid face | Not asserted as a point-cloud import API |
| Vertex RGB | Fixed body palette when selected; no arbitrary per-vertex input field | Typed RGB API, ordinary mesh input rejects RGB rather than discarding it |
| Output | Binary little-endian, double XYZ, uchar RGB optional, uchar/uint triangle list | No new output mode |
| Other properties | No input route; no generic property writer | Unsupported vertex channels/scalars, extra elements, face properties, normals/alpha/intensity rejected |
| Other formats | No ASCII or big-endian output; no generic point-cloud or n-gon codec | No arbitrary polygons or general attribute round-trip |

## New deterministic fixtures

The integration test creates the PLY fixture bytes without using the NODES importer or exporter as a fixture generator. 16 header-declaration cases (including non-UTF8); 3 exact header-length cases (65,535/65,536/65,537 bytes), with a comment containing a false terminator; two byte orders with 4 positive binary controls and 12 same-size invalid face records; 3 ASCII invalid RGB values. The positive geometric oracle is the triangle (0,0,0), (2,0,0), (0,3,0), winding [0,2,1]. The valid comment/obj_info case is distinct from the #1435 independent attribute fixtures. Unsupported scalar types are classified as capability limitations, not necessarily malformed PLY files.

The new export case deliberately prefixes a no-face body with two unreferenced points to one valid triangle. It checks exact signed zero and subnormal bits, body color placement and face index offset [2,4,3], in both plain and colored binary payloads. This does not establish support for standalone point clouds, GUI selection/export, or attribute-preserving import. Expected byte lengths are 133 (5*24+13) and 148 (5*27+13).

When the native extension is absent, import checks require the existing extension rejection and print that the parser was not exercised; they cannot certify an importer. On a checkout integrating #1166, the same fixtures require valid controls to succeed, invalid records to fail with the appropriate diagnostics, and all source bytes to remain unchanged. The English diagnostic fragments intentionally track the candidate contract, not a general PLY standard.

## Verification

- Local Cargo/Rust/rustfmt unavailable, direct GitHub DNS unavailable; no local native Rust execution or format check. Static source analysis only.
- #1166 exact-head query (eb04f0dee87960684b9c1df4ad370fc68c88675a): Check run 47837834381 failed; #1435 (dc34cdde520566a2696d662e8b2435e82108c9b3): exact-head PLY attribute workflow 48013718001 succeeded, ordinary Check 48013717920 failed. Neither proves this PR or the importer works.
- Run `cargo test --locked --test ply_header_contract -- --nocapture`. Dedicated Windows workflow checks the PR head explicitly. Candidate-import combined checkout, ordinary Check, GUI and end-to-end round trip remain separate; report actual CI state in PR conversation.
- No changes to point-cloud neighbors, normals, sampling, mesh validation, import/export production or existing workflows. Do not close #261 or merge this Draft.

