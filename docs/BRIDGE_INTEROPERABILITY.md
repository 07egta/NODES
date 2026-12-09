# PROJECT BRIDGE — CAD interoperability (phase 1)

Reworked onto current main from closed PR #196 (rework/196-20261129).

## Scope

The mesh import node now accepts STL, OBJ and a deliberately limited 3MF Core subset.
It reads the ZIP central directory, validates the start-model relationship, checks
CRC/size and imports indexed triangle geometry in millimetres. Stored and raw
DEFLATE entries are supported. Supported unit conversions: micron, millimeter,
centimeter, inch, foot and meter. Build items instantiate meshes with row-vector
affine transforms; reflected instances reverse winding. Multiple build items
are combined in a single mesh without welding across items. Disable the existing
centre/bed inputs to retain absolute file placement. Extra node scale is applied
after unit conversion.

This is geometry-only import: names, colour, base materials, print settings and
the editable source graph are not retained. UTF-8 Core flat model meshes are
read from the package's single internal start part. In addition to the
conventional `/3D/3dmodel.model` (or its legacy relative spelling), a target such
as `/3D/Print-job_2026.model` is accepted. The name must start with an ASCII
letter or digit and use only ASCII letters, digits, hyphens and underscores
before `.model`. The ZIP entry must match exactly; a missing target never falls
back to the conventional name. Components/assemblies, required extensions,
extension attributes/elements, non-model object types, other target forms,
ZIP64, encrypted or multidisk ZIP are unsupported and rejected. No archive contents are extracted to
disk; no external relationships are followed. This is not a full OPC/3MF
validator (e.g. content types and unused parts are not validated). It does not
prove self-intersection freedom, closed topology, shell nesting or printability.

Limits: 64 MiB input/model XML, 256 KiB start relationships, 4096 ZIP entries and
resources, 250k total resource and expanded vertices, 500k total resource and
expanded triangles, finite coordinates and bounded XML complexity. Decompression
is bounded but not interruptible internally; cancellation is checked around it.
The existing miniz_oxide 0.9.1 package is now used directly with its existing
MIT-selected license; the lockfile already included it. No proprietary SDK
or new package version is introduced.

## Compatibility baseline

| Format | Existing capability / this branch | Not claimed |
|---|---|---|
| STL | binary/ASCII mesh import/export | units are not embedded in standard STL; CAD history |
| 3MF | experimental Core export; flat Core geometry import | full 3MF, slicer projects, material round-trip |
| OBJ | geometry import/export | texture/material fidelity |
| PLY | binary export | import |
| STEP, IGES | existing B-rep import/export nodes | full AP242, assemblies, external CAD equivalence |
| GHX | bounded inspection and limited scalar conversion | binary GH, arbitrary component execution |
| GLB/glTF, SVG, DXF, 3DM | not added in this change | any new support |
| CSV, JSON | not extended in this change | general geometry round-trip |

## Verification gates

- Run cargo fmt --all -- --check, cargo test --locked --all-targets on Linux/Windows.
- Run the new integration tests for Core round-trip, independent raw-DEFLATE fixture,
  multiple placements, units, reflected winding, corrupt archives, unsupported
  components and extensions, and cancellation.
- In Bambu Studio, OrcaSlicer and PrusaSlicer open a NODES 20 mm cube and two
  separate parts in STL and 3MF; verify dimensions, orientation, body count and
  layer preview. Save a simple geometry 3MF and test NODES import; record rejection
  if an unsupported project/extension is used.
- In Rhino, Fusion, Plasticity and Blender check applicable STL/OBJ/STEP/IGES
  dimensions and topology. Record software versions, actual observations and
  losses. Do not mark formats compatible solely from internal round-trip tests.

Checks actually run for this port: `cargo check --locked --tests` compiled on Linux. Unit and
integration tests run in CI only; slicer/CAD-application checks above are still not done.

References:
- https://3mf.io/spec/
- https://github.com/3MFConsortium/spec_core
- https://docs.rs/miniz_oxide/0.9.1/miniz_oxide/inflate/fn.decompress_to_vec_with_limit.html
- https://github.com/3MFConsortium/lib3mf (BSD-2-Clause, possible independent future validator; not integrated)

## STL

ASCII STL parsing already uses the facet/loop state machine on main. This change only lets a
UTF-8 byte-order mark in front of an ASCII STL be skipped. Several `solid` blocks in one file are
accepted by the state machine already.
