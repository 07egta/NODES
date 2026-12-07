# Independent hatch acceptance contract

Refs #1050 / #1067, depends on #1080 (do not close).
Main baseline: 1daf5712ac431d53aad5bdc8fa8db1e64cde10f5. The production hatch implementation is still in
[#1080](https://github.com/07egta/NODES/pull/1080), head
`a73559308d985c9c1831c73b3415af43a5ecfdb5`.
Its Check [47822746745](https://github.com/07egta/NODES/actions/runs/47822746745)
failed at formatting; compile, Clippy, Linux tests and Windows did not run.
The main tree does not export `drafting_style`. Do not duplicate the owner's
implementation or change the point containment, curve intersection or DXF codec.

## Analytic cases

All expectations are centerlines; zero-length tangencies are not strokes.
The boundary contract is lower-inclusive / upper-exclusive in the family normal
coordinate, consistent with #1080. Angle is radians; spacing is perpendicular
distance. No claim about clipping the full ink width or exact curved boundaries.

| Case | Rows / segments | Total centerline length (model mm) |
|---|---:|---:|
| U with two holes, boundary rows | 5 / 11 | 42 |
| U with shifted origin (0, 0.5) | 5 / 11 | 42 |
| U rotated 90 degrees and translated (17, -5) | 5 / 11 | 42 |
| 6 x 6 square, 45 degrees, spacing sqrt(2) | 5 / 5 | 18 sqrt(2) |
| Triangle, horizontal base and tangent tip | 2 / 2 | 12 |

The U has area 120 - 24 - 8 - 4 = 84. At normal coordinate 4 the
notch is excluded; at 6 and 8 one arm is split by a hole. The diagonal
square uses the analytic lines y-x = -4,-2,0,2,4; y-x = +/-6 are
isolated corner contacts. The triangle has area 16; row 4 is an isolated
vertex. These are independent closed-form expectations, not output
snapshots from the scanline implementation.

## Running

On main / this independent branch:
```sh
cargo test --locked --test hatch_analytic_oracles
```
This checks fixture area, line direction and lattice phase, total length,
paper scene admission, and the endpoint comparison helper; it does not
execute a production hatch function.

After integrating #1080 into a temporary integration branch, or copying
both files onto its branch locally (without writing to the owner's branch):
```sh
cp tests/fixtures/hatch/drafting_adapter.rs tests/hatch_drafting_contract.rs
cargo fmt --all -- --check
cargo test --locked --test hatch_drafting_contract
```
The adapter uses the actual emit_hatch API, exact endpoint multiset,
winding/hole-order invariance, model-unit spacing under 1:2 scaling,
output counters, and zero/negative/non-finite spacing and non-finite angle.
Activate the adapter in Cargo after the dependency is present. Until then
it is deliberately stored outside Cargo's auto-discovered test roots.

No production or shared geometry changes; this is an independent handoff,
not a claim that hatch on main is implemented. No Rust toolchain or direct
git DNS is available in this execution environment. Check target SHA CI
separately; do not merge this draft or #1080 on unverified evidence.
