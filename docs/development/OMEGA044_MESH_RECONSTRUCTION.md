# Ω044 — Mesh Repair / reconstruction

Base: e0ba6a0db6947954963824bd88fcb2312ec690fe (main at start). AI: ChatGPT (GPT-6.2).
Scope: bounded point/vertex-envelope reconstruction, separate from exact local repair.
Coordinate: earlier draft #99 owns boundary-loop extraction and safe planar hole filling; #215 owns Params/Display/Mesh registry expansion; #27 owns mesh Boolean. Do not reimplement those changes or edit the shared registry before coordination. #48 integrated MIT OR Apache-2.0 SolidCraft and the bridge; reuse NODES's existing point-cloud and gyroid tetrahedral sampling utilities rather than importing another kernel.

## References and design
- Rhino 8 ShrinkWrap (introduced in V8): https://docs.mcneel.com/rhino/8/help/en-us/commands/shrinkwrap.htm — points/meshes, edge length, offset, smoothing, feature loss. Rhino 9 public reference: https://docs.mcneel.com/rhino/9mac/help/en-us/commands/shrinkwrap.htm — same broad options; no claim about internal implementation or numerical parity.
- Rhino 8 MeshRepair: https://docs.mcneel.com/rhino/8/help/en-us/commands/meshrepair.htm — diagnostics and local operations distinct from reconstruction.
- Houdini VDB from Polygons: https://www.sidefx.com/docs/houdini/nodes/sop/vdbfrompolygons — unsigned distance for open surfaces versus signed classification and cavity preservation. Remesh to Grid: https://www.sidefx.com/docs/houdini/nodes/sop/remeshgrid.html — grid reconstruction can erase small features and UVs.
- Liepa (2003), Filling Holes in Meshes: https://doi.org/10.2312/SGP/SGP03/200-206 — boundary identification, triangulation, refinement, fairing; local repair is not a volumetric substitute.
- Jacobson et al. (2013), Robust Inside-Outside Segmentation using Generalized Winding Numbers: https://igl.ethz.ch/projects/winding-number/ — later oriented-triangle occupancy candidate, not code reuse.

Plan: explicit world-unit sampling step and positive inflation radius. Sample union of point-centered balls; reconstruct a piecewise-linear binary isosurface with consistent tetrahedra. It is not a signed distance field, a guarantee of solid interiors, a triangle-surface wrapper, a feature-preserving repair, or a Rhino-compatible result. Reject grid/work/output limits, invalid coordinates, cancellation and invalid topology. No new dependencies. Keep existing serialization and graph IDs unchanged in the first kernel checkpoint; node/CLI wiring is a subsequent coordinated step.

Acceptance fixtures: single point sphere approximation (analytical volume and radial error); separated vs overlapping points; coordinate translation; undersampled radius; resource limits; cancellation; indexed closure and nondegenerate faces. Later: broken STL, open meshes, thin gaps, multiple bodies, measured deviation/volume/lost features and actual memory/time; distinguish orientation/topology checks from self-intersection certification.

## Checkpoint
Initial documentation only. Local environment has no Rust/Cargo and cannot resolve github.com for a git checkout; GitHub connector reads/writes available. Current main combined-status returned no status entries (not proof of CI success). Linux/Windows CI required before merge. No local test, performance, GUI or GH parity evidence.
