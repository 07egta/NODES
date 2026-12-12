# IGES mixed offset surfaces and numeric unit audit

Base: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Scope: independent fixtures and root tests only. No production changes, dependencies, STEP translator edits, or common kernel edits. Refs #261 (partial).

## Independent fixture oracle

Five original ASCII IGES 5.3 files, written without the NODES exporter. Fixed record syntax, Global G14/G15, Types 128/140/144 follow:
- https://fileformats.org/3d/cad/iges/file/
- https://fileformats.org/3d/cad/iges/geometry/

Box: six oriented bilinear Type 128 patches with Type 144 natural outer boundaries; raw extents (1,2,3) to (3,5,8). Same raw values, explicit numeric units 2 (mm), 1 (inch), 10 (cm). Expected area 62*s², volume 30*s³ and centroid (2,3.5,5.5)*s mm, s=1,25.4,10. Export policy is millimetres, not preservation of the original label. Two repeated strict reimports per unit are asserted, not yet run.

Mixed unsupported: mm box plus two Type 140 offsets of separate planar Type 128 patches. Positive offset +1, area 6; negative offset -2, area 8. Each explicitly wrapped in Type 144. Both are valid IGES entities but unsupported by current translator; native partial result must retain only the closed box and identify both wrappers and supports (DE 29/27, 35/33). Strict NODES document and geometry entry points must reject, not emit the box as successful complete import. Unsupported-only uses same two offsets without the box; must fail. Source reports the first warning only when no body can be made. Standalone unsupported-root detection remains out of scope.

## External run (OCP 7.9.3.1 / OCCT)

Executed all five independent files with IGESControl_Reader, TransferRoots, BRepCheck_Analyzer, BRepGProp.SurfaceProperties, AddOptimal bounding box and Sewing(1e-5 mm). All five imported and were valid. Numeric boxes were six faces and zero free edges after sewing; signed sewn volumes 30, 491611.9199999999, 30000 mm³ (mm, inch, cm); areas 62, 39999.92, 6200 mm². Bounds agreed within 1.1e-7 mm. Mixed unsupported eight faces, area 76; unsupported-only two faces, area 14; z minimum -2 mm in both. Do not interpret the signed volume of an open compound as physical volume. External results are not NODES results. All five final Git blobs are byte-identical to OCP inputs. No external code or dependency added.

## Coordination / limitations

Parallel #1729 was discovered at post-declaration search. It has priority on mixed Type 100/110/126 boundaries, ruled Type 118 warning, and curved prism export. These cases were removed from this PR (including the initial mixed curve fixture); this PR retains only natural closed Type 128 box unit/roundtrip qualification and Type 140 positive/negative offset warning and partial import. #1097 fixed records/freeform roundtrips; #840 exact spline writer/open-sheet policy; #1432 trimmed rational sheet; #1562 transforms/standalone wire loss; #603 named units; #580 mirror; #576 ellipse; #615 linear paths; #515/#719 support-reference and integration. No reimplementation of their fixes. Circle/line/mixed spline-boundary and ruled-surface audit is delegated to #1729, not independently qualified by final patch. No change to unit code, geometry, production warning logic, or open-sheet export.

Local cargo/rustc/rustfmt unavailable; direct GitHub DNS unavailable. Run `cargo test --locked --test iges_mixed_surface_audit` on exact head, and check hosted Linux/Windows. Keep Draft.
