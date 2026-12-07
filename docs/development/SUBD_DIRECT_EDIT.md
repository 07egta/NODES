# SubD direct cage edits (Issue #724, phase 2)

Base: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`. No dependency on an unmerged PR.

## Usage / behavior

In the existing ケージ編集 node's Inspector:
- 点・辺・面 selection still uses the existing control-cage indices. Select one edge and press 辺リングを挿入 to traverse opposite edges of quads in both directions, cutting at their midpoints until the ring closes or reaches the actual open boundary. Reject nonquad crossings and intersecting rings. Original vertex coordinates remain unchanged; split hard/finite creases retain their tags on both child edges. Existing faces retain their slot as one of the two children; new IDs are deterministic.
- Select edge-connected faces and enter a signed distance, then press 面領域を一体で押し出す. One area-weighted normal translates the selected cap, with walls only on its directed perimeter. The old rim stays in place, interior controls move in place, and tags on cap edges are transferred while surviving old edges retain their tags. Branching rims, incompatible normals, invalid selections and whole closed components are rejected.
- Enter XYZ displacement and press 境界固定移動 with a vertex, edge or face selection. Existing boundary vertices stay fixed; selected interior controls move. The editor's existing symmetry option must be off for this action. Grid representation and crease tags are preserved.

The new operations record the existing stable topology/tag fingerprint; changed upstream topology rejects replay instead of editing unrelated indices. Prior JSON operation names, IDs and ports are unchanged; older versions cannot read new operation tags. Topology edits on exact cylindrical grids explicitly switch to polygon SubD (not shape-preserving spline insertion); T-spline cages reject the new actions.

The edit-local validator checks bounds, nonfinite/out-of-range coordinates, duplicate or repeated-index faces, collapsed faces, zero-length edges, oriented edge incidence, and a connected path/cycle at each used vertex. It validates before and after topology changes. It does not prove absence of global geometric self-intersection, nor certify exact limit-surface shape or geometric validity after legacy edits. The area criterion is relative to local face extent (1e-12); near-degenerate faces can be conservatively refused. All algorithms are bounded by 50,000 cage points and 480,000 face corners, in addition to the existing preview limits.

## Scope and references

- #726 already implemented selection-only edge loops; selection, picking and Gumball algorithms are unchanged.
- #725 handles primitives; #733/#516 handle existing individual face extrusion; #868 handles subdivision limit stencils; #606 addresses Inspector gating of older operations. Shared files have distinct edit areas except module declaration / nearby Inspector controls; exact merge candidate must still be tested. No dependency on these PRs.
- [Rhino 9 InsertEdge](https://docs.mcneel.com/rhino/9/help/en-us/commands/insertedge.htm) describes ring insertion, offsets and ranges; this implementation provides only complete midpoint rings.
- [Rhino 9 ExtrudeSubD](https://docs.mcneel.com/rhino/9/help/en-us/commands/extrudesubd.htm) describes face and boundary-edge extrusion, including WCS and UVN. This implementation provides connected face regions in one common normal direction; free vector, individual normal, boundary-edge-only extrusion and Rhino feature parity are not claimed.
- [SolidCraft Forms](https://github.com/tangency-labs/solidcraft/blob/main/docs/forms.md), workspace MIT OR Apache-2.0, license texts checked. Behavior reference only; no upstream code, text, icons or dependencies imported. Existing notices retained.

## Verification

Seven Rust tests added in `src/subd/direct_edit.rs`, covering open/closed rings, hard/finite tags, region extrusion, invalid selections, pinned boundary moves, invalid topology, JSON replay and cancellation. **Not executed**: no cargo, rustc or rustfmt in the local environment; direct Git DNS failed. Independently executed Python reference construction (not the NODES binary) checked oriented edge incidence and vertex links for four analytical cases:

| Case | Vertices | Faces | Boundary edges |
|---|---:|---:|---:|
| Two-quad sheet ring | 9 | 4 | 8 |
| Box ring | 12 | 10 | 0 |
| Two-quad sheet region extrusion | 12 | 8 | 6 |
| Adjacent box faces region extrusion | 14 | 12 | 0 |

All four reference constructions passed. This does not test the Rust code. No Rhino performance comparison, real GUI, or Windows validation was performed. Next: `cargo fmt --all -- --check`, `cargo test --locked --lib subd::direct_edit::tests`, full required Check, and manual Inspector replay/undo on Windows. Keep draft until these pass.
