# Planar slicer quality — consolidated contour planner

Baseline: `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd` (main at task start).
Draft PR #1158. No change to G-code serialization, printer firmware profiles, manufacturing diagnosis, 3MF packages or standalone vase exporter.

## Audit and coordination

| Issue | Main at baseline | Earlier open draft / this lane |
| --- | --- | --- |
| #642 | The node slicer already returns multiple closed chains; contour planner classifies even/odd and emits walls, but drops all loops below 1 mm² and does not validate crossings or offset nesting. The standalone vase exporter is intentionally distinct. | #705 owns regression fixtures. This lane fixes the cutoff and validates rings, includes a sub-mm² cavity and restricted relative-E volume fixture. |
| #643 | Only global bottom layers are filled. | #706 owns top count and density inputs. This lane provides a bounded scan primitive with independent pitch and bead width. Do not duplicate settings. |
| #644 | Horizontal zigzag only. | #709 owns pattern, angle and alternating direction inputs. Its patch uses pitch as bead clearance; integration must use the corrected primitive instead. |
| #648 | No compensation. | Adds opt-in first layer only, outer/hole/both target. Source slices remain unchanged to avoid cumulative compensation. |
| #653 | No brim/skirt. | Adds opt-in exterior brim and one enclosing rectangular skirt, with independently specified clearance. |
| #659 | Outer/inner ordering already selectable; seam target was fixed to the very first ring. | Reuse ordering, rotate each wall to the nearest sampled point to the preceding path end and test both orders. |

#705's proposed hollow-box fixture needs correction: its bit-indexed vertices do not match its face indexing, and it expects two contours even where the cavity does not exist. Its torus has negative Z and uses `place=false`, which the baseline rejects. Review the actual patch rather than adopting the stated result. #706 and #709 both append inputs at port index 6 and modify the same planner; they need coordinated reconciliation, not blind cherry-picks. #708 and #1156 also touch the adapter in their separate color/calibration lanes.

## Parameters on 等高線パス

All added parameters are optional with zero defaults, preserving existing node and port IDs. No codec changes. Input lookup is by stable key.

| Key | Meaning / unit |
| --- | --- |
| elephant_foot | Material-side XY offset, 0–5 mm. |
| elephant_target | 0 outer boundaries (even depth), 1 holes (odd depth), 2 both. |
| brim_width | Requested deposited band width, 0–30 mm. Whole beads: floor(width / line width); a positive request smaller than a bead is rejected. |
| brim_gap | Distance between model exterior and nearest brim bead edge, 0–10 mm. |
| skirt_gap | Distance between model/brim envelope and skirt bead edge, 0–30 mm; zero disables. |

Adhesion requires inset/external-dimension mode so the nominal exterior coincides with the outer edge of the outermost model bead. Brim uses depth-zero exteriors only, not internal cavities. Each brim centreline is at gap + (i + 0.5) × line width. A rectangular skirt surrounds the complete brim/body envelope. Reject overlap between different expanded exterior envelopes or a bead beyond the bed. Existing path kinds are reused: adhesion appears as outer-wall paths, rank 0 skirt / rank 1 brim / rank 2–4 first-layer model. Thus existing estimators and writer traverse the exact same paths; no distinct brim label in the preview. No raft.

## Geometry and failure policy

- Fixed absolute XY tolerance 1e-7 mm, coordinates limited to ±1e7 mm.
- Remove coincident points/straight-through triangulation vertices, preserve actual corners. Validate each simple ring and pair of rings before containment classification. Even depth = CCW exterior or island; odd = CW hole.
- Use the existing mitered offset kernel, but reject self-contact, intersection, orientation inversion, insufficient offset clearance, and altered nesting. Offset all boundaries at each wall distance rather than allowing a hole to cross a neighbouring exterior. Distinct boundaries must have bead-width clearance at a given wall rank. Complex topology-changing offsets are deliberately not repaired; thin regions that cannot fit requested walls fail with layer/wall-specific Japanese errors. A collapsed compensation is an explicit blocking diagnostic, not silent omission.
- The path planner retains original slice geometry, applies first-layer compensation only in a temporary slice, and restores the original slice before returning. Vase node keeps the legacy 1 mm² selection and fill behaviour; standalone vase generator untouched.
- New corner-preserving wall sampling and nearest previous path seam can change coordinates and ordering even with default values, especially on non-axis-aligned models. Zero settings preserve feature defaults, not byte-for-byte G-code identity.
- Parity scan conversion uses pitch separately from bead width, with half-width endpoint margin and full-width margin from the global lower/upper wall-centreline extent. The restricted rectangular solid volume is improved. It does not calculate a full Minkowski erosion of arbitrary interior holes, bead overlap at all acute corners, or topology-changing medial-axis/gap fill. No claim of production slicer equivalence.
- Per-planner 32 million validation/scan checks, cancellation checked during traversal, original point/path limits and 400 loops/layer enforced; quadratic polygon validation can reject very complex contours rather than silently returning a partial result. The original mesh-edge chain routine can still drop open chains; exact slicing at degenerate shared vertices needs additional audit.

## Integrating #706 / #709 without duplicated implementations

