# Work-plane grid and planar coordinate probe

Refs #1066, #676, #678, #681 (partial; do not close).
Base: db4e2d07ffa13e790e50d19e52a29ba082d2fdcd.

## Scope

Main had a model-dependent horizontal auto grid and separate fixed 10 mm printer bed.
PR #1094 owns construction-plane creation/world/local/relative coordinate input;
#933 owns 3D object snap candidates; #1132 owns canvas Ctrl snap and numeric distance,
angle, radius; #924/#969 own bounding-box dimension guides/format. None is integrated in
this branch. This increment adds the missing viewport grid display and planar coordinate
probe without reimplementing those features. #1074 owns drafting annotations; #1106
owns command sessions. No selection, camera, geometry, solver, graph or project codec
changes. No issue closure or dependency on unmerged branches.

## Contract

- Default: legacy model-dependent floor and auto spacing; snap off. The legacy floor
  is intentionally not an editing plane. Explicit XY/XZ/YZ use the kernel Plane
  conventions (XZ local V is -Z). The viewport setter accepts the same validated
  Plane from a future #1094 integration; the grid preset is only a display setting.
- Fixed interval 1e-12 to 1e12 mm, or existing automatic 1/2/5 interval. At most
  108 line segments; when too dense or below representable spacing the display is
  thinned by powers of ten, with requested and drawn spacing shown separately.
- Hover on an explicit plane: world and local coordinate hint, optional nearest
  lattice point and marker. Ctrl (or command) temporarily disables the hint snap
  without mutating the preference. Printer mode shows its fixed 10 mm ruling and
  suppresses the planar probe. Grid off hides the coordinate hint but keeps the
  visible OFF status.
- The probe uses the existing kernel ray/plane intersection, rejects parallel and
  behind-near-plane intersections, and never changes selection or geometry. No
  object-snap priority or point-picking is implemented. CAD commands do not yet
  consume this probe; #933/#1094/#1106 integration must use the same frame and
  an explicitly resolved candidate.
- f64 world/local arithmetic; conservative spacing floor of four epsilon times
  the coordinate scale and bounded lattice index. At 9e13 mm a 1e-6 mm request
  is refused rather than reported as exact. At near-zero origin 1e-11 mm works
  numerically. Existing camera zoom/scene limits and screen f32 precision remain.
  The status and hint are not a claim of arbitrary precision.
- Settings are viewport-session-local. Saved .morph files are unchanged.

## Tests and Windows desktop operation protocol

Eight authored Rust regressions: legacy grid; rotated/translated signed lattice;
far-origin rejection/tiny local spacing; bounded thinning; orthographic and
perspective probe/Ctrl release; round-trip coordinate labels; invalid/parallel/behind-eye cases; real egui
RawInput controls/cache/save/selection fixture. Run:

```text
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
cargo test --bin NODES grid
```

On actual Windows 11 hardware, record target commit, GPU, display resolution,
DPI scale, input device, project checksum, screenshots and observed values.
Use normal and 150%/200% DPI. Do not mark a row passed based on headless tests.

| Operation | Expected | Result |
|---|---|---|
| Open a legacy file, toggle grid off/on | Existing floor and print bed retained; no project mutation | Not run |
| Change XY / XZ / YZ, orbit and switch ortho/perspective | Ruling stays on chosen plane; local axes match kernel | Not run |
| Fixed 0.01 mm at zoomed-out scale, then zoom in | Separate displayed interval while thinned; no unbounded lines | Not run |
| Hover on XY near (2.4,-3.6), 1 mm snap, press/release Ctrl | Hint (2,-4), raw hint with Ctrl, snap restored | Not run |
| Parallel/edge-on or behind-eye plane | No misleading coordinate | Not run |
| Far-origin and tiny shapes | No NaN or false precise snap; note existing viewport zoom limits | Not run |
| Printer selected, then disabled; Alt-drag and ordinary select | Printer ruling stays fixed; selection unchanged | Not run |

