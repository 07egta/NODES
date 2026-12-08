# Path operation node conformance (Issue #401)

## Scope

This change is stacked on PR #687 because the current main branch does not yet
contain the Path value required by these operation nodes. It changes only
Construct Path, Deconstruct Path, and Path Compare node behavior, their inspector
setting, and focused fixtures.

It does not change the Path value representation, DataType/Value storage codec,
project serialization format, Data Tree evaluator, or Path Mapper. PR #1105
contains a separate PathMask helper API on another branch; this node-local mask
adapter should be reconciled with that API when the two parent efforts are
integrated rather than treated as a new shared Path subsystem.

## Grasshopper reference behavior

- Construct Path turns a list of integer indices into one branch path.
- Deconstruct Path returns the integer indices that make up a path.
- Path Compare compares a Path against a text mask and returns a Boolean match.
- Grasshopper path masks use * for zero or more path levels and ? for one
  path level. Numeric tokens match the corresponding index.

References:
- https://grasshopperdocs.com/components/grasshoppersets/constructPath.html
- https://grasshopperdocs.com/components/grasshoppersets/deconstructPath.html
- https://grasshopperdocs.com/components/grasshoppersets/pathCompare.html
- https://www.grasshopper3d.com/forum/topics/masking-and-addign-expression
- https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.data.gh-path/

## NODES node contract

- Construct Path consumes the numbers in each nonempty input branch as one
  path, in item order. It preserves the source branch key and explicit empty
  branches. Indices must be finite whole numbers in the inclusive range
  0..=i32::MAX; path depth is 1..=32.
- Deconstruct Path is the inverse for the one-Path-item-per-branch shape
  produced by Construct Path. It emits the indices as numbers under the same
  source branch key and preserves empty branches. A branch containing multiple
  Path items is rejected instead of silently flattening distinct paths.
- Path Compare consumes Path items and evaluates the text mask stored in the
  node's existing text setting. The inspector exposes that setting. This avoids
  introducing a new Text Value type or changing graph wiring/storage. Because
  NODES has no Boolean Value type, its output remains numeric 1/0.
- Path Compare accepts a bounded path-only mask grammar: braces, semicolon
  separators, nonnegative integer literals, *, and ?. Invalid, negative,
  overflowing, empty, over-depth, and overlong masks fail explicitly.
- Empty input branches remain present with empty outputs. Sparse source branch
  keys and variable path depths are preserved.

## Verification matrix

The fixtures cover sparse branch keys, path depths 1/2/3/32, index 0 and
i32::MAX, negative zero, negative/fractional/non-finite/overflowing indices,
33-level paths, empty branches, invalid Path items, multiple Path items in one
branch, exact mask tokens, *, ?, and malformed masks.

The Grasshopper references are public component documentation and community
examples, not an executable Rhino/Grasshopper oracle. The one-Path-item-per-
branch Deconstruct Path rule and numeric 1/0 output are explicit NODES adapter
constraints, not claims about all possible GH data-matching arrangements.
