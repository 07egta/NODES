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
