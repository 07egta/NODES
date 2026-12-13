# Point / Dispatch typed routing audit

Base: `54b8034b38e25038460ccc14e0ae30952ddf6565`. This independent test targets the currently shipped **experimental tagged endpoint bridge**, not the unmerged native evaluator.

- The same numeric PortId can mean Point X/Y (numbers) or Dispatch A/B (point-valued Any). Distinct producer IDs, exact value types, branch structure and order must survive a mixed graph.
- One A endpoint fans out to a Reroute and PointComponent. B reaches a separate PointComponent; a noncommutative subtraction gives a literal order-sensitive oracle.
- The legacy Dispatch primary selects B, independently of named A.
- Replacing the only B consumer makes B absent from the evaluation map, not an empty tree. Explicit duplicate observations make B and unused numeric axes available without authoring connections. Releasing requests and reconnecting restores the original results.
- The warm evaluator is compared with a fresh evaluator. All authored connections use public `connect` / `replace_input_wire`; no direct wire mutation, codec, evaluator, graph or registry changes.

Existing main tests already exercise numeric Dispatch fanout, Point axes and tagged/native copy. #1117 and #1130 own native graph and evaluator migration; #1165 owns reference evaluation; #1462 owns the large numeric Point diamond and #1232 owns paired Dispatch node-local behavior; #1225 owns codec. Their changed paths were checked. Other same-day routing branches were visible at the same base with no committed changes when inspected. No claim is made about their unpublished contents.

Run: `cargo test --locked --test point_dispatch_typed_routing`. Dedicated workflow checks out and verifies the PR head SHA. The ordinary Check workflow additionally tests the merge candidate. Local compilation was unavailable; use the actual Actions conclusion, not this document, as test evidence. No native desktop, persistence or GH/GHX acceptance claim. Do not merge this draft automatically.
