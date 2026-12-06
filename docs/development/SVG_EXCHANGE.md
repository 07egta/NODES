# SVG exchange

Base: `3fcf10c7d256823d7da57dfde5fd212e77a98422`. Related: #261 (interoperability; SVG is a separate format). Main tree and open PR list reviewed; no SVG-specific source or open PR title found. Existing mesh import remains unchanged.

Plan: a Rust-only SVG path document codec with strict static subset, exact segment data, explicit transforms and physical viewport, native Bézier/NURBS bridge, and round-trip/security tests. No DXF, Boolean, core NURBS, text outlining or external resource resolution. Use the existing xml-rs dependency. Local Rust compiler and direct Git network are unavailable in this chat; CI is required before merge.

References: [SVG 2 paths](https://www.w3.org/TR/SVG2/paths.html), [coordinates](https://www.w3.org/TR/SVG2/coords.html), [painting](https://www.w3.org/TR/SVG2/painting.html), [structure](https://www.w3.org/TR/SVG2/struct.html).
