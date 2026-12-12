# IGES mixed carriers and coincident seams

Base: b6e148016e1a7a6c5827b76f21647addb8bc2685. Audit-only. The original
draft covered mixed arcs/curves, numeric units and Type 118 partial import.
Concurrent earlier PRs #1729 and #1736 cover these cases, so that work is
removed here. See them for the wider request; #1562 covers independent
wire/transform loss; #1432 covers nonplanar trimmed rational sheets.
No change to production IGES, STEP, shared geometry, CI or dependencies.

## Independent geometry

Three original inch fixtures, 181/181/214 ASCII 80-column records and
58/58/69 entities. All have a closed six-face box with five analytic
Type 190 plane carriers and one oversized Type 128 planar B-spline carrier
trimmed by Type 144. One coincident boundary is represented as a Type 110
line on one face and a rational Type 126 quadratic spline on its neighbor.
The endpoints and middle control lie on the same straight segment. Knots
are [2,2,2,5,5,5]. The two positive weight triples are (1,2,1) and
(1,2,3); these change speed, not the geometric locus. At normalized t=0.5,
the symmetric curve lies at x=6 in; asymmetric at x=6.25 in. The other
face's linear midpoint is x=6 in; this 6.35 mm difference exceeds the
current sewing midpoint tolerance, so source inspection predicts an
open-body diagnostic. It is not a native measured result.

Physical box dimensions 50.8 x 76.2 x 101.6 mm, area 33548.32 mm^2,
volume 393289.536 mm^3; bbox (127,-177.8,279.4) to
(177.8,-101.6,381) mm. The third file adds a separate rectangular sheet
with a uniform Type 130 offset curve as one trim edge (base line at y=-1
in, +1 in offset along +y). The sheet's intended area is 3870.96 mm^2.
This targets the unsupported *curve in a supported carrier*, not
the unsupported Type 118/140 surfaces covered by #1729/#1736.

## Evidence

Independently generated local bytes pass all record-width, D/P ownership,
parameter count and terminator checks. OCP 7.9.3.1 actually transferred
all three: symmetric 6 faces, asymmetric 6 faces, offset mixed 7 faces;
all shapes BRepCheck valid. Independent sewing produced one closed six-face
box shell for each and valid solid, zero free sewing edges reported.
Measured box volumes 393289.5360000001 / 393289.53600000025 /
393289.5360000001 mm^3 and areas 33548.32000000001 /
33548.32000000002 / 33548.32000000001 mm^2 respectively.
The extra face is NOT an independently verified bounded sheet: additional
OCP surface integration returned 8e100 mm^2 rather than the intended
3870.96 mm^2. OCP transfer diagnostics report disconnected Type 102
boundary curves (DE133) and invalid Type 142 representations (DE135).
BRepCheck validity alone did not detect this loss of the trim. The third
fixture is therefore a negative warning/partial-read probe only; its
extra boundary interoperability and validity are not established. Only
its six unaffected box faces have a numerical reference. These are
independent reference results, not native NODES geometry measurements.

Expected fixture Git blob hashes (compare exact committed bytes):
- symmetric-inch.igs: 0f71b035d897bc44a986cdf51089494778024a20
- asymmetric-inch.igs: 0e8f04e912988f0513334fd1117275fe3a2ad04c
- offset-trim-inch.igs: 2b661010394e13e497b5e153e00e6d538f1e8d94

Three default tests: positive symmetric mixed-carrier sewing and two
roundtrips; asymmetric geometry must either be completely correct or
explicitly rejected; Type 130 partial result and strict rejection.
An ignored strict asymmetric qualification can be explicitly run to
measure the unresolved geometry defect, not counted as a pass.
No Rust compiler, cargo, rustfmt or direct Git DNS available locally.
Native execution/CI is not yet verified. Do not merge or claim support
for standalone wires, open sheet export, or every IGES entity.

Run:
- cargo test --locked --test iges_mixed_boundary_units -- --nocapture
- cargo test --locked --test iges_mixed_boundary_units -- --ignored --nocapture

Reference: [IGES 5.3](https://www.paulbourke.net/dataformats/iges/IGES.pdf)
Sections 4.13, 4.23, 4.24, 4.25, 4.32, 4.34, 4.50. No upstream code copied.
