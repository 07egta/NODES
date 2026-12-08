# Point / XYZ / coordinate conversion contract audit

- Audited base: \`main\` at \`29305e2b9b9015ac1143966cab004438eed03623\`
- Added fixture: \`tests/point_coordinate_contract_dec08.rs\`
- Test command: \`cargo test --locked --test point_coordinate_contract_dec08\`
- Scope: point construction/deconstruction and existing polar, cylindrical, and spherical conversion nodes only.

## Current node map

| NodeKind | Role | Current main contract |
|---|---|---|
| \`Point\` | Construct Point / Point XYZ input | Constructs \`Value::Point([x,y,z])\`; X/Y/Z inputs are in model mm. The input specification advertises a ±100,000 edit range; the shared finite-point gate rejects nonfinite coordinates and magnitudes above 1e9. |
| \`PointComponent\` | Legacy Deconstruct Point | Returns one selected coordinate. Axis 0/1/2 means X/Y/Z. The existing node-local grouped XYZ output schema is staged separately in #1119; its independent Point fixture is #1227. |
| \`PointPolar\` | Spherical-coordinate construction | Inputs are azimuth, elevation and radius; current default angle unit is degrees. Azimuth starts at +X and increases toward +Y; elevation is measured from the XY plane toward +Z. |
| \`PointCylindrical\` | Cylindrical-coordinate construction | Inputs are azimuth, radial distance and world Z height; current default angle unit is degrees. |
| \`PointToPolar\` | Spherical-coordinate decomposition | Returns azimuth, elevation and radius in radians. Azimuth is normalized to [0, 2π). |

The name \`PointPolar\` is potentially misleading: its elevation input makes it a 3D spherical constructor, not a 2D polar-only constructor. The current main has no separate \`PointToCylindrical\` decomposition node; \`PointCylindrical\` constructs a point.

## Analytic conventions

For spherical inputs \`(a,e,r)\`:

\`\`\`text
x = r cos(e) cos(a)
y = r cos(e) sin(a)
z = r sin(e)
\`\`\`

For cylindrical inputs \`(a,rho,h)\`:

\`\`\`text
x = rho cos(a)
y = rho sin(a)
z = h
\`\`\`

For \`PointToPolar\`, the expected decomposition is:

\`\`\`text
azimuth   = atan2(y, x) normalized to [0, 2π)
elevation = atan2(z, hypot(x, y))
radius    = hypot(hypot(x, y), z)
\`\`\`

The analytic fixtures cover:

- Origin: azimuth = 0, elevation = 0, radius = 0.
- Positive/negative X and Y axes, including the negative-X branch cut.
- Positive and negative Z poles: azimuth convention = 0, elevation = ±π/2.
- Cardinal and non-cardinal azimuths; zero radius; negative world-Z height.
- Point -> spherical decomposition -> spherical construction round trips.
- Cylindrical construction -> spherical decomposition -> spherical construction round trips.
- Point XYZ input order and legacy Deconstruct Point axis selection.
- Signed-zero preservation for the direct Point constructor.

The expected values are analytic literals/constants and scale-aware binary64 tolerances. They are not computed by calling the production conversion formulas.

## Angle-unit coordination

On the audited main SHA, \`PointPolar\` and \`PointCylindrical\` consume degrees by default, while \`PointToPolar\` emits radians. This asymmetry is explicit in the node specifications and is pinned by the fixtures.

Open Draft PR #871 already owns an optional \`radians\` input for the two constructors (default 0, preserving degree behavior). This audit does not edit \`src/gh_gaps.rs\` or duplicate that implementation. Its proposed radians mode is not part of the audited main SHA.

## Existing grouped XYZ work

- #1119 stages the node-local grouped output descriptors for \`PointComponent\`.
- #1227 adds independent Point XYZ output-contract tests, including sparse/mixed-depth trees, empty branches, signed zero and invalid input.
- These remain separate Draft PRs. This audit neither stacks on them nor claims graph-level grouped-port routing is merged.

## Scope boundaries and limitations

No production geometry kernel, ordinary CAD drawing behavior, Plane type, unit-management system, Data Tree representation, graph/evaluator foundation, or persistence format is changed. The new tests exercise NODES' ordinary graph/evaluator path and provide analytic expectations; they do not constitute a live Grasshopper runtime comparison. Existing GH compatibility gaps and the unmerged work above remain explicitly staged.
