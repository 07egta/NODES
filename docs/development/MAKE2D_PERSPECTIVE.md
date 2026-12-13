# Make2D: bounded perspective projection

## Existing baseline

The existing `solidcraft_geom::hlr` is the orthographic Make2D kernel. It already
produces visible, hidden and uncertain pieces, exact line and conic geometry where
available, silhouettes of supported analytic surfaces, tangent-edge filtering and
covered-piece suppression. This change leaves that route intact.

## New API

```rust
use solidcraft_geom::{Vec3, hlr::{Options, perspective::{PerspectiveView, perspective_hidden_lines}}};

// bodies: portable B-reps; scene: HLR rigid placements
let camera = PerspectiveView::new(
    Vec3::new(0., -100., 50.), Vec3::Y, Vec3::Z, 100., 1.,
)?;
let drawing = perspective_hidden_lines(&bodies, &scene, &camera, &Options::default(), &|| false)?;
```

- Each perspective ray is made parallel by the projective map
  `(x,y,d) -> (f*x/d,f*y/d,f*f/d)`. Depth order is preserved.
- Planar faces and their trims (including multiple loops) are mapped before
  calling the existing HLR engine. Each placement is mapped independently.
- Lines are exact; circle and ellipse arcs become rational quadratic spans.
  Positive polynomial/rational spline controls are transformed projectively.
  Continuous clamped quadratic spans can be returned as exact 2D conics
  restricted to the classified parameter intervals; other curves retain the
  existing HLR accuracy report, including sampled output.
- Existing source indices, visibility, covered flags, unsupported-trim
  diagnostics and cancellation are retained. Parameters describe the *mapped*
  curves, not necessarily the original curve parameter.
- Focal distance determines the image size in mm; this is not a fixed-scale
  orthographic manufacturing view.
- Unsupported nonplanar faces, near-plane clipping, intersection records with
  model-space fitting tolerances and unsafe weight/coordinate ranges return an
  explicit error. Even an arc whose actual locus is in front may be conservatively
  refused when a control point lies behind the near plane.
- This is a planar-face increment. Curved-face perspective silhouettes,
  general NURBS surface perspective HLR, viewport/command integration and Rhino
  comparative testing remain future work. HLR classification and coverage
  still use the existing finite tolerances/sampling; analytic output geometry
  is not a certificate of visibility.

## Verification

Rust regressions cover a cube's three hidden edges, partial occlusion by a second
box, duplicate placements, depth-dependent extent and preservation of the input,
near-plane/unsupported/invalid inputs and cancellation, the pinhole equation,
a tilted ellipse's rational projection and restricted conic, and incidence of
a projected plane under a rigid placement.

Independent JavaScript geometry checks (not execution of the Rust code) found
the expected three hidden cube edges [0,4,8], and visible/hidden/visible samples
of a partly obscured edge. Over 1,001 samples of a tilted rational quadratic arc,
direct pinhole projection and homogeneous control mapping agreed within
8.96e-16 mm in the tested coordinates.

Local Rust compilation, rustfmt, Clippy, integrated regression execution and
Rhino comparison are pending; no performance or full Rhino parity is claimed.
