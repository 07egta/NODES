# Point coordinate contract (2026-12-08)

## Scope and compatibility boundary

This audit is pinned to main `29305e2b9b9015ac1143966cab004438eed03623`.
It covers Cartesian point construction/extraction and world-origin polar,
cylindrical and spherical conversion. It does not add a Plane value, alter the
unit-management foundation, change Data Tree evaluation, or migrate saved
project schemas.

| NODES node | Contract on the audited base |
|---|---|
| `Point` | Construct Point from world X/Y/Z coordinates. |
| `PointComponent` | Legacy single-axis extraction (0=X, 1=Y, 2=Z). It is not the three-output Deconstruct Point component. |
| `PointPolar` | Spherical construction around the world origin. Existing input angles are degrees on the audited base. |
| `PointCylindrical` | Cylindrical construction around the world origin. Existing azimuth input is degrees on the audited base; height is world Z. |
| `PointToPolar` | Spherical decomposition: azimuth, elevation, radius. Both angles are radians; radius uses the same length unit as the input point. |
| `PointToCylindrical` | New NODES inverse: azimuth (radians), XY radius, world Z. |

The separate Draft PR #871 adds an optional radians input to the two existing
constructors while preserving the legacy degree default. This change does not
duplicate or depend on that PR; the regression fixture explicitly converts
radian outputs to degrees before calling the legacy constructors. If #871 is
integrated, its radians option also permits direct angle wiring.

The public GH1 signatures differ in one important respect: Point Polar and
Point Cylindrical take a base Plane, and their angle inputs are radians.
To Polar takes a coordinate-system Plane and returns Phi, Theta and Radius in
radians. NODES intentionally remains world-origin based here because Plane
values are outside this task. The new PointToCylindrical node is a NODES
convenience inverse; it is not presented as a one-to-one GH1 component mapping.

The separate multi-output Deconstruct Point contract remains owned by Draft
PRs #1119 and #1227. This change only tests the existing Point constructor and
legacy scalar PointComponent path; it does not duplicate or prematurely
register the staged X/Y/Z grouped outputs.

## Coordinate definitions

For Cartesian point \((x,y,z)\), define

\[
\rho = \operatorname{hypot}(x,y), \qquad
r = \operatorname{hypot}(\rho,z)
\]

\[
\phi =
\begin{cases}
0 & x=y=0 \\
\operatorname{wrap}_{[0,2\pi)}(\operatorname{atan2}(y,x)) & \text{otherwise}
\end{cases}
\]

\[
\theta =
\begin{cases}
0 & r=0 \\
\operatorname{atan2}(z,\rho) & \text{otherwise}
\end{cases}
\]

The spherical output order is \((\phi,\theta,r)\). The cylindrical output
order is \((\phi,\rho,z)\). Azimuth is counter-clockwise from +X toward +Y.
Elevation is measured from the XY plane, positive toward +Z. Distances are not
angles and are not converted by the angular unit convention.

For construction, the legacy degree inputs are converted to radians before
applying the standard formulas:

\[
x=r\cos\theta\cos\phi,\quad
y=r\cos\theta\sin\phi,\quad
z=r\sin\theta
\]

\[
x=\rho\cos\phi,\quad
y=\rho\sin\phi,\quad
z=h
\]

## Canonical singularities

- Origin: spherical \((0,0,0)\), cylindrical \((0,0,0)\).
- Positive/negative Z axis: azimuth is canonicalized to 0; spherical elevation
  is \(+\pi/2\) or \(-\pi/2\); cylindrical radius is 0 and Z is preserved.
- Negative X axis: azimuth is \(\pi\).
- Negative Y axis: azimuth is \(3\pi/2\), not \(-\pi/2\).
- The azimuth interval is \([0,2\pi)\); a rounded value equal to \(2\pi\)
  is normalized to 0.

Azimuth is mathematically undefined on the Z axis and both angles are
undefined at the origin. Choosing zero is a deterministic representative,
not a claim that those angles are unique.

## Analytic fixtures

| Cartesian point | Spherical \((\phi,\theta,r)\) | Cylindrical \((\phi,\rho,z)\) |
|---|---|---|
| (0, 0, 0) | (0, 0, 0) | (0, 0, 0) |
| (2, 0, 0) | (0, 0, 2) | (0, 2, 0) |
| (0, 2, 0) | (\(\pi/2\), 0, 2) | (\(\pi/2\), 2, 0) |
| (-2, 0, 0) | (\(\pi\), 0, 2) | (\(\pi\), 2, 0) |
| (0, -2, 0) | (\(3\pi/2\), 0, 2) | (\(3\pi/2\), 2, 0) |
| (0, 0, 2) | (0, \(\pi/2\), 2) | (0, 0, 2) |
| (0, 0, -2) | (0, \(-\pi/2\), 2) | (0, 0, -2) |
| (3, 4, 5) | (atan2(4,3), \(\pi/4\), \(\sqrt{50}\)) | (atan2(4,3), 5, 5) |
| (-3, -4, 5) | (\(2\pi-\operatorname{atan2}(4,3)\), \(\pi/4\), \(\sqrt{50}\)) | (\(2\pi-\operatorname{atan2}(4,3)\), 5, 5) |

Rust regression tests exercise these analytic values, both inverse
constructions, axis/pole/origin singularities, a value immediately below the
2π seam, invalid/nonfinite points, and graph-level XYZ construction plus the
legacy scalar component extraction.

## Public references

- GH1 Construct Point: https://grasshopperdocs.com/components/grasshoppervector/constructPoint.html
- GH1 Deconstruct: https://grasshopperdocs.com/components/grasshoppervector/deconstruct.html
- GH1 Point Polar: https://grasshopperdocs.com/components/grasshoppervector/pointPolar.html
- GH1 Point Cylindrical: https://grasshopperdocs.com/components/grasshoppervector/pointCylindrical.html
- GH1 To Polar: https://grasshopperdocs.com/components/grasshoppervector/toPolar.html

These are published component signatures, not measurements from a live
Grasshopper runtime. The fixtures are independent analytical expectations;
they do not establish exact GH runtime parity or certify GHX round trips.
