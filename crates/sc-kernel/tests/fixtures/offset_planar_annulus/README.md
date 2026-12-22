# STEP quarter-annulus: planar export reference check

The input compatibility fixture uses an offset, exactly horizontal line
revolution with an unambiguous trim from radius 10 to 12 mm. The solution
recognizes a one-sided bounded native carrier and writes the **planar face**
with its existing trim edges instead of an unbounded line swept about the axis.
The legacy equivalent native file reopened in NODES but an independent OCCT
reader transferred three faces rather than one. This check reads a file
produced by the current native writer, not a hand-reconstructed replacement.

From the repository root, with optional Python `OCP` available:

```sh
NODES_OFFSET_ANNULUS_DIR=offset-step-out cargo test --locked -p solidcraft-kernel --lib emit_offset_planar_quarter_for_external_reader -- --ignored
python -B crates/sc-kernel/tests/fixtures/offset_planar_annulus/check_annulus_occt.py offset-step-out/offset-annulus-native.step
```

The fixture output directory must not exist. The Rust fixture independently
checks a retained planar carrier and native reopen. The Python oracle confirms
a valid open sheet with one face and four edges, area 11π mm², the inner and
outer trim, and +Z normals. The code was validated on Linux with OCP 7.8.1.1.
It does not imply arbitrary annular surface compatibility, nonhorizontal
revolutions, or Windows validation.

The writer check uses the segment length in the internal Truck serializer's
LINE vector. It does not interpret an arbitrary foreign STEP LINE vector
magnitude as a bounded profile interval.
