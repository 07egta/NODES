# 用紙空間・複数シート / Paper-space layout

Refs #1067, #1050 (partial). Base `b6adb9e7688104acc1971ac87c617ca8b9fc0699`.
Independent PR #1076. Rust only; no new dependencies or persistence migration.

## Contract

- `solidcraft_geom::drawing_layout::LayoutBook`: ordered pages with nonzero, unique IDs; insert, remove, replace, reorder and explicitly ordered print selection. 128 pages and 128 details/page maximum.
- `SheetPage`: reuse the existing Sheet, DrawingBorderProfile and TitleBlock. All coordinates are sheet mm measured from the lower-left. Resizing/reorientation revalidates existing detail placement, title overlap and print windows before committing; invalid changes leave the old state intact.
- `Detail`: orthographic ViewFrame and immutable Scale. Resizing changes the visible extent, not the scale. Model-plane and paper clip rectangles are explicit. Existing similarity maps analytic Seg2 paths; physical stroke width is unchanged. Straight-line centrelines can be clipped; arbitrary curves and ink/stroke outlines still require a real clip-capable consumer. Reject invalid/overlarge coordinates and mappings with excessive translation roundoff.
- `drawing_border_stroke` and `title_outline_stroke` use the actual paper::Item::Stroke contract. Existing reference fields, centring/trimming marks, title cells and label/value boxes remain available in the reused layout metadata; the outline functions do not render those labels, cells or marks.
- `prepare_output` borrows the validated paper::Prepared scene, requires exact canonical sheet size, supplies the print window and physical millimetres (SVG) / points (PDF). The range masks the original sheet; it never auto-fits or resizes the media. Page order is selected in the book. No output-side clipping guarantee is implied.

## Existing integration limits

On the audited main, paper.rs explicitly provides checked strokes/fills but no text, clips or actual writer; no in-tree sheet PDF/SVG encoder was found. Open #936 is SVG path exchange, not a merged sheet writer. Existing dimension measurements/labels are model-space data; paper annotations must use their own physical mm sizes, not the detail scale. Text glyphs, real dimension placement and final label sizing, full border/title rendering, arbitrary-curve and stroke clipping, per-view grouping, desktop UI and multi-page PDF generation/export are **not implemented or verified here**. No Make2D, dimension generation, hatching, camera, writer engine or saved-format core modifications. No dependency on #936. #1080 (drafting styles) touches the same library module registration file only; reconcile registrations at integration.

## Verification

Added six Rust test functions: fixed-scale geometry/stroke width; A4/A3/A2/A1/A0/Arch E media and print windows plus custom 2400 × 1200; transactional resizing and invalid inputs; existing frame/title outline scene and overlap; straight-line clipping; ordered IDs and sheet cap. Local cargo/rustc and direct git network unavailable, so Rust fmt/check/Clippy/test **not executed locally**. An independent JavaScript arithmetic check passed 80 assertions (7 sizes in both orientations, 6 scale/size cases, 6 clipping cases); this does not execute the Rust implementation or generate output files.

Run `cargo fmt --all -- --check`, `cargo check --workspace --locked`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test -p solidcraft-geom drawing_layout --locked` and the repository's complete CI gates. With actual writers available, verify real SVG width/height and viewBox, PDF MediaBox, 100% print scale, clip masks and text cap heights with reference rulers; verify multi-page mixed sizes and physical prints on Windows. No actual PDF, SVG, printer or GUI result claimed. Do not merge until exact-head required checks and review succeed.