Use `planar::scan_lines(rings, pitch, bead_width, budget)` in the contour planner, not legacy `gcode::infill(rings, pitch)` for sparse fills. Compute ordinary pitch as width × 100 / density; density 0 means no sparse infill. Solid regions should be single-family at pitch = width (regardless of sparse grid/triangle selection). Sparse grid: two directions, family pitch ×2; triangle: three directions, family pitch ×3. Rotate rings into scan coordinates and rotate paths back, reuse the same work budget. Preserve all existing port keys, resolve appended settings by key, and rerun every fixture on the integrated SHA. Global first/last layer counts alone do not handle every exposed local shelf/roof; treat local skin detection as unverified.

## Verification status

New Rust tests cover normalization, small cavities, invalid/touching/collapsed loops, cancellation, correction target selection, brim and skirt analytic geometry, disjoint brim collision, corner retention, independent sparse pitch, hole clipping, unchanged second layer, repeated application, legacy missing parameter defaults, rank sorting, seam determinism, rectangular solid path volume, and hollow rectangular prism G-code relative-E readback. The 2% checks are acceptance thresholds, not measured results. The readback is restricted to the generated relative-E body, not a general G-code interpreter (#949).

Manual timing fixture (10, 100, 300 layers; release mode, report path/point counts and elapsed wall-clock time):
```sh
cargo test --release --locked gcode_nodes::tests::planar_paths_benchmark -- --ignored --nocapture
```

Required gates on the final integrated SHA:
```sh
cargo fmt --all -- --check
cargo check --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

The current chat environment had no rustc/cargo/rustfmt and could not resolve GitHub for a shell clone. Source was inspected and committed through GitHub's API. No local compilation, fmt, test, timing result, actual printer run, or independent proof of general offset robustness. GitHub Actions is the verification path; do not close issues or merge until the target SHA is green and earlier draft conflicts and remaining acceptance criteria are resolved.

## Consolidation follow-up (six-issue lane)

The existing #1158 branch is the integration candidate for #642, #643, #644, #648, #653, #659. The previous Linux Check run 47838574639 failed at rustfmt, so its check, strict Clippy and tests never ran. This follow-up applies the reported rustfmt hunks to both files and reconciles the #705/#706/#709 functionality in the same existing planner. It does not merge or close those drafts or issues. Do not merge those three older overlapping PRs verbatim.

- The existing adhesion inputs keep their positions. New keys `top_layers`, `density`, `pattern`, `angle`, `alternate` are appended and read by key. Defaults are 0/0/0/0/0. Top and bottom counts are global layers, not local exposed-skin detection.
- Solid layers, including density 100%, use single-family fill at bead-width pitch, with optional angle/alternation; grid and triangle are sparse-fill options. Families share nominal density by multiplying pitch by family count; crossing overlap and finite-boundary effects are not a physical density guarantee.
- Pattern rotation reuses the same bounded parity scanner. Added analytic axis-aligned length, sparse pitch, top/bottom, alternation, invalid density, hole clipping, cancellation and a corrected torus middle-section fixture. The earlier hollow box/tiny-hole, vase, adhesion, wall order, relative-E volume and timing tests are retained.
- No changes to standalone vase export, printer-specific writer, manufacturing diagnostics or 3MF package. Arbitrary-angle bead clearance, local roof/floor skins, topology-changing offsets, thin-wall gap fill, true pattern volumetric accuracy and exact default-byte parity remain unverified or unsupported. The triangular pattern's independent length oracle, release benchmark and actual printer tests are still outstanding.
- The shell in this chat cannot resolve GitHub and has no Rust toolchain. New exact-SHA gates must be checked via GitHub Actions; do not label this a validated implementation until those gates succeed.

### Boundary-clearance follow-up

Each scan row now subtracts the union of radius-half-bead capsules around all innermost wall segments from the even/odd material spans. This enforces centreline clearance at sloping edges and hole tangencies, rather than only shortening segment endpoints along X. It uses the same cancellation/work/path budget and retains the existing global row phase. The guarantee is geometric clearance to wall centrelines, not full deposited-bead union simulation. Independent 10 mm square slab-intersection length expectations with 0.5 mm bead/pitch are zigzag 180.5 mm (19 × 9.5), grid 190 mm (2 × 10 × 9.5) and triangle 187.00555349946515 mm (7 horizontal rows plus 9 at each of 60/120 degrees). These are reference calculations, not executed Rust results. The test also samples path centres and checks entire segment-to-boundary distances for holes at four angles.

## Latest-main integration candidate (2026-12-08)

Base `29305e2b9b9015ac1143966cab004438eed03623`; the consolidated code and history from #1158 at `c0af05a7833eed532f89d7477c141908d7d70f9f` are reused, not independently rewritten. Both base and old merge-base had identical `src/gcode_nodes.rs` blob `a018ebd67afa87d079ad10101cd69e75e52c4de4`. The previous exact-head Check run 47844439489 failed at rustfmt (four hunks, Linux; Windows skipped). Apply those four hunks in this candidate, and add a checked section path: invalid references/nonfinite intersections/open or branching chains fail rather than silently dropping a component. The standalone vase entry point keeps the prior permissive policy and exact normal-case chain ordering. Cancellation is checked during intersection, adjacency construction and traversal. A tetrahedron area oracle (2 mm² at z=1) and mixed valid/open, duplicate-face, invalid-index, invalid-height and cancellation cases exercise the distinction. The existing inherited fixtures remain; no new codec, support or compensation algorithm. Do not merge both candidates or blind-cherry-pick #705/#706/#709. #708/#1156 and newer adapter changes still require reconciliation. No local Rust, DNS clone unavailable. The new target CI is not yet verified; original acceptance gaps (local skin, gap fill, default byte parity, arbitrary bead overlap and real printing) remain open.
