# IGES mixed surface and numeric unit audit

Base: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Scope: independent fixtures and root tests only. No production changes, dependencies, STEP translator edits, or common kernel edits. Refs #261 (partial).

## Independent fixture oracle

All six files are original ASCII IGES 5.3 records, written without the NODES exporter. Fixed record syntax, Global G14/G15, Types 100/102/108/110/118/126/128/140/142/144 use the public descriptions:
- https://fileformats.org/3d/cad/iges/file/
- https://fileformats.org/3d/cad/iges/geometry/
- https://support.ptc.com/help/creo/ced_modeling/r20.8.0.0/en/ced_modeling/OSDM_Main/Files_IGESImportEntities.html

Box: six oriented bilinear Type 128 patches with Type 144 natural outer boundaries; raw extents (1,2,3) to (3,5,8). Same raw values, explicit numeric units 2 (mm), 1 (inch), 10 (cm). Expected area 62*s², volume 30*s³ and centroid (2,3.5,5.5)*s mm, s=1,25.4,10. Export policy is millimetres, not preservation of the original label. Two repeated strict reimports are asserted, not yet run.

Mixed boundary: plane z=3, center (10,20), radius 2; CCW Type 100 semicircle, exact rational quadratic Type 126 quarter-circle (weight sqrt(1/2)), and two Type 110 radial segments in Type 102/142/144. Area 3π mm², one open face, four edges. This verifies curves as face boundaries, not standalone wire support. Existing strict bridge rejects open-body warnings; open sheet export is not claimed.

Mixed unsupported: the mm box plus a finite Type 118 form 1 ruled surface (two line rails, area 4) and a Type 140 offset of a separate planar 128 patch (area 6), each explicitly wrapped in Type 144. Both are valid IGES entities but unsupported by the current translator; native partial result must retain only the closed box and identify both wrappers and supports. Strict NODES document and geometry entry points must reject, not emit the box as successful complete import. Unsupported-only uses the same two surfaces without the box; must fail. Source currently reports first warning only when no body can be made. This does not address standalone unreferenced wire/unsupported-root detection.

## External run (OCP 7.9.3.1 / OCCT)

Executed all six independent files with IGESControl_Reader, TransferRoots, BRepCheck_Analyzer, BRepGProp.SurfaceProperties, AddOptimal bounding box and Sewing(1e-5 mm). All six imported and were valid. Numeric boxes were six faces and zero free edges after sewing; signed sewn volumes measured 30, 491611.9199999999, 30000 mm³ (mm, inch, cm); areas 62, 39999.92, 6200 mm². Bounds agreed within 1.1e-7 mm. Mixed boundary one face and four free edges, area 9.424777961389385 mm² (absolute error about 6.62e-10). Mixed unsupported eight faces, area 72; unsupported-only two faces, area 10. Do not interpret the signed volume of an open compound as physical volume. External results are not NODES results; NODES source/CI status is separate. No external code or dependency added.

## Existing work / limits

#1097 fixed records and freeform roundtrips; #840 exact spline writer/open-sheet policy; #1432 trimmed rational sheet; #1562 transforms and standalone wire loss; #603 named units; #580 mirror; #576 ellipse; #615 linear paths; #515/#719 support-reference and integration. This audit touches none of their paths or fixes and adds a distinct mixed unsupported-support strict/partial contract. No attempt to implement 118/140, patch unsupported root detection, change unit handling, or reproduce reflected/elliptical cases. Existing native roundtrip tests cover basic analytic cylinder/circle export; this new test covers box export plus mixed curve import only. NURBS/circle export on the independently authored mixed open sheet is not qualified. Rust toolchain unavailable locally; direct GitHub DNS unavailable. Run `cargo test --locked --test iges_mixed_surface_audit` on exact head and check hosted Linux/Windows before merging. Keep Draft.
