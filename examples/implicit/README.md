# Implicit geometry examples

Open individual `.morph` files in NODES3D. Each graph has an editable generator and an Output node. All surfaces are bounded sampled approximations; review mesh diagnostics before STL/3MF export. Formula examples use native expression text. Run `NODES --validate <file.morph>` once the candidate is built.

`rounded-box-intersection.morph` uses the desktop Implicit Blend node with operation 3 and rounding enabled to round the shared portion of two offset boxes. Set `round_intersection` to 0 to compare the sharp intersection with the same sampling setup. The blend distance controls rounding where the two surfaces meet; this is not a uniform face fillet or a mesh Boolean.
