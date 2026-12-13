# Independent CAD object list filters

## Dependency and scope

Main observed at `54b8034b38e25038460ccc14e0ae30952ddf6565` has node previews, not the independent CAD object list. This is stacked on #1471 (pinned parent `0f0709de83fa3ecdfc2fdeb8e8bfe76d51000b61`), which depends on #1134. Review only the incremental diff against #1471. Do not merge into main independently or change the prerequisite branch.

Display > CAD layers/attributes > Objects: name substring (Unicode lowercase, query outer whitespace ignored), exact supported geometry type, and effective presentation visibility are intersected. Empty names have a visible placeholder; identical names remain distinct using existing ObjectId. This is a list selection, not viewport selection or a renderer visibility command. The upstream renderer integration remains unimplemented.

A selected object remains selected when filtered out; the attribute editor is unavailable until it is in the results again. Removing an object clears selection. Opening/recovering a different document resets filter and selection state. Filter-only operations do not mutate the Project. Edits use the existing transactional cad_set_object_properties path. No modification of geometry, source, ID, layer, spatial search or persisted representation.

## Verification and measurement

Run `cargo test --locked --bin NODES cad_object_filter -- --nocapture --test-threads=1` (the repository's Check runs all targets). Run `cargo test --locked --test cad_scene` for type projection of existing exact geometry variants. The headless fixture drives actual egui row clicks; tests cover same-name rows, combined filters, inherited/local visibility, no results, selection retention, rename and unchanged Project. The capacity fixture uses a validated scene at MAX_CAD_OBJECTS (1024) and measures 100 combined filter passes, excluding setup, with mean/total output and a virtual-row rendering check. No machine-dependent time threshold is asserted.

Only metadata and the existing stored geometry discriminant are read when the object submenu is open; no geometry decode/tessellation or per-row geometry clone. Projection scans the bounded scene, then draws only scroll-visible rows. Effective presentation performs its existing binary ID lookup and ancestor path checks. No cache means rename, undo and visibility changes are reflected on the next frame. Performance numbers are not claimed until the test executes; physical Windows UI, font, and viewport integration remain unverified.
