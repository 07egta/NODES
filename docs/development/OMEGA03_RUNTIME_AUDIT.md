# Runtime audit — BUG ZERO Ω03

Run `cargo test --locked --test omega03_node_runtime -- --nocapture` for the registry-driven JSON-lines report. The regular all-targets CI also runs the tests. Generic connected fixtures are not mathematical reference cases: ERROR and EMPTY are reported separately, not counted as successful geometry. The harness checks topology, declared output compatibility, upstream error propagation, cache replay and disabled-node recovery. Cluster has a separate regression test.

## Compatibility boundaries

See [Data Tree Engine](../DATA_TREE_ENGINE.md) and McNeel's [advanced data structures guide](https://developer.rhino3d.com/guides/grasshopper/gh-algorithms-and-data-structures/advanced-data-structures/). NODES retains legacy exact-path matching for older nodes unless explicitly configured, uses ordinal matching for newer nodes, and defines its own master-branch selection and cross-reference order. Empty branches are preserved; runtime null items and native multiple output IDs are not implemented by this change. Item/List/Tree access and FirstItem/SingleItem adapters are distinct. No GH1 or GH2 numerical equivalence is asserted without reference fixtures.

## Validation status

Authored through GitHub without local Cargo or network clone access. Compilation, formatting, runtime results and generic fixture failure classification remain to be checked in CI. Do not treat the registry size as the count of verified working nodes.
