//! Resolve typed and already-picked coordinates through the existing work plane.
//!
//! This adapter does not own GUI gestures, command tickets, history or layers.
//! Capture one WorkPlane at the start of a command; revalidate the caller's
//! document/plane/layer revision before consuming the prepared geometry.

use crate::curve_geometry::{MAX_CONTROLS, Point3};
use crate::direct_creation::{Axes, CreateRequest, PreparedCreation};
use crate::kernel_bridge::{R, Stop, limits, stopped};
use crate::work_plane::{CoordinateInput, WorkPlane};

/// A numeric input or a world position already accepted by the viewport.
/// Picked positions are never transformed a second time or silently snapped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PointInput {
    Numeric(CoordinateInput),
    Picked(Point3),
}

impl PointInput {
    pub fn numeric(text: &str) -> R<Self> {
        CoordinateInput::parse(text).map(Self::Numeric)
    }

    fn resolve(self, plane: WorkPlane, reference: Option<Point3>) -> R<Point3> {
        let input = match self {
            Self::Numeric(input) => input,
            Self::Picked(xyz) => CoordinateInput {
                xyz,
                world: true,
                relative: false,
            },
        };
        plane.resolve(input, reference)
    }
}

/// All sizes are model millimetres; arc angles are degrees. Coordinate
/// arguments are resolved in order: each relative point uses the preceding
/// accepted world point, or the explicit initial reference for the first one.
#[derive(Clone, Debug)]
pub enum PrimitiveInput {
    Point(PointInput),
    Line([PointInput; 2]),
    Polyline {
        points: Vec<PointInput>,
        closed: bool,
    },
    Rectangle {
        corner: PointInput,
        width: f64,
        depth: f64,
    },
    Circle {
        center: PointInput,
        radius: f64,
    },
    Arc {
        center: PointInput,
        radius: f64,
        start_deg: f64,
        sweep_deg: f64,
    },
    ArcThreePoints([PointInput; 3]),
    Spline {
        points: Vec<PointInput>,
        degree: usize,
    },
    PlaneSurface {
        corner: PointInput,
        width: f64,
        depth: f64,
    },
    BilinearSurface([PointInput; 4]),
    Box {
        corner: PointInput,
        width: f64,
        depth: f64,
        height: f64,
    },
    Sphere {
        center: PointInput,
        radius: f64,
    },
    Cylinder {
        base: PointInput,
        radius: f64,
        height: f64,
    },
    Cone {
        base: PointInput,
        radius: f64,
        height: f64,
    },
}

impl PrimitiveInput {
    /// Reuse the existing f64 coordinate and exact geometry contracts.
    /// No document edit, tessellation substitute or new geometry algorithm.
    pub fn resolve(self, plane: WorkPlane, mut reference: Option<Point3>) -> R<CreateRequest> {
        let frame = plane.plane();
        let axes = Axes {
            x: [frame.x.x, frame.x.y, frame.x.z],
            y: [frame.y.x, frame.y.y, frame.y.z],
        };
        let normal = frame.normal();
        let mut next = |input: PointInput| -> R<Point3> {
            let world = input.resolve(plane, reference)?;
            reference = Some(world);
            Ok(world)
        };

        Ok(match self {
            Self::Point(p) => CreateRequest::Point(next(p)?),
            Self::Line([a, b]) => CreateRequest::Line {
                from: next(a)?,
                to: next(b)?,
            },
            Self::Polyline { points, closed } => {
                if points.len() > limits::MAX_PIECES {
                    return Err("ポリラインの頂点が多すぎます。".into());
                }
                CreateRequest::Polyline {
                    points: points.into_iter().map(&mut next).collect::<R<_>>()?,
                    closed,
                }
            }
            Self::Rectangle {
                corner,
                width,
                depth,
            } => CreateRequest::Rectangle {
                corner: next(corner)?,
                axes,
                width,
                depth,
            },
            Self::Circle { center, radius } => CreateRequest::Circle {
                center: next(center)?,
                axes,
                radius,
            },
            Self::Arc {
                center,
                radius,
                start_deg,
                sweep_deg,
            } => CreateRequest::Arc {
                center: next(center)?,
                axes,
                radius,
                start_deg,
                sweep_deg,
            },
            Self::ArcThreePoints([a, b, c]) => {
                CreateRequest::ArcThreePoints([next(a)?, next(b)?, next(c)?])
            }
            Self::Spline { points, degree } => {
                if points.len() > MAX_CONTROLS {
                    return Err("制御点数が対応範囲外です。".into());
                }
                CreateRequest::Spline {
                    points: points.into_iter().map(&mut next).collect::<R<_>>()?,
                    degree,
                }
            }
            Self::PlaneSurface {
                corner,
                width,
                depth,
            } => CreateRequest::Plane {
                corner: next(corner)?,
                axes,
                width,
                depth,
            },
            Self::BilinearSurface([a, b, c, d]) => {
                CreateRequest::BilinearSurface([next(a)?, next(b)?, next(c)?, next(d)?])
            }
            Self::Box {
                corner,
                width,
                depth,
                height,
            } => CreateRequest::Box {
                corner: next(corner)?,
                axes,
                width,
                depth,
                height,
            },
            Self::Sphere { center, radius } => CreateRequest::Sphere {
                center: next(center)?,
                radius,
            },
            Self::Cylinder {
                base,
                radius,
                height,
            } => CreateRequest::Cylinder {
                base: next(base)?,
                axis: [normal.x, normal.y, normal.z],
                radius,
                height,
            },
            Self::Cone {
                base,
                radius,
                height,
            } => CreateRequest::Cone {
                base: next(base)?,
                axes,
                radius,
                height,
            },
        })
    }

    /// Prepare off the GUI thread. Preview and confirmation share the
    /// resulting native value; the caller inserts it with Project::cad_insert.
    pub fn prepare(
        self,
        plane: WorkPlane,
        reference: Option<Point3>,
        stop: Stop<'_>,
    ) -> R<PreparedCreation> {
        stopped(stop)?;
        self.resolve(plane, reference)?.prepare(stop)
    }
}