For #681, independent two-point mouse snap/latency benchmark and screenshot
remain pending in #933/#1132 integration. For #678, obtain actual #924/#969
dimension screenshots; do not claim the grid hint is a dimension line. Group
drag snap, command integration, multi-view active-plane routing, area/volume,
and persistent preferences remain unverified/unimplemented here.

Local Rust toolchain and GitHub direct clone are unavailable. Tests are authored,
not locally executed; Windows physical operation and screenshots not obtained.
Draft only until exact head CI and native testing.

## Shared active construction plane (integration with #1094)

The existing #1094 head `123f3b41930dedd588a65d98c74afa32e0a419ed` is a merge parent, not a separate implementation. The work-plane panel now owns the active plane and the viewport follows it when explicitly selected or recalled. This supersedes the standalone XY/XZ/YZ grid selector described above. Grid spacing and snap enable remain in View Settings; the follow checkbox restores the legacy floor without changing local coordinate conversion. If an active plane is outside the preview coordinate range, preserve the coordinate system but disable following and warn instead of retaining a stale grid.

Windows manual verification (not executed): choose XZ and YZ, then define a translated tilted frame and recall a named frame. Compare the grid marker world XYZ and local UV with the work-plane numeric conversion, including Ctrl bypass. Disable following and ensure the legacy floor returns without changing the coordinate frame. Replace the document and verify defaults; check a remote origin beyond 1e14 mm does not leave a stale plane. Save before/after and verify no .morph changes. Record exact SHA, screenshot, DPI and timing. No Windows GUI or CI result is claimed from these authored regressions.

## Ranked grid and geometry measurement integration

The existing #1132 head `9e149613b69cdccb9ff3ca7a9dacd7be38065a4c` is an additional merge parent (and already contains #933). The final integration candidate is this PR, #1171. Keep independent topic PRs for review, but integrate #933 and #1094, then #1132, then #1171; if squash/rebase is used, explicitly reconcile the inherited changes and retest against main. No duplicate candidate engine or plane-coordinate formula is added. The actual displayed plane/lattice supplies at most nine points to the existing SnapIndex ordering/aperture/occlusion path. The old XY calculation in the adapter is removed except for the existing printer-bed grid. Explicit work-plane snap and object Grid-mode switches both apply; Ctrl bypasses both. The displayed winning hit carries world XYZ and local U,V,H, with no competing planar marker. In object-snap OFF mode, the legacy read-only planar probe remains available.

Additional Windows manual cases (not executed): overlap an endpoint with a work-plane lattice point; confirm one candidate marker, with the existing feature priority, and measure it. Disable object Grid mode and confirm only object features are considered. Repeat on a tilted translated plane, with hidden grid, fixed vs adaptive spacing, Ctrl-held release and printer mode. Check remote/very fine coordinates for explicit refusal instead of false precision. The authored unit and RawInput tests are not equivalent to a real Windows screenshot or latency measurement.

## Bounding-box dimension guide integration (#924 and #969)

The exact #969 head `fadad6ee953641e774f81558f69fa7855763c1fe` (containing #924, 4 commits ahead / 0 behind #924) is integrated as a merge parent. Its diff relative to audited main is restricted to `src/viewport.rs` and `src/viewport_dimensions.rs`. Existing standalone Check runs succeeded: #924 [47821149602](https://github.com/07egta/NODES/actions/runs/47821149602) and #969 [47821210814](https://github.com/07egta/NODES/actions/runs/47821210814). This is not a pass for the combined candidate. Optional per-axis X/Y/Z bounding-box guides and submillimeter formatting are reused unchanged; no geometry analysis, volume/weight or saved project changes.

Windows manual protocol (not executed): show a translated 40 × 30 × 12 mm box with dimensions enabled one axis at a time; orbit and view end-on, confirm readable labels. Repeat for 0.025 mm and a flat axis; confirm nonzero versus zero labels. Test a small window and high DPI with coordinate/snap labels present; capture screenshot and note any overlap. Keep all dimension axes default off and verify save bytes and unknown volume/weight are unchanged. Record actual SHA and timing. No Windows physical observation is supplied here.
