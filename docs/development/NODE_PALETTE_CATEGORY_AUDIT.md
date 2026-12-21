# Node palette classification audit

Baseline main: `29305e2b9b9015ac1143966cab004438eed03623`.

## Scope and findings

- The shelf builds Japanese category tabs from `NodeKind::library()` and `spec().category`. The side library uses the same visible catalog. Source inspection found 816 entries in `all()`, four deliberately hidden legacy aliases, and 812 expected ordinary library entries. Cluster is a separate part-library route, not a stock picker entry. These are source counts, not a runtime test result.
- The GH1 ten-tab reference follows the repository's [curated compatibility inventory](../compatibility/gh_catalog.json) and the [McNeel Rhino 6 training guide](https://docs.mcneel.com/rhino/6/training-level1/en-us/Rhino%206%20Level%201%20Training.pdf), p. 324. It is a browsing crosswalk, not a verified component inventory or GUID/behavior match. GH2 is not audited here.
- Existing Japanese categories mix GH families (e.g. numeric vector/parameter nodes and mesh versus precise surface). The side library hover now shows beginner purpose and a GH family hint; 152 explicit representative rules precede broad category hints. Mixed/extension cases without a rule visibly remain unclassified. No node is excluded because of missing GH metadata. No new GH filter or shelf-tab layout is introduced.
- Beginner fixes: geometry parameter containers are data, time is data, measurement/inspection and point-cloud analysis are not shape creation, precise arrays and mesh fields are patterns, and selected geometric editing nodes are transformations. Existing six purpose labels and fallback remain. The existing purpose-based recommendation context naturally sees these updated classifications; ranking/search logic is unchanged.
- Favorites/recent/frequent access already exists. The fixture exercises the existing frequent rank and favorites key round-trip; no persistence, frequency or ranking change. #1420 owns recent/favorite persistence; #834 shelf rendering/compatibility, #1180 startup and #1204 search are outside this change. Shared files may still need integration review.
- No NodeKind, NodeSpec, SDK, port, search algorithm, serialization or dependency changes.

## Reproduce

`cargo test --locked --bin NODES palette_metadata::tests`

The existing Check workflow runs formatting, lint and all-target tests. The develop branch also triggers Check on push for the actual head SHA. No native Windows desktop or Rhino/Grasshopper execution is claimed. Local network/Rust compiler unavailable in this session; CI evidence must be checked for this head and is not assumed successful.
