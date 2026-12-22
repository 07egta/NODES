# Blender PLY body-color interoperability check

This optional test uses real PLY files from the NODES exporter for two
asymmetric, disconnected bodies. It checks POINT sRGB colors in the combined
file and each numbered split file, and checks each body's coordinates and
four triangular faces. A temporary copy swaps only the RGB bytes: Blender must
report the inverted colors at the same coordinates. The original files are
not changed.

From the repository root, choose an unused output directory and run:

```sh
NODES_CG_FIXTURE_DIR=ply-color-fixture cargo test --locked --test cg_export_cross_format emit_cg_fixture_for_external_reader -- --ignored
blender --background --python-exit-code 1 --python tests/fixtures/cg_export_cross_format/check_blender_ply.py -- ply-color-fixture
```

Verified with Blender 4.3.2 on Linux, using explicit Y-forward/Z-up, unit scale,
scene units disabled and sRGB import. This checks numerical import, not
rendered color, triangle winding in Blender, default scene units, or Windows.
The ordinary Rust test does not require Blender.
