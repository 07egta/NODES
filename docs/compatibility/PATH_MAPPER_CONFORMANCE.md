# Path Mapper compatibility audit

Checked against NODES main base `29305e2b9b9015ac1143966cab004438eed03623` on 2026-12-08.

## Public GH1 reference

McNeel's GH1 advanced-data-structures guide describes Path Mapper as a source-path to target-path mapping. The source mask is determined by the input tree; the target mask defines the new branch path. The guide documents these target constants:

- `item_count`: number of items in the current branch
- `path_count`: number of branches in the input tree
- `path_index`: index of the current branch

The Grasshopper Primer's editor example uses `{A;B;C}(i) -> {A;B;i}(C)` to exchange a path component with an item index. Public McNeel forum examples also show arithmetic and conditional expressions in target masks, including modulo and `If`.

References:
- [McNeel: Advanced Data Structures, section 3.6.3 Path Mapper](https://developer.rhino3d.com/guides/grasshopper/gh-algorithms-and-data-structures/advanced-data-structures/)
- [Grasshopper Primer: Path Mapper editor and constants](https://www.grasshopperprimer.com/GrasshopperPrimer_V3-3_EN_low.pdf#page=128)
- [McNeel Forum: PathMapper expression syntax](https://discourse.mcneel.com/t/pathmapper-syntax/55547/8)
- [McNeel Forum: path_index, path_count and item_count](https://www.grasshopper3d.com/forum/topics/path-mapper-help)

These sources describe public GH1 behavior; they are not results from running a licensed GH1 executable.

## NODES implementation

The existing PathMapper node and `data_tree::path_mapper` API remain the entry points. The parser is isolated in `src/path_mapper.rs`; the Data Tree evaluator, Path type, NodeKind identifiers, ports and project serialization are unchanged.

| Feature | Contract |
|---|---|
| Source path | Exact depth match; each component is a non-negative integer literal or one uppercase variable A-Z |
| Repeated source variable | Every occurrence must equal the first binding |
| Target path | Semicolon-separated safe numeric expressions; components must evaluate to integers in 0..=2147483647 |
| Item index | Optional source suffix `(i)`; target path or target item-index expressions may use `i` only when source declares it |
| Tree constants | `item_count`, `path_count`, `path_index`; path_index is the zero-based ordinal in numeric lexicographic branch order |
| Arithmetic | `+`, `-`, `*`, `/`, `%`, `^`, unary signs |
| Conditions | `<`, `<=`, `>`, `>=`, `==`, `!=`, `&&`, `||`, `and`, `or`, `!`, `not`, `if(condition, yes, no)` |
| Functions | `abs`, `sqrt`, `floor`, `ceil`, `round`, `trunc`, `min`, `max`, `pow`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `exp`, `ln`, `log`/`log10`, `sign`, `sqr`, `clamp` |
| Multiple rules | NODES extension: separate rules with top-level `|`; first matching rule wins; every rule is parsed before any branch is mapped |
| Branch collisions | Without an explicit target item index, items append in numeric lexicographic source-path order and then source item order; empty branches are retained |
| Explicit target item index | Output indices must be unique and dense from zero; duplicate and sparse indices return errors rather than overwrite or invent Null items |

## Deliberate boundaries

- Source masks are exact-depth patterns. Wildcards and variable-depth matching are not implemented.
- Expressions are parsed by a small allowlisted evaluator. Arbitrary code, I/O, reflection and external functions are not executed.
- The implementation rejects division/modulo by zero, non-finite results, fractional or negative path components, path components above `i32::MAX`, target paths deeper than 32, and output item indices outside 0..16383.
- This NODES data model has no native Null item. Therefore a target item-index mapping that would create holes (for example output indices 0 and 2 with no index 1) is rejected with a diagnostic. Full GH1 null-padding parity requires the separate Null/value-model work and is intentionally not smuggled into this Path Mapper change.
- Multiple-rule syntax is a NODES extension, not claimed as native GH1 multi-rule syntax.
- The meaning of `path_index` is implemented as the zero-based ordinal of each input branch in the BTreeMap's numeric lexicographic order. This matches the public description of a per-branch iteration index and the renumbering examples, but has not been checked against a live GH1 runtime in this session.
- NODES tests are independent expected-value fixtures. They do not certify exact GH1 build parity.

## Regression coverage

The dedicated integration tests cover repeated variables, path reordering, arithmetic and conditional expressions, all three documented tree constants, path-index to branch and branch-index to item-index moves, dense and sparse explicit item positions, branch collisions, source-order rule priority, mixed depths, sparse paths, empty branches, malformed rules, divide-by-zero, fractional outputs, integer/depth boundaries and the existing graph-node adapter.
