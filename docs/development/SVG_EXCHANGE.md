# SVG exchange (experimental static subset)

Base: `3fcf10c7d256823d7da57dfde5fd212e77a98422`. Related: #261. No SVG-specific source or open PR title was found in the initial main/open PR snapshot; #895 also touches src/lib.rs, so recheck the small module registration during integration. No changes to DXF, Boolean, NURBS mathematics, text outlining, mesh import or project persistence.

## Native Rust API and CLI

- `nodes::svg_io::parse_svg(bytes, stop)` returns a bounded document preserving compound paths, group hierarchy, local affine transforms, IDs, fill-rule and supported presentation/inline styles.
- `encode_svg(&doc, stop)` produces deterministic static SVG, normalizing path syntax to absolute M/L/Q/C/A/Z and transforms to matrices. Original absolute root length units are retained. No sampled polyline conversion for curves.
- `doc.curves_mm(stop)` converts centerlines into separate native NURBS spans, grouped by path and subpath, with closure recorded. Coordinates are mm, Y up, page bottom-left origin. Lines and polynomial Béziers retain their degree; elliptic arcs use rational quadratic spans (up to four per arc). Exact representation in real arithmetic is subject to f64 error; unresolved numeric cases return errors.
- `SvgDocument::from_polynomial_nurbs_mm(width, height, curves, stop)` exports clamped planar, unweighted degree 1–3 curves, splitting multispan polynomials through the existing knot-insertion API. One open path per supplied curve; no inference of closure by coincident endpoints. Rational, periodic, unclamped, nonplanar and higher degree curves are explicitly rejected. Native rational-curve-to-arc reconstruction is not implemented; original SVG arc commands do survive document round trips.
- `cargo run --bin nodes-svg -- --roundtrip input.svg output.svg` parses and writes SVG atomically.
- `cargo run --bin nodes-svg -- --inspect input.svg` reports physical dimensions and native curve/subpath counts.

No desktop import node, graph-value adapter, GUI menu or filled-region construction has been added. The standalone module/API and CLI are the first integration boundary.

## Supported subset

Absolute and relative M/L/H/V/C/S/Q/T/A/Z; implicit repeats and shorthand reflection, compact arc flags, exponents, multiple subpaths; path, rect (including rounded corners), circle, ellipse, line, polygon and polyline. Groups, matrix/translate/scale/rotate/skew, viewBox and preserveAspectRatio none/meet alignments. Absolute px/mm/cm/in/pt/pc/Q lengths; absent root dimensions use a documented standalone default of 300 × 150 CSS px. CSS px = 25.4/96 mm. Basic named colors, hex and comma-separated rgb/rgba; fill/stroke, currentColor, fill-rule, opacity and selected stroke attributes. Simple title/desc are discarded as non-geometric metadata.

This is not a browser renderer. Percentage and font-relative units, nested SVG viewports, slice alignment, use/defs, gradients, CSS selectors, style sheets, text outlines, masks, clipping, filters, images, links and animation are unsupported. Unsupported visible content is rejected rather than silently omitted. Viewport clipping is not applied to the CAD centerlines. Stroke/fill styling remains in the document, not the native geometry result. The native bridge does not construct filled polygons or stroke meshes.

## Security and limits

UTF-8 only, plus ASCII-only documents declaring `US-ASCII`/`ASCII` (non-ASCII bytes with those declarations and all other encoding declarations are rejected); reject DTD/entity declarations, processing instructions, foreign namespaces and unsupported elements/attributes. No script evaluation, network or resource resolution. XML parser uses the existing locked xml-rs dependency. Maximum 8 MiB input/output, 20,000 elements, 64 nesting levels, 100,000 path commands, 256 transforms per list, bounded numeric magnitude, cancellation and a native knot insertion work budget. Non-finite values and numeric underflow to zero rejected by the path scanner. Atomic replacement uses the existing persistence helper. These are defensive limits, not a formal security audit.

## Verification status

- Added Rust unit and integration tests for grammar, shorthand reflection, compact flags, malformed numbers, document round trip, W3C triangle01 geometry and compact-number examples, compound paths, nested transforms, physical dimensions, native polynomial export including multiple spans, rational quarter-circle midpoint, rotated elliptical arcs (all flag combinations), radius correction, XML active/external content rejection, depth/size limits and cancellation.
- Independently checked the ellipse-to-rational-quadratic equations with Python f64 arithmetic for 10,000 generated arcs (seed 936, radii 10^-2 to 10^3, centers within ±100, random angle/sweep). Maximum normalized ellipse residual 2.850e-9 and maximum scaled midpoint distance 1.147e-9. This is a mathematical cross-check of the formula, **not execution of the Rust codec or a certified geometric bound**.
- Local Rust toolchain and direct GitHub network are unavailable in this session. `cargo fmt --all --check`, `cargo check`, strict Clippy, Rust tests and external CAD application round trips have not been run locally. The new source has not been rustfmt-verified. Review CI for the exact head; do not merge this draft without passing checks.
- Suggested focused verification: `cargo test --lib svg_io`; `cargo test --test svg_exchange`; `cargo check --bin nodes-svg`; then project-wide gates.

## References

- [W3C SVG 2 Paths](https://www.w3.org/TR/SVG2/paths.html), sections 9.3 and 9.5, including triangle01 and compact-number examples.
- [W3C SVG 2 Coordinate Systems](https://www.w3.org/TR/SVG2/coords.html)
- [W3C SVG 2 Painting](https://www.w3.org/TR/SVG2/painting.html)
- [W3C SVG 2 Document Structure](https://www.w3.org/TR/SVG2/struct.html)
