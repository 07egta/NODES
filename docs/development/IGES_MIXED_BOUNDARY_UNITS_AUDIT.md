# IGES mixed boundary and partial-read contract

Base: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Scope is root integration tests and independently authored
IGES 5.3 data only. No changes to STEP, IGES production codecs, shared
NURBS/B-rep, CI, dependencies or earlier fixtures.

## Independent fixtures

| File | Records | Entities | Expected |
| --- | ---: | ---: | --- |
| stadium-mm.igs | 35 | 9 | Identical planar stadium in physical mm |
| stadium-inch.igs | 35 | 9 | Identical planar stadium in physical mm |
| box-inch.igs | 185 | 60 | Closed six-face 2 x 3 x 4 inch box |
| box-with-ruled-inch.igs | 212 | 69 | Same box plus an unsupported ruled trim |

The stadium has two straight sides of length 50.8 mm, one analytic semicircle
of radius 25.4 mm, and two exact rational quadratic quarter circles with middle
weight sqrt(1/2) and knot interval [2,5]. The planar Type 128 carrier is
trimmed through 102/142/144. The expected area is (4 + pi)*25.4^2 =
4607.469916390 mm^2 and perimeter is (4 + 2*pi)*25.4 =
261.192906802 mm. The carrier is larger than the trim.

The box is six independently authored Type 190/144 planar faces with line
boundaries, not a NODES export. Bounding corners are (127,-177.8,279.4)
and (177.8,-101.6,381) mm. Analytic area 33548.32 mm^2 and volume
393289.53599999996 mm^3. A Type 118 form 1 ruled rectangle with its own trim is
added outside the box in the mixed case. The permissive kernel must report the
unsupported carrier and retain the unaffected box, while the strict NODES
public entry points must reject the incomplete result. This does not audit
independent unreferenced curves or carriers (see #1562).

A separate native extrusion combines two straight sides, a semicircle and a
noncircular cubic Bezier. The cubic contributes 240 mm^2 by integrating
x dy; total analytic volume is (640 + 50*pi)*30 =
23912.388980385 mm^3. Require output Types 100, 110,
126, 186 and mm declaration, then reimport and compare volume.

## Status and limits

Independent generation checked ASCII 80-column records, D/P ownership,
parameter start/count and terminators for each fixture. This is structural
verification, not a native geometry or external CAD run. Exact geometry
tests are proposed and not ignored. Open-sheet import is tested at the
kernel boundary only; open-sheet export and standalone wire exchange are
not claimed. Existing exporter emits mm, not the original source unit.
No Rust, cargo, rustfmt or direct Git DNS was available locally. Check exact
head and merge candidate separately before review. No merge.

Related work: #1562 transform/standalone wire; #1432 trimmed nonplanar
rational sheet/hole and UV-only behavior; #1097 fixed-record corruption and
lofted hollow solid; #840 spline property and open-sheet export guard;
#603 named length units; #580 mirrored arc; #576 authored ellipse;
#615 linear paths; #515 support reference classification; #719 integration.
The new fixture paths and tests are independent.

Reproduce: `cargo test --locked --test iges_mixed_boundary_units -- --nocapture`.
Reference: [IGES 5.3 public specification](https://www.paulbourke.net/dataformats/iges/IGES.pdf)
(types 100, 110, 118, 126, 128, 142, 144, 190; Global 14/15).
No upstream implementation copied.
