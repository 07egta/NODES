# Independent CAD object list filter

Stacked on #1471 (head 0f0709de83fa3ecdfc2fdeb8e8bfe76d51000b61), which itself depends on #1134.
Main did not yet have the independent object list at the time of this change.
Do not merge this into main before the prerequisite PRs are reviewed and integrated.

- Display > CAD layers/attributes > Objects: search the existing object name
  by trimmed Unicode lowercase substring (not locale-specific collation).
  Type and effective visibility are independent AND filters. Clear filters
  preserves the list selection. The total and filtered counts are explicit.
- Rows use existing IDs, actual stored Bake type tags and the existing effective
  presentation API, including inherited visibility. The list selection is
  session-only and intentionally does not control viewport selection, object
  IDs, geometry, source linkage or layers. The upstream viewport integration
  is still absent. A hidden-by-filter selection is explicitly indicated and
  remains editable by its original ID; new/recovered documents reset the list.
- Read current metadata each open frame rather than trusting geometry revision
  (renames do not change it). The scan is bounded by MAX_CAD_OBJECTS (1024),
  uses existing binary ID lookups and layer resolution, allocates only
  lightweight matching rows, and virtualizes visible rows via show_rows.
  No geometry decoding, tessellation, scene clones or new storage in the
  filtering path. Full frame time includes the pre-existing layer menu work.
- Unknown type tags are labeled unknown and excluded by a specific type filter.
  Blank names are shown explicitly; row hover shows the complete name.

## Validation

Run `cargo test --locked --bin NODES object_list::tests -- --nocapture --test-threads=1`.
The focused exact-head workflow verifies git HEAD before running:
real project name/visibility/type filtering and selected ID, six real geometry
types, a validated maximum-size scene with 200 filter passes (informational
ms/pass, no arbitrary timing gate), and a headless egui pointer/display fixture.
The broader Check workflow still applies to the merge candidate.

Manual Windows QA remains required: navigate the real nested menu, enter Japanese
with IME, combine controls, select a row, rename until it falls outside the
filter, finish editing and clear filters; check inherited hidden state, long
names, scrolling, and loading another document with a reused numeric ID.
Verify the existing layer/attribute edit operations still behave normally.
No native GUI or physical renderer measurements are claimed here.
