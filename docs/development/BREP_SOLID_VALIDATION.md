# Read-only portable B-rep solid audit

Refs #259, #407, #1059. This independent lane is based on main
`b6adb9e7688104acc1971ac87c617ca8b9fc0699`.

`solidcraft_geom::brep::solid_validation::validate_solid(&brep, options)`
returns a serializable report. It accepts the existing portable v3 B-rep and
does not modify it. The structural gate is the existing `Brep::validate()`;
common invalid references/wires get a secondary bounded location lookup.

## Checks and limits

- Edge uses are counted, not deduplicated by face (periodic seams may have two
  uses). Equal traversal directions, boundary/unused/nonmanifold edges,
  disconnected face components and non-cycle vertex links are reported.
- Line and polyline endpoint residuals are checked against the vertex records.
  Curved/procedural carriers are explicitly unchecked.
- Planar straight trims: both carrier and vertex endpoints must lie on the
  plane; project into local orthonormal coordinates. Check zero/unresolved
  area, nonadjacent crossings and near contact, exact adjacent backtracking,
  outer/hole winding and containment. Curved trims are not silently replaced
  with chords.
- Signed volume for an otherwise defect-free single planar shell detects
  resolvable inward orientation, using a local origin and compensated sum.
- Straight trim crossings through another planar face's strict interior and
  certain exactly coplanar overlaps produce a witness point. Shared boundary
  contact alone does not imply a defect.
- The pair-work budget (default 1,000,000, maximum 5,000,000) covers segment
  and face pairs and point-in-loop scans. Cancellation is cooperative; the
  existing structural gate has its own item limit. At most 1,024 findings
  are retained; counts and truncation status remain visible.

Every location uses zero-based IDs in the supplied snapshot/portable body,
not persistent CAD names. Tolerance is explicit in mm. Area/volume residuals
are labelled in their respective units. Close comparisons and insufficient
floating-point resolution return unchecked findings, not a certificate.

## Deliberate non-certification

A clean ordinary tetrahedron reports **Incomplete** with zero detected
defects because global self-intersection absence has not been proven.
`Invalid` means a detected defect; `Incomplete` means one or more checks
could not be certified. No complete manufacturing-valid claim is made by
this first increment, even for a planar solid. For example, curved trim
coincidence, surface Jacobian/zero area of general NURBS, tangent/coincident
face overlap, intersections whose endpoints only meet at vertices, shell
nesting/cavity orientation, and full numerical predicate certification
remain incomplete. Crossings detected with floating-point arithmetic are
rejection witnesses within the stated tolerance model, not exact predicates.
No repair, Boolean, topology storage, mesh validator, UI, or persistence is
changed.

Related open PR #890 owns snapshot topology auditing/repair (different
files); this validation-local incidence walk is deliberately independent
of that unmerged branch and can be replaced by its reusable read-only
audit after integration. No repair API is duplicated. #1023 is the native
repair workflow; #827 is trim editing, #860 is mass integration, and #837
is Boolean candidate acceptance. Existing Body::validity() and mesh
validity remain unchanged.

## Verification

Root integration regression tests construct analytic tetrahedra, malformed
wires, open/nonmanifold/pinched/reversed shells, displaced line carriers,
zero-area/bow-tie trims, transverse intersections, unsupported spline faces,
and budget/cancellation cases. No tests have been run locally: this
environment lacks Rust tooling and cannot resolve github.com for a clone.
Review and run on the submitted SHA before merging:

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --test brep_solid_validation
```
