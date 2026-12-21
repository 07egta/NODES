# CCX rational native-parameter pairing oracle

Refs #1405 (partial; do not close). Audited main: `54b8034b38e25038460ccc14e0ae30952ddf6565`.

## Scope

This independent fixture exercises the existing kernel bridge and node adapter
on genuine rational degree-one curves with nonuniform native knots and opposing
operand traversal. It adds no kernel, node ID, evaluator, port, persistence, or
workflow changes. It does not replace the active point-case fixtures in #1239,
or the contact/overlap/repeated-visit characterizations in #1544, #1547, #1551.
#950 and stacked #1560 own the limited companion-node implementation; their
normalized closest-parameter outputs are not lossless event provenance.
#843 remains the numerical intersection owner.

[Grasshopper 1.0 official CCX documentation](https://www.rhino3d.com/docs/grasshopper/Intersect/Curve-Curve/)
lists P (points), tA (parameters on A), and tB (parameters on B). The docs do
not specify overlap flattening or list order. The paired rows here are an
independent mathematical oracle, not a GH runtime capture.

## Analytic construction

For one rational linear span with positive endpoint weights w0, w1, the
spatial fraction r and local knot fraction s satisfy

```text
r = s*w1 / ((1-s)*w0 + s*w1)
s = r*w0 / ((1-r)*w1 + r*w0)
native_t = knot_start + s*(knot_end-knot_start)
```

A uses controls (0,-2,0), (2,2,0), (4,-2,0), native knots
[2,2,3,7,7], initially weights [1,3,2]. B uses controls
(4,0,0), (0,0,0), knots [-8,-8,4,4], weights [2,5].
The two crossings are the midpoints of A's spans, and B runs in the
opposite direction. Do not sort tB independently.

| A weights | P | native tA | native tB |
|---|---|---:|---:|
| [1,3,2] | (1,0,0) | 2.25 | -16/11 |
| [1,3,2] | (3,0,0) | 5.4 | -112/17 |
| [3,1,4] | (1,0,0) | 2.75 | -16/11 |
| [3,1,4] | (3,0,0) | 3.8 | -112/17 |

Reweighting A changes the native parameters but not its spatial locus.
A normalized chord fraction, XYZ coordinate, or independent sort of
parameter outputs is not a valid substitute for the corresponding native
parameter. Even a closest-point estimate is not original event identity
for general non-injective curves.

## Verification and blocker

The executable Rust fixture checks independent expected native parameters
via the actual NURBS evaluator (1e-12 per coordinate), then calls the
existing kernel and node independently and checks exact preservation of
the returned point order and count and analytic point positions (1e-5 per
coordinate). It checks that reweighting preserves positions to 2e-5.
The rational-linear scalar formula was independently evaluated in
JavaScript; all eight operand evaluations agree with the expected point
to 5e-16 per coordinate. This is not a Rust execution or a GH capture.

The current `kernel_bridge::curve_curve` returns `Vec<P3>`, discards local
parameters and deduplicates by world position. The adapter cannot recover
the full original event pairs. No fabricated tA/tB output or alternative
intersection algorithm is introduced. Miss/single/multiple point cases
are covered by #1239; #1544 covers tangent/overlap observations. General
contact, overlap and same-position multiplicity remain blocked by the
event-bearing kernel contract; shared multi-output wiring also remains
outside this task.

```sh
cargo test --locked --test ccx_rational_native_pair_oracle
```

Local cargo/rustc/rustfmt and direct GitHub DNS are unavailable.
Rust formatting, compilation, tests and full GH compatibility are not
claimed locally. Use the existing Check workflow on this exact PR head;
its pull_request run checks a merge candidate, not a standalone head
checkout. Record the run status and keep Draft until verification passes.
