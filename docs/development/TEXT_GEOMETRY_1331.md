# #1331 文字造形 (first independent increment)

Base: `29305e2b9b9015ac1143966cab004438eed03623`. Refs #1331, #400, #259. No issue closure.

## Contract

- `nodes::text_geometry::layout` takes a serializable TextSpec and optional caller-provided font bytes; no global font state or system-dependent implicit fallback. Default uses the existing NODES JP font.
- Japanese ideographs, precomposed kana, ASCII and supported Japanese punctuation/full-width glyphs. Horizontal simple advance and explicit extra spacing; upright vertical columns with native vertical advance or counted em fallback. Rigid glyph-by-glyph tangent placement along a planar polyline, measured by arc length; no stretching. Missing or unsupported glyphs are errors with code point; whitespace consumes advance.
- Chord-bounded subdivision of quadratic/cubic outlines, closed polyline output, alternating winding nesting, disconnected regions, holes and islands. Nonzero winding arrangement resolves intersecting strokes (e.g. 日 and A), splits edges, removes internal boundaries and requires unambiguous manifold closed contours. Point-touching, tiny or unresolved arrangements fail explicitly. Existing `kernel_bridge::extrude` consumes each region separately. Areas and volumes are of the polygonal approximation, not exact font Beziers. Inter-glyph overlaps are not unioned or certified.
- Bounded font bytes (32 MiB), characters (512), per-glyph and total points, predicate budget and cancellation. Caller gets no partial result on error.
- TextSpec JSON round trip is separate from .morph; no graph schema, existing TextStyle, saved node ID or port key changes. External bytes must be supplied again; caller must preserve exact local font revision for reproducibility.

## License and upstream audit

Existing `assets/MorphletJP.ttf` is renamed Noto Sans JP (Adobe copyright, SIL OFL 1.1, existing `assets/FONT-LICENSE.txt` and `licenses/fonts/Noto-Sans-JP-OFL.txt`). Use and creation of document/geometry, font embedding, and font redistribution are separate. OFL allows use and distribution subject to its conditions, including copyright/license and reserved names; the font itself remains OFL. Local font permissions are caller-declared, not automatically verified; do not embed or redistribute local bytes. The serialized recipe contains a label/index/declaration only, not font data. Existing locked ttf-parser 0.25.1 is now explicitly used, no new package/version; MIT selected in existing third-party notices.

SolidCraft's former shaping engine and fonts were deliberately removed (docs/SOLIDCRAFT_CHANGES.md, crates/sc-sketch/src/text.rs). Do not restore its dependencies or alter old sketches. #686 adds text value/UI and #523 adjusts B-rep sewing; this independent geometry module does not alter those algorithms. The shared lib.rs gets only a module declaration.

## Validation and gaps

`cargo fmt --all -- --check`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --locked --test text_geometry_tests`, `cargo test --all-targets --locked`. CI Check Linux and Windows. Real bundled glyphs with known hole counts and deterministic recipe/layout; analytic nested squares and Bezier area; hole extrusion volume and topology. Independent audit: decoded actual NODES JP font blob 2ba38277c07f94b6e7b870e2b0f6f05d48768de9 (1000 units/em), verified cmap/contour counts, U+2FA1F absent, Shapely union for 日 = 243413 font-unit² (24.3413 mm² at 10 mm/em, 73.0239 mm³ at 3 mm depth); analytical quadratic area for O and 8 = 17.2897916667 and 15.2995791667 mm². Local compiler/clone unavailable in the chat environment; results pending exact CI. Not yet: general OpenType shaping (kerning/ligatures/vertical alternates), variable font axis selection, surface placement, UI/graph binding, .morph recipe integration, exact Bezier-to-Brep contour fidelity, general ambiguous/touching font topology, local font content identity. Never represent these as implemented.
