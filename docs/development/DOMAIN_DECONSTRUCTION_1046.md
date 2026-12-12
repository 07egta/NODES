# Domain decomposition (#1046, partial)

Baseline: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`.

Public references (GH1):
- https://www.applicraft.com/ghcp_maths/ — Deconstruct Domain (S/E), both Deconstruct Domain² variants.
- https://grasshopperdocs.com/components/grasshoppermaths/deconstructDomain.html — U/V domain outputs.
- https://iarchway.com/deconstruct_domain%C2%B2dedom2num/ — U0/U1/V0/V1 numeric order.
- https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.interval/ — directed and singleton intervals.

Main has DomainEndpoint (legacy selector), numeric-pair storage, and no native Domain or Domain² Value/DataType. This PR implements an independent node-local grouped contract with ordered, typed results, preserving the exact existing one-interval-per-branch numeric transport. No graph registration, evaluator, shared type, Domain generation, serialization or general Maths changes. Never sort endpoints. Empty branches remain empty; reject malformed nonempty branches rather than guess grouping. Actual GH runtime capture and graph routing require later work.

Coordination: #1119 grouped output API does not cover domains; #1117 owns native port graph; #451 owns DomainIntersection. Keep their changes intact. Existing Check workflow runs all targets. The existing Check workflow validates the PR merge candidate and records checkout SHA; no executed test evidence yet.

## Independent fixtures

Five unit tests in `src/math_nodes/domain_deconstruct.rs`: directed S/E and sparse paths; typed U/V; four ordered numeric endpoints; empty/malformed/non-finite/wrong-type/path/cancellation cases; legacy selector parity with literal expectations, signed zero and extreme finite values. The input convention is a NODES transport choice, not a claim about GH item matching. Output IDs 1..N are local to these contracts, not registered native port IDs. No native graph, UI, save, Domain construction or other Maths changes. Full fmt/check/Clippy/tests require Check; the editing environment has no Rust toolchain.

## Domain² U/V audit follow-up (2026-12-08)

- Public GH1 [Deconstruct Domain²](https://grasshopperdocs.com/components/grasshoppermaths/deconstructDomain.html) exposes U and V as two Domain outputs, not four scalar endpoints. [RhinoCommon Interval](https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.interval/) distinguishes increasing, decreasing and singleton intervals.
- Three additional node-local regression functions cover all nine independent combinations of increasing/decreasing/singleton U/V on asymmetric ranges and sparse paths, retained empty branches, empty tree, signed-zero endpoint bits, extreme finite values, and atomic rejection of an invalid later branch (wrong length, ambiguous multiple packed domains, wrong type, NaN), plus cancellation. No 1D implementation or common type changes in this follow-up.
- This is derived from the published component signature and literal expected values, not a captured Rhino/GH execution. Multiple native domain items per branch, native port registration, graph routing and exact GH tree matching remain outside this staged contract. The original Check failed on formatting only; its three reported hunks were applied. Exact new-head CI is required.
