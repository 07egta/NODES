# Primitive scalar conversion contract (partial)

Audited main: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`.

## Public evidence and distinction

- [GH1 data types and casting](https://developer.rhino3d.com/guides/grasshopper/grasshopper-data-types/): distinct primitive wrappers, Boolean to Integer false/true as 0/1, failed casts report errors. GH can retain a blank slot; the current NODES evaluator may fail a whole node.
- [GH1 GH_Integer](https://mcneel.github.io/grasshopper-api-docs/api/grasshopper/html/T_Grasshopper_Kernel_Types_GH_Integer.htm): signed 32-bit integer.
- [GH1 GH_Number](https://mcneel.github.io/grasshopper-api-docs/api/grasshopper/html/T_Grasshopper_Kernel_Types_GH_Number.htm): double precision; NaN invalid.
- [GH2 Integer conversions](https://www.rhino3d.com/docs/grasshopper2/topics/XIntegerConversions.html) and [Integer parameter](https://www.rhino3d.com/docs/grasshopper2/specs/00000000f9e149e0abd82e9f2778160f.html): nearest integral conversion, 32-bit output, Boolean 0/1. The pages do not give a midpoint rule or an exact overflow-at-midpoint algorithm.
- [GH2 Number conversions](https://www.rhino3d.com/docs/grasshopper2/topics/XNumberConversions.html): integer to number and Boolean 0/1.
- [GH2 Boolean conversions](https://www.rhino3d.com/docs/grasshopper2/topics/XBooleanConversions.html): integers use zero/nonzero; numbers use near-zero, but this page does not quantify the tolerance. GH2 evidence is not proof of the GH1 implementation.

These are public-document-derived expectations and independent literal cases, **not** Rhino/Grasshopper execution captures.

| Direction | NODES contract in this increment | Remaining evidence |
|---|---|---|
| Number -> Integer | Round to nearest; reject rounded values outside signed Int32; canonical positive zero in numeric representation | Exact GH1/GH2 tie and near-limit behavior unmeasured |
| Integer -> Number | Exact f64 representation for Int32; ordinary wire and Number passthrough (subject to Number node's existing input bounds) | No native Integer type |
| Integer -> Boolean | Zero false, nonzero true, including negative integers | Native Boolean type absent |
| Number -> Boolean | Retain exact zero/nonzero; both signs of zero false | GH2 near-zero threshold and GH1 precise rule unmeasured |
| Boolean -> Integer/Number | Numeric encoding 0/1, preserved by existing wire routes | No distinct Boolean type |
| Failed conversion | Reject nonfinite, missing direct argument, nonnumeric value; no saturation or fabricated zero | GH per-item versus node-wide error propagation differs; geometry/text conversions out of scope |

The existing midpoint rule (away from zero) is retained deliberately, e.g. +/-2.5 -> +/-3. This is a NODES compatibility decision, not a verified GH tie rule. The new range check happens after rounding; e.g. 2147483647.25 -> 2147483647, while 2147483647.5 is rejected under that retained rule. Existing projects using integers larger than Int32 now receive an explicit error, not silently clipped values. Integer conversion removes a negative-zero sign; Number passthrough behavior is unchanged.

## Coordination and known graph-level limitation

- [#931](https://github.com/07egta/NODES/pull/931) owns changing the Integer input metadata from `i` to `n` so connected decimals reach its adapter. It retains existing midpoint behavior and its documentation mentions +/-1e12. This change touches only the Integer conversion arm, not its metadata, sliders or panel. Reconcile #931 documentation to the signed Int32 output contract on integration. In current main the evaluator rejects fractional connected/local Integer inputs before the adapter, so the fractional cases here are tested at the public node adapter, not claimed to work through a native graph yet. Pending integrated capture: Number(-2.5) -> Integer -> Number; compare actual GH and fix metadata via #931, not a parallel implementation.
- [#1153](https://github.com/07egta/NODES/pull/1153) owns general numeric/performance evidence; its inspected fixture has no ParamInteger/ParamBoolean cases. [#1187](https://github.com/07egta/NODES/pull/1187) owns Maths list optimization, [#1208](https://github.com/07egta/NODES/pull/1208) owns G-code numeric boundary work, [#1150](https://github.com/07egta/NODES/pull/1150) owns input Invert/Data Dam. No overlap with their changed functions or fixtures.
- Existing `DataType` and `Value` only contain a Number primitive, so this is a narrow compatibility improvement, not full implicit cast dispatch at every typed input. No changes to common evaluator, Value/DataType, Data Tree, port model, persistence, Maths or CI workflows. No arbitrary near-zero epsilon chosen.

## Verification

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --test primitive_scalar_cast_contract
cargo test --all-targets --locked
```

Six independent integration test functions: signed rounding, Int32 bounds, Boolean encoding including signed zeros and subnormals, wrong/absent/nonfinite data, actual wire-chain roundtrip, and downstream overflow propagation. No computed expectation invokes the implementation's rounding or cast. The local environment has neither Rust/Cargo/rustfmt nor GitHub DNS resolution; no local compilation or execution claimed. Check workflow results must be verified for the candidate SHA; a prior SHA, skipped, cancelled or queued run is not a pass. Actual GH1/GH2 captures are pending.
