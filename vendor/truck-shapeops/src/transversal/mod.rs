mod divide_face;
mod faces_classification;
mod history;
mod integrate;
mod intersection_curve;
// SolidCraft: expose the constructor for workspace regression coverage of the vendored fix.
#[doc(hidden)]
pub use intersection_curve::IntersectionCurveWithParameters;
// SolidCraft: lets workspace regressions walk every intersection chain the other way.
#[doc(hidden)]
pub use intersection_curve::with_reversed_intersection_chains;
mod loops_store;
mod polyline_construction;
// SolidCraft: expose the chaining of interference segments for workspace regression coverage.
#[doc(hidden)]
pub use polyline_construction::construct_polylines;
pub use history::{EdgeOrigin, FaceIndex, FaceOrigin, History};
pub use integrate::{and, and_with_history, and_with_history_meshed, meshes, or, or_with_history, MeshedShell, ShapeOpsCurve, ShapeOpsSurface};
