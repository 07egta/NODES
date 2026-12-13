//! Vector icons for node kinds, drawn with the egui painter (no image files).
//!
//! Each kind has a few strokes in a 0..1 square (y grows downward), kept in a table.
//! Kinds without an entry use their category's icon, and unknown categories use the
//! generic one, so node kinds added later still get an icon without code changes here.

use eframe::egui::{self, Color32, Pos2, Rect, Stroke};
use nodes::model::NodeKind;

/// One piece of an icon, in a 0..1 square.
#[derive(Clone, Copy)]
pub enum Part {
    /// Polyline through these points.
    Line(&'static [[f32; 2]]),
    /// Filled dot at this point.
    Dot([f32; 2]),
    /// Circle outline: centre x, centre y, radius.
    Ring([f32; 3]),
}

type Glyph = &'static [Part];

const GENERIC: Glyph = &[Part::Ring([0.5, 0.5, 0.34]), Part::Dot([0.5, 0.5])];

pub(crate) const BOX: Glyph = &[
    Part::Line(&[
        [0.5, 0.12],
        [0.85, 0.3],
        [0.5, 0.48],
        [0.15, 0.3],
        [0.5, 0.12],
    ]),
    Part::Line(&[[0.15, 0.3], [0.15, 0.7], [0.5, 0.88], [0.5, 0.48]]),
    Part::Line(&[[0.85, 0.3], [0.85, 0.7], [0.5, 0.88]]),
];

const MOVE: Glyph = &[
    Part::Line(&[[0.12, 0.5], [0.88, 0.5]]),
    Part::Line(&[[0.65, 0.3], [0.88, 0.5], [0.65, 0.7]]),
];

pub(crate) const EXPORT: Glyph = &[
    Part::Line(&[[0.15, 0.5], [0.15, 0.85], [0.85, 0.85], [0.85, 0.5]]),
    Part::Line(&[[0.5, 0.12], [0.5, 0.65]]),
    Part::Line(&[[0.35, 0.27], [0.5, 0.12], [0.65, 0.27]]),
];

const IMPORT: Glyph = &[
    Part::Line(&[[0.15, 0.5], [0.15, 0.85], [0.85, 0.85], [0.85, 0.5]]),
    Part::Line(&[[0.5, 0.12], [0.5, 0.65]]),
    Part::Line(&[[0.35, 0.5], [0.5, 0.65], [0.65, 0.5]]),
];

// The STEP pair uses a faceted body rather than the generic file tray.
// Keep the transfer direction consistent with IMPORT and EXPORT.
const STEP_BODY: Part = Part::Line(&[
    [0.04, 0.48],
    [0.50, 0.69],
    [0.96, 0.48],
    [0.96, 0.74],
    [0.50, 0.95],
    [0.04, 0.74],
    [0.04, 0.48],
]);
const STEP_SEAM: Part = Part::Line(&[[0.50, 0.69], [0.50, 0.95]]);
const STEP_SHAFT: Part = Part::Line(&[[0.50, 0.04], [0.50, 0.46]]);

/// Fallback icon per category (used when a kind has no icon of its own).
const CATEGORY_GLYPHS: &[(&str, Glyph)] = &[
    (
        "数値",
        &[
            Part::Line(&[[0.1, 0.5], [0.9, 0.5]]),
            Part::Dot([0.62, 0.5]),
        ],
    ),
    (
        "データ",
        &[
            Part::Line(&[[0.2, 0.85], [0.2, 0.6]]),
            Part::Line(&[[0.5, 0.85], [0.5, 0.4]]),
            Part::Line(&[[0.8, 0.85], [0.8, 0.2]]),
        ],
    ),
    (
        "曲線",
        &[Part::Line(&[[0.1, 0.8], [0.45, 0.25], [0.9, 0.7]])],
    ),
    ("立体", BOX),
    ("変形", MOVE),
    (
        "配列",
        &[
            Part::Dot([0.15, 0.5]),
            Part::Dot([0.5, 0.5]),
            Part::Dot([0.85, 0.5]),
        ],
    ),
    ("出力", EXPORT),
    (
        "機構",
        &[
            Part::Ring([0.28, 0.68, 0.12]),
            Part::Ring([0.72, 0.32, 0.12]),
            Part::Line(&[[0.28, 0.68], [0.72, 0.32]]),
        ],
    ),
];

/// One icon per node kind. Kinds not listed here fall back to their category.
const KIND_GLYPHS: &[(NodeKind, Glyph)] = &[
    (
        NodeKind::SurfacePrincipalLines,
        &[
            Part::Line(&[[0.1, 0.7], [0.5, 0.5], [0.9, 0.3]]),
            Part::Line(&[[0.2, 0.25], [0.5, 0.5], [0.8, 0.75]]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    (
        NodeKind::SurfaceNormalCurvature,
        &[
            Part::Line(&[
                [0.1, 0.7],
                [0.3, 0.35],
                [0.5, 0.25],
                [0.7, 0.35],
                [0.9, 0.7],
            ]),
            Part::Line(&[[0.5, 0.25], [0.5, 0.05]]),
        ],
    ),
    // A parameter chart, not world axes. Mark the endpoints of
    // the primary interval: U below the chart or V to its left.
    (
        NodeKind::SurfaceDomain,
        &[
            Part::Line(&[
                [0.10, 0.06],
                [0.90, 0.06],
                [0.90, 0.56],
                [0.10, 0.56],
                [0.10, 0.06],
            ]),
            Part::Line(&[[0.5, 0.06], [0.5, 0.56]]),
            Part::Line(&[[0.10, 0.90], [0.90, 0.90]]),
            Part::Dot([0.10, 0.90]),
            Part::Dot([0.90, 0.90]),
        ],
    ),
    (
        NodeKind::SurfaceDomainV,
        &[
            Part::Line(&[
                [0.94, 0.10],
                [0.94, 0.90],
                [0.44, 0.90],
                [0.44, 0.10],
                [0.94, 0.10],
            ]),
            Part::Line(&[[0.94, 0.5], [0.44, 0.5]]),
            Part::Line(&[[0.10, 0.10], [0.10, 0.90]]),
            Part::Dot([0.10, 0.10]),
            Part::Dot([0.10, 0.90]),
        ],
    ),
    (
        NodeKind::SurfaceUvCondition,
        &[
            Part::Line(&[[0.1, 0.2], [0.6, 0.2], [0.9, 0.8], [0.4, 0.8], [0.1, 0.2]]),
            Part::Line(&[[0.25, 0.5], [0.75, 0.5]]),
            Part::Line(&[[0.35, 0.2], [0.65, 0.8]]),
        ],
    ),
    (
        NodeKind::MeshContactPairs,
        &[
            Part::Line(&[[0.12, 0.75], [0.48, 0.15], [0.7, 0.75], [0.12, 0.75]]),
            Part::Line(&[[0.35, 0.35], [0.88, 0.25], [0.76, 0.87], [0.35, 0.35]]),
            Part::Dot([0.58, 0.53]),
        ],
    ),
    (
        NodeKind::MeshExactContactPairs,
        &[
            Part::Line(&[[0.12, 0.75], [0.48, 0.15], [0.7, 0.75], [0.12, 0.75]]),
            Part::Line(&[[0.35, 0.35], [0.88, 0.25], [0.76, 0.87], [0.35, 0.35]]),
            Part::Ring([0.58, 0.53, 0.08]),
            Part::Dot([0.58, 0.53]),
        ],
    ),
    (
        NodeKind::MeshSplitPlane,
        &[
            Part::Line(&[
                [0.12, 0.24],
                [0.42, 0.24],
                [0.42, 0.76],
                [0.12, 0.76],
                [0.12, 0.24],
            ]),
            Part::Line(&[
                [0.58, 0.24],
                [0.88, 0.24],
                [0.88, 0.76],
                [0.58, 0.76],
                [0.58, 0.24],
            ]),
            Part::Line(&[[0.5, 0.1], [0.5, 0.9]]),
            Part::Line(&[[0.12, 0.24], [0.42, 0.76]]),
            Part::Line(&[[0.58, 0.24], [0.88, 0.76]]),
        ],
    ),
    (
        NodeKind::MechSpurGearProfile,
        &[
            Part::Line(&[
                [0.40, 0.10],
                [0.60, 0.10],
                [0.63, 0.26],
                [0.78, 0.20],
                [0.90, 0.40],
                [0.76, 0.50],
                [0.90, 0.60],
                [0.78, 0.80],
                [0.63, 0.74],
                [0.60, 0.90],
                [0.40, 0.90],
                [0.37, 0.74],
                [0.22, 0.80],
                [0.10, 0.60],
                [0.24, 0.50],
                [0.10, 0.40],
                [0.22, 0.20],
                [0.37, 0.26],
                [0.40, 0.10],
            ]),
            Part::Ring([0.50, 0.50, 0.14]),
        ],
    ),
    (
        NodeKind::MechGearAngle,
        &[
            Part::Ring([0.29, 0.55, 0.19]),
            Part::Ring([0.68, 0.42, 0.27]),
        ],
    ),
    (
        NodeKind::MechRackTravel,
        &[
            Part::Ring([0.48, 0.31, 0.22]),
            Part::Line(&[[0.12, 0.68], [0.88, 0.68]]),
            Part::Line(&[[0.20, 0.80], [0.80, 0.80], [0.67, 0.72]]),
        ],
    ),
    (
        NodeKind::MechFourBar,
        &[
            Part::Line(&[
                [0.16, 0.78],
                [0.34, 0.24],
                [0.82, 0.32],
                [0.76, 0.78],
                [0.16, 0.78],
            ]),
            Part::Dot([0.16, 0.78]),
            Part::Dot([0.34, 0.24]),
            Part::Dot([0.82, 0.32]),
            Part::Dot([0.76, 0.78]),
        ],
    ),
    (
        NodeKind::MechSliderCrank,
        &[
            Part::Ring([0.24, 0.54, 0.20]),
            Part::Line(&[[0.24, 0.54], [0.37, 0.40], [0.72, 0.54]]),
            Part::Line(&[
                [0.64, 0.45],
                [0.82, 0.45],
                [0.82, 0.63],
                [0.64, 0.63],
                [0.64, 0.45],
            ]),
        ],
    ),
    (
        NodeKind::MechArm2r,
        &[
            Part::Line(&[[0.19, 0.80], [0.39, 0.28], [0.81, 0.49]]),
            Part::Ring([0.19, 0.80, 0.09]),
            Part::Ring([0.39, 0.28, 0.09]),
            Part::Dot([0.81, 0.49]),
        ],
    ),
    (
        NodeKind::MechArm2rInverse,
        &[
            Part::Line(&[[0.19, 0.80], [0.39, 0.28], [0.81, 0.49]]),
            Part::Ring([0.39, 0.28, 0.09]),
            Part::Ring([0.81, 0.49, 0.12]),
        ],
    ),
    (
        NodeKind::MechJacobian2r,
        &[
            Part::Line(&[[0.18, 0.78], [0.18, 0.18], [0.78, 0.18]]),
            Part::Line(&[[0.32, 0.55], [0.71, 0.30], [0.55, 0.30]]),
            Part::Line(&[[0.32, 0.55], [0.65, 0.76], [0.60, 0.59]]),
        ],
    ),
    (
        NodeKind::VectorPlaneAngle,
        &[
            Part::Line(&[[0.12, 0.8], [0.88, 0.8]]),
            Part::Line(&[[0.12, 0.8], [0.7, 0.18]]),
            Part::Line(&[[0.48, 0.8], [0.45, 0.68], [0.38, 0.6], [0.3, 0.55]]),
            Part::Dot([0.12, 0.8]),
        ],
    ),
    (
        NodeKind::PointAngle3,
        &[
            Part::Line(&[[0.12, 0.2], [0.5, 0.82], [0.88, 0.3]]),
            Part::Dot([0.12, 0.2]),
            Part::Dot([0.88, 0.3]),
            Part::Ring([0.5, 0.82, 0.07]),
            Part::Line(&[[0.4, 0.64], [0.5, 0.58], [0.6, 0.62]]),
        ],
    ),
    (
        NodeKind::VectorReflect,
        &[
            Part::Line(&[[0.1, 0.72], [0.9, 0.72]]),
            Part::Line(&[[0.14, 0.12], [0.5, 0.72]]),
            Part::Line(&[[0.5, 0.72], [0.86, 0.12]]),
            Part::Line(&[[0.66, 0.14], [0.86, 0.12], [0.8, 0.32]]),
        ],
    ),
    // The same target plane, seen edge-on. ProjectPlane follows
    // its normal; ProjectAlongPlane accepts a separate direction.
    // Rotate the arrowhead with the ray (3:4 here), leaving a clear gap.
    (
        NodeKind::ProjectPlane,
        &[
            Part::Line(&[[0.07, 0.88], [0.93, 0.88]]),
            Part::Line(&[[0.5, 0.08], [0.5, 0.64]]),
            Part::Line(&[[0.28, 0.48], [0.5, 0.64], [0.72, 0.48]]),
            Part::Dot([0.5, 0.08]),
        ],
    ),
    (
        NodeKind::ProjectAlongPlane,
        &[
            Part::Line(&[[0.07, 0.88], [0.93, 0.88]]),
            Part::Line(&[[0.24, 0.08], [0.66, 0.64]]),
            Part::Line(&[[0.388, 0.644], [0.66, 0.64], [0.74, 0.38]]),
            Part::Dot([0.24, 0.08]),
        ],
    ),
    (
        NodeKind::VectorPlaneProject,
        &[
            Part::Line(&[[0.08, 0.84], [0.92, 0.84]]),
            Part::Line(&[[0.2, 0.84], [0.62, 0.16]]),
            Part::Line(&[[0.44, 0.2], [0.62, 0.16], [0.6, 0.34]]),
            Part::Line(&[[0.62, 0.2], [0.62, 0.84]]),
            Part::Dot([0.62, 0.84]),
        ],
    ),
    (
        NodeKind::PointProjectAlong,
        &[
            Part::Line(&[[0.08, 0.84], [0.92, 0.84]]),
            Part::Dot([0.2, 0.16]),
            Part::Line(&[[0.2, 0.16], [0.7, 0.84]]),
            Part::Ring([0.7, 0.84, 0.07]),
        ],
    ),
    (
        NodeKind::PlaneFromNormal,
        &[
            Part::Line(&[
                [0.1, 0.78],
                [0.34, 0.56],
                [0.9, 0.56],
                [0.66, 0.78],
                [0.1, 0.78],
            ]),
            Part::Line(&[[0.5, 0.67], [0.5, 0.1]]),
            Part::Line(&[[0.4, 0.24], [0.5, 0.1], [0.6, 0.24]]),
            Part::Dot([0.5, 0.67]),
        ],
    ),
    (
        NodeKind::PlaneOffsetNormal,
        &[
            Part::Line(&[[0.1, 0.9], [0.3, 0.74], [0.9, 0.74], [0.7, 0.9], [0.1, 0.9]]),
            Part::Line(&[[0.1, 0.4], [0.3, 0.24], [0.9, 0.24], [0.7, 0.4], [0.1, 0.4]]),
            Part::Line(&[[0.5, 0.82], [0.5, 0.32]]),
            Part::Dot([0.5, 0.82]),
            Part::Dot([0.5, 0.32]),
        ],
    ),
    (
        NodeKind::PlaneFlip,
        &[
            Part::Line(&[[0.1, 0.6], [0.3, 0.44], [0.9, 0.44], [0.7, 0.6], [0.1, 0.6]]),
            Part::Line(&[[0.5, 0.5], [0.5, 0.08]]),
            Part::Line(&[[0.42, 0.2], [0.5, 0.08], [0.58, 0.2]]),
            Part::Line(&[[0.5, 0.55], [0.5, 0.92]]),
            Part::Line(&[[0.42, 0.8], [0.5, 0.92], [0.58, 0.8]]),
        ],
    ),
    (
        NodeKind::PlaneDeconstruct,
        &[
            Part::Line(&[[0.28, 0.72], [0.9, 0.72]]),
            Part::Line(&[[0.28, 0.72], [0.52, 0.44]]),
            Part::Line(&[[0.28, 0.72], [0.28, 0.1]]),
            Part::Line(&[[0.2, 0.22], [0.28, 0.1], [0.36, 0.22]]),
            Part::Dot([0.28, 0.72]),
        ],
    ),
    (
        NodeKind::PlaneFromLinePoint,
        &[
            Part::Line(&[[0.1, 0.72], [0.72, 0.72]]),
            Part::Dot([0.1, 0.72]),
            Part::Dot([0.72, 0.72]),
            Part::Line(&[[0.1, 0.72], [0.46, 0.2], [0.72, 0.72]]),
            Part::Ring([0.46, 0.2, 0.07]),
        ],
    ),
    (
        NodeKind::PlaneSignedDistance,
        &[
            Part::Line(&[[0.08, 0.84], [0.92, 0.84]]),
            Part::Dot([0.5, 0.16]),
            Part::Line(&[[0.5, 0.16], [0.5, 0.84]]),
            Part::Line(&[[0.5, 0.72], [0.62, 0.72], [0.62, 0.84]]),
        ],
    ),
    (
        NodeKind::PointsCollinear,
        &[
            Part::Line(&[[0.08, 0.78], [0.92, 0.22]]),
            Part::Dot([0.22, 0.69]),
            Part::Dot([0.5, 0.5]),
            Part::Dot([0.78, 0.31]),
        ],
    ),
    (
        NodeKind::PlaneFit,
        &[
            Part::Line(&[[0.1, 0.7], [0.32, 0.5], [0.9, 0.5], [0.68, 0.7], [0.1, 0.7]]),
            Part::Dot([0.3, 0.3]),
            Part::Dot([0.6, 0.38]),
            Part::Dot([0.75, 0.2]),
            Part::Dot([0.45, 0.8]),
        ],
    ),
    (
        NodeKind::PointClosestN,
        &[
            Part::Ring([0.5, 0.5, 0.1]),
            Part::Line(&[[0.5, 0.5], [0.28, 0.3]]),
            Part::Line(&[[0.5, 0.5], [0.7, 0.66]]),
            Part::Dot([0.28, 0.3]),
            Part::Dot([0.7, 0.66]),
            Part::Dot([0.9, 0.14]),
            Part::Dot([0.14, 0.88]),
        ],
    ),
    (
        NodeKind::PointGroups,
        &[
            Part::Ring([0.28, 0.5, 0.2]),
            Part::Ring([0.74, 0.5, 0.2]),
            Part::Dot([0.22, 0.44]),
            Part::Dot([0.34, 0.56]),
            Part::Dot([0.7, 0.42]),
            Part::Dot([0.78, 0.58]),
        ],
    ),
    (
        NodeKind::VectorSum,
        &[
            Part::Line(&[[0.1, 0.8], [0.4, 0.4]]),
            Part::Line(&[[0.4, 0.4], [0.8, 0.5]]),
            Part::Line(&[[0.1, 0.8], [0.8, 0.5]]),
            Part::Line(&[[0.66, 0.38], [0.8, 0.5], [0.64, 0.58]]),
            Part::Dot([0.1, 0.8]),
        ],
    ),
    (
        NodeKind::ExactArea,
        &[
            Part::Line(&[
                [0.18, 0.25],
                [0.82, 0.25],
                [0.82, 0.75],
                [0.18, 0.75],
                [0.18, 0.25],
            ]),
            Part::Line(&[[0.18, 0.5], [0.82, 0.5]]),
            Part::Line(&[[0.5, 0.25], [0.5, 0.75]]),
        ],
    ),
    (
        NodeKind::ExactCentroid,
        &[
            Part::Ring([0.5, 0.5, 0.34]),
            Part::Line(&[[0.5, 0.1], [0.5, 0.9]]),
            Part::Line(&[[0.1, 0.5], [0.9, 0.5]]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    (
        NodeKind::RemoteSend,
        &[
            Part::Dot([0.2, 0.5]),
            Part::Line(&[[0.4, 0.34], [0.55, 0.5], [0.4, 0.66]]),
            Part::Line(&[[0.6, 0.18], [0.82, 0.5], [0.6, 0.82]]),
        ],
    ),
    (
        NodeKind::RemoteReceive,
        &[
            Part::Dot([0.8, 0.5]),
            Part::Line(&[[0.6, 0.34], [0.45, 0.5], [0.6, 0.66]]),
            Part::Line(&[[0.4, 0.18], [0.18, 0.5], [0.4, 0.82]]),
        ],
    ),
    (
        NodeKind::ExactHeal,
        &[
            Part::Line(&[[0.12, 0.7], [0.44, 0.7]]),
            Part::Line(&[[0.56, 0.7], [0.88, 0.7]]),
            Part::Line(&[[0.12, 0.3], [0.88, 0.3]]),
            Part::Line(&[[0.44, 0.7], [0.5, 0.5], [0.56, 0.7]]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    (
        NodeKind::ImplicitHollowSphere,
        &[Part::Ring([0.5, 0.5, 0.4]), Part::Ring([0.5, 0.5, 0.26])],
    ),
    (
        NodeKind::ImplicitHollowBox,
        &[
            Part::Line(&[
                [0.12, 0.12],
                [0.88, 0.12],
                [0.88, 0.88],
                [0.12, 0.88],
                [0.12, 0.12],
            ]),
            Part::Line(&[[0.3, 0.3], [0.7, 0.3], [0.7, 0.7], [0.3, 0.7], [0.3, 0.3]]),
        ],
    ),
    (
        NodeKind::ImplicitLatticeType,
        &[
            Part::Line(&[[0.12, 0.12], [0.12, 0.88]]),
            Part::Line(&[[0.88, 0.12], [0.88, 0.88]]),
            Part::Line(&[[0.12, 0.12], [0.88, 0.12]]),
            Part::Line(&[[0.12, 0.88], [0.88, 0.88]]),
            Part::Line(&[[0.12, 0.12], [0.5, 0.5], [0.88, 0.88]]),
            Part::Line(&[[0.88, 0.12], [0.5, 0.5], [0.12, 0.88]]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    (
        NodeKind::IterationHistory,
        &[
            Part::Dot([0.14, 0.7]),
            Part::Dot([0.36, 0.5]),
            Part::Dot([0.58, 0.36]),
            Part::Dot([0.8, 0.24]),
            Part::Line(&[[0.14, 0.7], [0.36, 0.5], [0.58, 0.36], [0.8, 0.24]]),
            Part::Line(&[[0.12, 0.88], [0.88, 0.88]]),
        ],
    ),
    (
        NodeKind::OptEvolution,
        &[
            Part::Dot([0.2, 0.3]),
            Part::Dot([0.5, 0.7]),
            Part::Dot([0.8, 0.35]),
            Part::Dot([0.35, 0.8]),
            Part::Dot([0.65, 0.15]),
            Part::Ring([0.5, 0.5, 0.42]),
        ],
    ),
    (
        NodeKind::ExactTorus,
        &[Part::Ring([0.5, 0.5, 0.4]), Part::Ring([0.5, 0.5, 0.18])],
    ),
    (
        NodeKind::PhysSpringRelax,
        &[
            Part::Line(&[
                [0.1, 0.5],
                [0.28, 0.5],
                [0.36, 0.25],
                [0.5, 0.75],
                [0.64, 0.25],
                [0.72, 0.5],
                [0.9, 0.5],
            ]),
            Part::Dot([0.1, 0.5]),
            Part::Dot([0.9, 0.5]),
        ],
    ),
    (
        NodeKind::PhysHang,
        &[
            Part::Line(&[
                [0.12, 0.2],
                [0.25, 0.55],
                [0.4, 0.75],
                [0.5, 0.78],
                [0.6, 0.75],
                [0.75, 0.55],
                [0.88, 0.2],
            ]),
            Part::Dot([0.12, 0.2]),
            Part::Dot([0.88, 0.2]),
        ],
    ),
    (
        NodeKind::PhysSoapFilm,
        &[
            Part::Ring([0.5, 0.5, 0.38]),
            Part::Line(&[[0.2, 0.62], [0.4, 0.45], [0.6, 0.55], [0.8, 0.38]]),
            Part::Line(&[[0.3, 0.3], [0.45, 0.48], [0.6, 0.62], [0.72, 0.75]]),
        ],
    ),
    (
        NodeKind::PhysDrape,
        &[
            Part::Ring([0.5, 0.62, 0.22]),
            Part::Line(&[
                [0.1, 0.35],
                [0.3, 0.3],
                [0.5, 0.25],
                [0.7, 0.3],
                [0.9, 0.35],
            ]),
            Part::Line(&[[0.15, 0.88], [0.85, 0.88]]),
        ],
    ),
    (
        NodeKind::PhysSphereDrop,
        &[
            Part::Ring([0.3, 0.25, 0.14]),
            Part::Line(&[[0.3, 0.46], [0.45, 0.76], [0.61, 0.51], [0.78, 0.76]]),
            Part::Line(&[[0.12, 0.87], [0.88, 0.87]]),
        ],
    ),
    (
        NodeKind::PhysMinimalSurface,
        &[
            Part::Line(&[[0.12, 0.3], [0.5, 0.5], [0.88, 0.3]]),
            Part::Line(&[[0.12, 0.7], [0.5, 0.5], [0.88, 0.7]]),
            Part::Line(&[[0.12, 0.3], [0.12, 0.7]]),
            Part::Line(&[[0.88, 0.3], [0.88, 0.7]]),
        ],
    ),
    (
        NodeKind::MeshLoop,
        &[
            Part::Line(&[[0.5, 0.1], [0.9, 0.85], [0.1, 0.85], [0.5, 0.1]]),
            Part::Line(&[[0.3, 0.475], [0.7, 0.475], [0.5, 0.85], [0.3, 0.475]]),
        ],
    ),
    (
        NodeKind::ManifoldMeshBoolean,
        &[
            Part::Line(&[
                [0.13, 0.74],
                [0.13, 0.37],
                [0.57, 0.37],
                [0.57, 0.74],
                [0.13, 0.74],
            ]),
            Part::Line(&[
                [0.41, 0.57],
                [0.41, 0.20],
                [0.85, 0.20],
                [0.85, 0.57],
                [0.41, 0.57],
            ]),
        ],
    ),
    (
        NodeKind::MeshSplitFaces,
        &[
            Part::Line(&[[0.5, 0.1], [0.9, 0.85], [0.1, 0.85], [0.5, 0.1]]),
            Part::Line(&[[0.5, 0.1], [0.5, 0.6], [0.9, 0.85]]),
            Part::Line(&[[0.5, 0.6], [0.1, 0.85]]),
        ],
    ),
    (
        NodeKind::MeshTaubin,
        &[
            Part::Line(&[
                [0.1, 0.55],
                [0.2, 0.35],
                [0.3, 0.65],
                [0.4, 0.35],
                [0.5, 0.65],
            ]),
            Part::Line(&[[0.5, 0.65], [0.7, 0.45], [0.9, 0.45]]),
        ],
    ),
    (
        NodeKind::MeshRemesh,
        &[
            Part::Line(&[
                [0.5, 0.1],
                [0.88, 0.3],
                [0.88, 0.7],
                [0.5, 0.9],
                [0.12, 0.7],
                [0.12, 0.3],
                [0.5, 0.1],
            ]),
            Part::Line(&[[0.12, 0.3], [0.5, 0.5], [0.88, 0.3]]),
            Part::Line(&[[0.5, 0.5], [0.5, 0.9]]),
            Part::Line(&[[0.12, 0.7], [0.5, 0.5], [0.88, 0.7]]),
        ],
    ),
    (
        NodeKind::MeshFillHoles,
        &[
            Part::Line(&[
                [0.12, 0.12],
                [0.88, 0.12],
                [0.88, 0.88],
                [0.12, 0.88],
                [0.12, 0.12],
            ]),
            Part::Line(&[[0.12, 0.12], [0.88, 0.88]]),
            Part::Line(&[[0.88, 0.12], [0.12, 0.88]]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    (
        NodeKind::MeshThicken,
        &[
            Part::Line(&[[0.1, 0.45], [0.35, 0.2], [0.65, 0.2], [0.9, 0.45]]),
            Part::Line(&[[0.1, 0.8], [0.35, 0.55], [0.65, 0.55], [0.9, 0.8]]),
            Part::Line(&[[0.1, 0.45], [0.1, 0.8]]),
            Part::Line(&[[0.9, 0.45], [0.9, 0.8]]),
        ],
    ),
    (
        NodeKind::BioSpaceColonization,
        &[
            Part::Line(&[[0.5, 0.9], [0.5, 0.6], [0.32, 0.42], [0.16, 0.2]]),
            Part::Line(&[[0.5, 0.6], [0.72, 0.38], [0.82, 0.16]]),
            Part::Line(&[[0.32, 0.42], [0.35, 0.16]]),
            Part::Line(&[[0.72, 0.38], [0.92, 0.32]]),
        ],
    ),
    (
        NodeKind::BioCoiledShell,
        &[
            Part::Line(&[
                [0.87, 0.67],
                [0.83, 0.29],
                [0.58, 0.13],
                [0.28, 0.18],
                [0.13, 0.42],
                [0.22, 0.66],
                [0.46, 0.73],
                [0.66, 0.58],
                [0.63, 0.38],
                [0.46, 0.32],
                [0.35, 0.43],
                [0.43, 0.53],
            ]),
            Part::Line(&[[0.87, 0.67], [0.69, 0.87], [0.46, 0.73]]),
        ],
    ),
    (
        NodeKind::MeshOffset,
        &[
            Part::Line(&[[0.1, 0.8], [0.35, 0.5], [0.65, 0.5], [0.9, 0.8]]),
            Part::Line(&[[0.1, 0.5], [0.35, 0.2], [0.65, 0.2], [0.9, 0.5]]),
            Part::Line(&[[0.5, 0.45], [0.5, 0.25]]),
            Part::Line(&[[0.42, 0.33], [0.5, 0.25], [0.58, 0.33]]),
        ],
    ),
    (
        NodeKind::Number,
        &[
            Part::Line(&[[0.1, 0.5], [0.9, 0.5]]),
            Part::Dot([0.62, 0.5]),
        ],
    ),
    (
        NodeKind::Add,
        &[
            Part::Line(&[[0.5, 0.15], [0.5, 0.85]]),
            Part::Line(&[[0.15, 0.5], [0.85, 0.5]]),
        ],
    ),
    (
        NodeKind::Multiply,
        &[
            Part::Line(&[[0.2, 0.2], [0.8, 0.8]]),
            Part::Line(&[[0.8, 0.2], [0.2, 0.8]]),
        ],
    ),
    (
        NodeKind::Divide,
        &[
            Part::Line(&[[0.15, 0.5], [0.85, 0.5]]),
            Part::Dot([0.5, 0.25]),
            Part::Dot([0.5, 0.75]),
        ],
    ),
    (
        NodeKind::Subtract,
        &[Part::Line(&[[0.15, 0.5], [0.85, 0.5]])],
    ),
    (
        NodeKind::Power,
        &[Part::Line(&[[0.15, 0.85], [0.5, 0.75], [0.85, 0.2]])],
    ),
    (
        NodeKind::Abs,
        &[
            Part::Line(&[[0.3, 0.12], [0.3, 0.88]]),
            Part::Line(&[[0.7, 0.12], [0.7, 0.88]]),
        ],
    ),
    (
        NodeKind::Min,
        &[
            Part::Line(&[[0.15, 0.2], [0.5, 0.5], [0.85, 0.2]]),
            Part::Line(&[[0.15, 0.85], [0.85, 0.85]]),
        ],
    ),
    (
        NodeKind::Max,
        &[
            Part::Line(&[[0.15, 0.8], [0.5, 0.5], [0.85, 0.8]]),
            Part::Line(&[[0.15, 0.15], [0.85, 0.15]]),
        ],
    ),
    (
        NodeKind::Modulo,
        &[Part::Line(&[
            [0.1, 0.7],
            [0.3, 0.3],
            [0.3, 0.7],
            [0.5, 0.3],
            [0.5, 0.7],
            [0.7, 0.3],
            [0.7, 0.7],
            [0.9, 0.3],
        ])],
    ),
    (
        NodeKind::Sine,
        &[Part::Line(&[
            [0.08, 0.5],
            [0.25, 0.15],
            [0.42, 0.5],
            [0.58, 0.85],
            [0.75, 0.5],
            [0.92, 0.15],
        ])],
    ),
    (
        NodeKind::Series,
        &[
            Part::Line(&[[0.2, 0.85], [0.2, 0.65]]),
            Part::Line(&[[0.4, 0.85], [0.4, 0.5]]),
            Part::Line(&[[0.6, 0.85], [0.6, 0.35]]),
            Part::Line(&[[0.8, 0.85], [0.8, 0.2]]),
        ],
    ),
    (
        NodeKind::Range,
        &[
            Part::Line(&[[0.12, 0.5], [0.88, 0.5]]),
            Part::Line(&[[0.12, 0.3], [0.12, 0.7]]),
            Part::Line(&[[0.88, 0.3], [0.88, 0.7]]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    (
        NodeKind::Point,
        &[Part::Dot([0.5, 0.5]), Part::Ring([0.5, 0.5, 0.25])],
    ),
    (
        NodeKind::Circle,
        &[Part::Ring([0.5, 0.5, 0.36]), Part::Dot([0.5, 0.5])],
    ),
    (
        NodeKind::Polygon,
        &[Part::Line(&[
            [0.5, 0.1],
            [0.85, 0.3],
            [0.85, 0.7],
            [0.5, 0.9],
            [0.15, 0.7],
            [0.15, 0.3],
            [0.5, 0.1],
        ])],
    ),
    (
        NodeKind::Star,
        &[Part::Line(&[
            [0.5, 0.1],
            [0.606, 0.374],
            [0.9, 0.39],
            [0.671, 0.576],
            [0.747, 0.86],
            [0.5, 0.7],
            [0.253, 0.86],
            [0.329, 0.576],
            [0.1, 0.39],
            [0.394, 0.374],
            [0.5, 0.1],
        ])],
    ),
    (
        NodeKind::Rectangle,
        &[Part::Line(&[
            [0.2, 0.25],
            [0.8, 0.25],
            [0.8, 0.75],
            [0.2, 0.75],
            [0.2, 0.25],
        ])],
    ),
    (
        NodeKind::Helix,
        &[Part::Line(&[
            [0.2, 0.1],
            [0.8, 0.25],
            [0.2, 0.45],
            [0.8, 0.65],
            [0.2, 0.85],
        ])],
    ),
    (
        NodeKind::Extrude,
        &[
            Part::Line(&[[0.5, 0.08], [0.5, 0.5]]),
            Part::Line(&[[0.35, 0.23], [0.5, 0.08], [0.65, 0.23]]),
            Part::Line(&[
                [0.5, 0.45],
                [0.82, 0.62],
                [0.5, 0.8],
                [0.18, 0.62],
                [0.5, 0.45],
            ]),
        ],
    ),
    (
        NodeKind::Loft,
        &[Part::Line(&[
            [0.3, 0.15],
            [0.7, 0.15],
            [0.9, 0.85],
            [0.1, 0.85],
            [0.3, 0.15],
        ])],
    ),
    (
        NodeKind::Revolve,
        &[
            Part::Line(&[[0.5, 0.08], [0.5, 0.92]]),
            Part::Line(&[[0.3, 0.2], [0.7, 0.35], [0.7, 0.65], [0.3, 0.8]]),
        ],
    ),
    (
        NodeKind::Vase,
        &[Part::Line(&[
            [0.35, 0.1],
            [0.65, 0.1],
            [0.6, 0.35],
            [0.8, 0.55],
            [0.75, 0.88],
            [0.25, 0.88],
            [0.2, 0.55],
            [0.4, 0.35],
            [0.35, 0.1],
        ])],
    ),
    (
        NodeKind::Sphere,
        &[
            Part::Ring([0.5, 0.5, 0.36]),
            Part::Line(&[[0.14, 0.5], [0.5, 0.6], [0.86, 0.5]]),
        ],
    ),
    (NodeKind::Box, BOX),
    (
        NodeKind::GenesisScopes,
        &[
            Part::Line(&[[0.1, 0.1], [0.9, 0.1], [0.9, 0.9], [0.1, 0.9], [0.1, 0.1]]),
            Part::Line(&[[0.45, 0.1], [0.45, 0.9]]),
            Part::Line(&[[0.45, 0.58], [0.9, 0.58]]),
            Part::Line(&[[0.1, 0.38], [0.45, 0.38]]),
        ],
    ),
    (
        NodeKind::GenesisScopeIds,
        &[
            Part::Line(&[[0.5, 0.15], [0.25, 0.48], [0.12, 0.82]]),
            Part::Line(&[[0.25, 0.48], [0.38, 0.82]]),
            Part::Line(&[[0.5, 0.15], [0.75, 0.48], [0.62, 0.82]]),
            Part::Line(&[[0.75, 0.48], [0.88, 0.82]]),
            Part::Dot([0.5, 0.15]),
        ],
    ),
    (NodeKind::GenesisRelief, BOX),
    (
        NodeKind::Cylinder,
        &[
            Part::Line(&[
                [0.2, 0.25],
                [0.2, 0.75],
                [0.5, 0.9],
                [0.8, 0.75],
                [0.8, 0.25],
            ]),
            Part::Line(&[
                [0.2, 0.25],
                [0.5, 0.4],
                [0.8, 0.25],
                [0.5, 0.1],
                [0.2, 0.25],
            ]),
        ],
    ),
    (
        NodeKind::Cone,
        &[
            Part::Line(&[[0.5, 0.1], [0.82, 0.85], [0.18, 0.85], [0.5, 0.1]]),
            Part::Line(&[[0.18, 0.85], [0.5, 0.97], [0.82, 0.85]]),
        ],
    ),
    (
        NodeKind::Torus,
        &[Part::Ring([0.5, 0.5, 0.4]), Part::Ring([0.5, 0.5, 0.18])],
    ),
    (
        NodeKind::Plane,
        &[Part::Line(&[
            [0.12, 0.3],
            [0.8, 0.2],
            [0.88, 0.7],
            [0.2, 0.8],
            [0.12, 0.3],
        ])],
    ),
    (NodeKind::Move, MOVE),
    (
        NodeKind::Rotate,
        &[
            Part::Ring([0.5, 0.5, 0.34]),
            Part::Line(&[[0.76, 0.22], [0.86, 0.42], [0.66, 0.44]]),
        ],
    ),
    (
        NodeKind::Scale,
        &[
            Part::Line(&[[0.18, 0.82], [0.82, 0.18]]),
            Part::Line(&[[0.5, 0.18], [0.82, 0.18], [0.82, 0.5]]),
        ],
    ),
    (
        NodeKind::ScaleXyz,
        &[
            Part::Line(&[
                [0.15, 0.25],
                [0.85, 0.25],
                [0.85, 0.75],
                [0.15, 0.75],
                [0.15, 0.25],
            ]),
            Part::Line(&[[0.15, 0.9], [0.85, 0.9]]),
            Part::Line(&[[0.92, 0.25], [0.92, 0.75]]),
        ],
    ),
    (
        NodeKind::Mirror,
        &[
            Part::Line(&[[0.5, 0.08], [0.5, 0.92]]),
            Part::Line(&[[0.12, 0.25], [0.4, 0.5], [0.12, 0.75], [0.12, 0.25]]),
            Part::Line(&[[0.88, 0.25], [0.6, 0.5], [0.88, 0.75], [0.88, 0.25]]),
        ],
    ),
    (
        NodeKind::Twist,
        &[
            Part::Line(&[[0.2, 0.1], [0.8, 0.35], [0.2, 0.6], [0.8, 0.85]]),
            Part::Line(&[[0.8, 0.1], [0.2, 0.35], [0.8, 0.6], [0.2, 0.85]]),
        ],
    ),
    (
        NodeKind::Wave,
        &[
            Part::Line(&[[0.1, 0.3], [0.3, 0.2], [0.5, 0.3], [0.7, 0.4], [0.9, 0.3]]),
            Part::Line(&[[0.1, 0.7], [0.3, 0.6], [0.5, 0.7], [0.7, 0.8], [0.9, 0.7]]),
        ],
    ),
    (
        NodeKind::LinearArray,
        &[
            Part::Dot([0.15, 0.5]),
            Part::Dot([0.5, 0.5]),
            Part::Dot([0.85, 0.5]),
        ],
    ),
    (
        NodeKind::RadialArray,
        &[
            Part::Dot([0.5, 0.14]),
            Part::Dot([0.81, 0.32]),
            Part::Dot([0.81, 0.68]),
            Part::Dot([0.5, 0.86]),
            Part::Dot([0.19, 0.68]),
            Part::Dot([0.19, 0.32]),
        ],
    ),
    (
        NodeKind::Merge,
        &[
            Part::Line(&[[0.15, 0.15], [0.5, 0.5], [0.15, 0.85]]),
            Part::Line(&[[0.5, 0.5], [0.9, 0.5]]),
        ],
    ),
    (
        NodeKind::Flatten,
        &[
            Part::Line(&[[0.15, 0.25], [0.85, 0.25]]),
            Part::Line(&[[0.15, 0.5], [0.85, 0.5]]),
            Part::Line(&[[0.15, 0.75], [0.85, 0.75]]),
        ],
    ),
    (
        NodeKind::Graft,
        &[
            Part::Line(&[[0.5, 0.15], [0.5, 0.45]]),
            Part::Line(&[[0.5, 0.45], [0.2, 0.8]]),
            Part::Line(&[[0.5, 0.45], [0.8, 0.8]]),
        ],
    ),
    (NodeKind::Output, EXPORT),
    (
        NodeKind::Script,
        &[
            Part::Line(&[[0.35, 0.2], [0.2, 0.5], [0.35, 0.8]]),
            Part::Line(&[[0.65, 0.2], [0.8, 0.5], [0.65, 0.8]]),
        ],
    ),
    (
        NodeKind::ListItem,
        &[
            Part::Line(&[[0.3, 0.25], [0.85, 0.25]]),
            Part::Line(&[[0.3, 0.5], [0.85, 0.5]]),
            Part::Line(&[[0.3, 0.75], [0.85, 0.75]]),
            Part::Dot([0.15, 0.5]),
        ],
    ),
    (
        NodeKind::ListLength,
        &[
            Part::Line(&[[0.3, 0.25], [0.85, 0.25]]),
            Part::Line(&[[0.3, 0.5], [0.85, 0.5]]),
            Part::Line(&[[0.3, 0.75], [0.85, 0.75]]),
            Part::Line(&[[0.12, 0.2], [0.12, 0.8]]),
        ],
    ),
    (
        NodeKind::ReverseList,
        &[
            Part::Line(&[[0.15, 0.35], [0.85, 0.35]]),
            Part::Line(&[[0.7, 0.2], [0.85, 0.35], [0.7, 0.5]]),
            Part::Line(&[[0.85, 0.65], [0.15, 0.65]]),
            Part::Line(&[[0.3, 0.8], [0.15, 0.65], [0.3, 0.5]]),
        ],
    ),
    (
        NodeKind::SortList,
        &[
            Part::Line(&[[0.15, 0.25], [0.35, 0.25]]),
            Part::Line(&[[0.15, 0.5], [0.55, 0.5]]),
            Part::Line(&[[0.15, 0.75], [0.8, 0.75]]),
        ],
    ),
    (
        NodeKind::CullPattern,
        &[
            Part::Dot([0.15, 0.5]),
            Part::Dot([0.85, 0.5]),
            Part::Line(&[[0.42, 0.4], [0.58, 0.6]]),
            Part::Line(&[[0.58, 0.4], [0.42, 0.6]]),
        ],
    ),
    (
        NodeKind::ShiftList,
        &[
            Part::Dot([0.2, 0.5]),
            Part::Dot([0.45, 0.5]),
            Part::Line(&[[0.6, 0.5], [0.9, 0.5]]),
            Part::Line(&[[0.8, 0.4], [0.9, 0.5], [0.8, 0.6]]),
        ],
    ),
    (
        NodeKind::ConcatList,
        &[
            Part::Line(&[[0.1, 0.35], [0.45, 0.35]]),
            Part::Line(&[[0.1, 0.65], [0.45, 0.65]]),
            Part::Line(&[[0.55, 0.5], [0.9, 0.5]]),
        ],
    ),
    (
        NodeKind::SubList,
        &[
            Part::Line(&[[0.15, 0.25], [0.85, 0.25]]),
            Part::Line(&[[0.15, 0.5], [0.85, 0.5]]),
            Part::Line(&[[0.15, 0.75], [0.85, 0.75]]),
            Part::Line(&[[0.35, 0.12], [0.35, 0.88]]),
            Part::Line(&[[0.7, 0.12], [0.7, 0.88]]),
        ],
    ),
    (
        NodeKind::Bounds,
        &[
            Part::Line(&[
                [0.2, 0.25],
                [0.8, 0.25],
                [0.8, 0.75],
                [0.2, 0.75],
                [0.2, 0.25],
            ]),
            Part::Dot([0.2, 0.25]),
            Part::Dot([0.8, 0.75]),
        ],
    ),
    (
        NodeKind::Remap,
        &[
            Part::Line(&[[0.15, 0.15], [0.15, 0.85], [0.85, 0.85]]),
            Part::Line(&[[0.2, 0.75], [0.5, 0.7], [0.85, 0.2]]),
        ],
    ),
    // Sigma: the math sign for an expression.
    (
        NodeKind::Expression,
        &[Part::Line(&[
            [0.8, 0.15],
            [0.2, 0.15],
            [0.55, 0.5],
            [0.2, 0.85],
            [0.8, 0.85],
        ])],
    ),
    (
        NodeKind::Random,
        &[
            Part::Line(&[
                [0.15, 0.15],
                [0.85, 0.15],
                [0.85, 0.85],
                [0.15, 0.85],
                [0.15, 0.15],
            ]),
            Part::Dot([0.35, 0.35]),
            Part::Dot([0.5, 0.5]),
            Part::Dot([0.65, 0.65]),
        ],
    ),
    (
        NodeKind::Populate,
        &[
            Part::Dot([0.2, 0.75]),
            Part::Dot([0.4, 0.55]),
            Part::Dot([0.6, 0.4]),
            Part::Dot([0.8, 0.25]),
        ],
    ),
    (
        NodeKind::Noise,
        &[
            Part::Dot([0.15, 0.2]),
            Part::Dot([0.35, 0.4]),
            Part::Dot([0.6, 0.25]),
            Part::Dot([0.8, 0.5]),
            Part::Dot([0.25, 0.7]),
            Part::Dot([0.55, 0.8]),
            Part::Dot([0.85, 0.85]),
        ],
    ),
    (
        NodeKind::NoiseDeform,
        &[Part::Line(&[
            [0.1, 0.5],
            [0.2, 0.3],
            [0.3, 0.55],
            [0.42, 0.25],
            [0.55, 0.6],
            [0.68, 0.3],
            [0.8, 0.6],
            [0.9, 0.45],
        ])],
    ),
    (
        NodeKind::GraphProfile,
        &[
            Part::Line(&[[0.15, 0.1], [0.15, 0.85], [0.9, 0.85]]),
            Part::Line(&[[0.2, 0.75], [0.45, 0.3], [0.75, 0.55], [0.85, 0.2]]),
        ],
    ),
    (
        NodeKind::Shell,
        &[
            Part::Line(&[
                [0.12, 0.12],
                [0.88, 0.12],
                [0.88, 0.88],
                [0.12, 0.88],
                [0.12, 0.12],
            ]),
            Part::Line(&[[0.3, 0.3], [0.7, 0.3], [0.7, 0.7], [0.3, 0.7], [0.3, 0.3]]),
        ],
    ),
    (
        NodeKind::OverhangCheck,
        &[Part::Line(&[[0.15, 0.85], [0.85, 0.85], [0.85, 0.35]])],
    ),
    (
        NodeKind::Distance,
        &[
            Part::Line(&[[0.18, 0.5], [0.82, 0.5]]),
            Part::Line(&[[0.18, 0.35], [0.18, 0.65]]),
            Part::Line(&[[0.82, 0.35], [0.82, 0.65]]),
        ],
    ),
    (
        NodeKind::PointComponent,
        &[
            Part::Dot([0.5, 0.5]),
            Part::Line(&[[0.15, 0.15], [0.15, 0.85], [0.85, 0.85]]),
        ],
    ),
    (
        NodeKind::GcodeColorChange,
        &[
            Part::Line(&[[0.12, 0.88], [0.88, 0.88]]),
            Part::Line(&[[0.12, 0.7], [0.88, 0.7]]),
            Part::Ring([0.5, 0.34, 0.16]),
            Part::Dot([0.5, 0.34]),
        ],
    ),
    (
        NodeKind::GcodeBridge,
        &[
            Part::Line(&[[0.1, 0.35], [0.9, 0.35]]),
            Part::Line(&[[0.2, 0.35], [0.2, 0.8]]),
            Part::Line(&[[0.8, 0.35], [0.8, 0.8]]),
            Part::Line(&[[0.12, 0.8], [0.28, 0.8]]),
            Part::Line(&[[0.72, 0.8], [0.88, 0.8]]),
        ],
    ),
    (
        NodeKind::GcodeColorGradient,
        &[
            Part::Line(&[[0.12, 0.85], [0.88, 0.85]]),
            Part::Line(&[[0.12, 0.65], [0.66, 0.65]]),
            Part::Line(&[[0.12, 0.45], [0.44, 0.45]]),
            Part::Line(&[[0.12, 0.25], [0.22, 0.25]]),
        ],
    ),
    (
        NodeKind::MeshBedFit,
        &[
            Part::Line(&[[0.1, 0.8], [0.9, 0.8]]),
            Part::Line(&[[0.25, 0.8], [0.25, 0.3], [0.75, 0.3], [0.75, 0.8]]),
            Part::Line(&[[0.5, 0.12], [0.5, 0.3]]),
        ],
    ),
    (
        NodeKind::Reroute,
        &[
            Part::Line(&[[0.08, 0.5], [0.32, 0.5]]),
            Part::Ring([0.5, 0.5, 0.18]),
            Part::Dot([0.5, 0.5]),
            Part::Line(&[[0.68, 0.5], [0.92, 0.5]]),
        ],
    ),
    (NodeKind::ImportMesh, IMPORT),
    (NodeKind::Exact3dmImport, IMPORT),
    (
        NodeKind::ExactStepImport,
        &[
            STEP_BODY,
            STEP_SEAM,
            STEP_SHAFT,
            Part::Line(&[[0.28, 0.24], [0.50, 0.46], [0.72, 0.24]]),
        ],
    ),
    (
        NodeKind::ExactStepExport,
        &[
            STEP_BODY,
            STEP_SEAM,
            STEP_SHAFT,
            Part::Line(&[[0.28, 0.26], [0.50, 0.04], [0.72, 0.26]]),
        ],
    ),
    (
        NodeKind::Catenoid,
        &[
            Part::Line(&[
                [0.15, 0.12],
                [0.37, 0.35],
                [0.4, 0.5],
                [0.37, 0.65],
                [0.15, 0.88],
            ]),
            Part::Line(&[
                [0.85, 0.12],
                [0.63, 0.35],
                [0.6, 0.5],
                [0.63, 0.65],
                [0.85, 0.88],
            ]),
            Part::Line(&[[0.15, 0.12], [0.5, 0.23], [0.85, 0.12]]),
            Part::Line(&[[0.15, 0.88], [0.5, 0.77], [0.85, 0.88]]),
        ],
    ),
    (
        NodeKind::Helicoid,
        &[
            Part::Line(&[[0.5, 0.08], [0.5, 0.92]]),
            Part::Line(&[
                [0.15, 0.2],
                [0.85, 0.35],
                [0.15, 0.55],
                [0.85, 0.75],
                [0.5, 0.9],
            ]),
            Part::Line(&[[0.85, 0.14], [0.15, 0.33], [0.85, 0.53], [0.15, 0.73]]),
        ],
    ),
    (
        NodeKind::EnneperSurface,
        &[
            Part::Line(&[
                [0.1, 0.22],
                [0.3, 0.75],
                [0.5, 0.5],
                [0.7, 0.25],
                [0.9, 0.78],
            ]),
            Part::Line(&[
                [0.1, 0.78],
                [0.3, 0.25],
                [0.5, 0.5],
                [0.7, 0.75],
                [0.9, 0.22],
            ]),
        ],
    ),
    (
        NodeKind::MobiusStrip,
        &[
            Part::Line(&[
                [0.1, 0.5],
                [0.25, 0.2],
                [0.5, 0.35],
                [0.75, 0.8],
                [0.9, 0.5],
                [0.75, 0.2],
                [0.5, 0.65],
                [0.25, 0.8],
                [0.1, 0.5],
            ]),
            Part::Line(&[[0.25, 0.2], [0.25, 0.8]]),
            Part::Line(&[[0.75, 0.2], [0.75, 0.8]]),
        ],
    ),
    (
        NodeKind::KleinBottle,
        &[
            Part::Line(&[
                [0.25, 0.45],
                [0.15, 0.65],
                [0.25, 0.85],
                [0.7, 0.85],
                [0.85, 0.6],
                [0.65, 0.35],
                [0.65, 0.15],
                [0.45, 0.15],
                [0.4, 0.35],
                [0.6, 0.6],
                [0.5, 0.75],
            ]),
            Part::Line(&[[0.25, 0.45], [0.4, 0.35], [0.65, 0.35]]),
        ],
    ),
    (
        NodeKind::DiniSurface,
        &[
            Part::Line(&[
                [0.18, 0.15],
                [0.85, 0.3],
                [0.75, 0.48],
                [0.25, 0.58],
                [0.2, 0.78],
                [0.7, 0.9],
            ]),
            Part::Line(&[
                [0.18, 0.15],
                [0.12, 0.35],
                [0.25, 0.58],
                [0.55, 0.7],
                [0.7, 0.9],
            ]),
            Part::Line(&[[0.85, 0.3], [0.5, 0.45], [0.25, 0.58]]),
        ],
    ),
    (
        NodeKind::MatterRotatingSquares,
        &[
            Part::Line(&[
                [0.08, 0.35],
                [0.35, 0.08],
                [0.62, 0.35],
                [0.35, 0.62],
                [0.08, 0.35],
            ]),
            Part::Line(&[
                [0.38, 0.65],
                [0.65, 0.38],
                [0.92, 0.65],
                [0.65, 0.92],
                [0.38, 0.65],
            ]),
        ],
    ),
    (
        NodeKind::OrigamiMiura,
        &[Part::Line(&[
            [0.1, 0.6],
            [0.3, 0.25],
            [0.5, 0.6],
            [0.7, 0.25],
            [0.9, 0.6],
        ])],
    ),
    (
        NodeKind::OrigamiMiuraCreases,
        &[
            Part::Line(&[[0.1, 0.2], [0.8, 0.2], [0.9, 0.8], [0.2, 0.8], [0.1, 0.2]]),
            Part::Line(&[[0.15, 0.5], [0.85, 0.5]]),
            Part::Line(&[[0.45, 0.2], [0.55, 0.8]]),
        ],
    ),
    (
        NodeKind::MathIntDivide,
        &[
            Part::Line(&[[0.08, 0.5], [0.52, 0.5]]),
            Part::Dot([0.3, 0.3]),
            Part::Dot([0.3, 0.7]),
            Part::Line(&[[0.72, 0.2], [0.72, 0.82], [0.92, 0.82]]),
        ],
    ),
    (
        NodeKind::MathSimilar,
        &[
            Part::Line(&[
                [0.12, 0.34],
                [0.3, 0.22],
                [0.5, 0.34],
                [0.7, 0.22],
                [0.88, 0.34],
            ]),
            Part::Line(&[
                [0.12, 0.74],
                [0.3, 0.62],
                [0.5, 0.74],
                [0.7, 0.62],
                [0.88, 0.74],
            ]),
        ],
    ),
    (
        NodeKind::MathPi,
        &[
            Part::Line(&[[0.15, 0.28], [0.85, 0.28]]),
            Part::Line(&[[0.35, 0.28], [0.33, 0.8]]),
            Part::Line(&[[0.65, 0.28], [0.68, 0.78], [0.8, 0.8]]),
        ],
    ),
    (
        NodeKind::SetFibonacci,
        &[Part::Line(&[
            [0.5, 0.5],
            [0.5, 0.38],
            [0.62, 0.38],
            [0.62, 0.62],
            [0.38, 0.62],
            [0.38, 0.26],
            [0.74, 0.26],
            [0.74, 0.74],
            [0.26, 0.74],
            [0.26, 0.14],
            [0.86, 0.14],
        ])],
    ),
    (
        NodeKind::SetSortByKeys,
        &[
            Part::Line(&[[0.2, 0.85], [0.2, 0.6]]),
            Part::Line(&[[0.4, 0.85], [0.4, 0.45]]),
            Part::Line(&[[0.6, 0.85], [0.6, 0.3]]),
            Part::Line(&[[0.8, 0.85], [0.8, 0.15]]),
            Part::Dot([0.2, 0.35]),
        ],
    ),
    (
        NodeKind::SetSplitHead,
        &[
            Part::Dot([0.12, 0.5]),
            Part::Dot([0.28, 0.5]),
            Part::Dot([0.44, 0.5]),
            Part::Line(&[[0.58, 0.2], [0.58, 0.8]]),
            Part::Ring([0.72, 0.5, 0.06]),
            Part::Ring([0.88, 0.5, 0.06]),
        ],
    ),
    (
        NodeKind::SetSplitTail,
        &[
            Part::Ring([0.12, 0.5, 0.06]),
            Part::Ring([0.28, 0.5, 0.06]),
            Part::Line(&[[0.42, 0.2], [0.42, 0.8]]),
            Part::Dot([0.56, 0.5]),
            Part::Dot([0.72, 0.5]),
            Part::Dot([0.88, 0.5]),
        ],
    ),
    (
        NodeKind::SetStack,
        &[
            Part::Line(&[[0.2, 0.2], [0.8, 0.2], [0.8, 0.4], [0.2, 0.4], [0.2, 0.2]]),
            Part::Line(&[[0.2, 0.4], [0.2, 0.6], [0.8, 0.6], [0.8, 0.4]]),
            Part::Line(&[[0.2, 0.6], [0.2, 0.8], [0.8, 0.8], [0.8, 0.6]]),
        ],
    ),
    (
        NodeKind::SetSymmetricDifference,
        &[
            Part::Ring([0.36, 0.5, 0.26]),
            Part::Ring([0.64, 0.5, 0.26]),
            Part::Dot([0.2, 0.5]),
            Part::Dot([0.8, 0.5]),
        ],
    ),
    (
        NodeKind::SetIsSubset,
        &[
            Part::Ring([0.5, 0.5, 0.4]),
            Part::Ring([0.5, 0.5, 0.16]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    (
        NodeKind::PointMidpoint,
        &[
            Part::Line(&[[0.12, 0.7], [0.88, 0.3]]),
            Part::Dot([0.12, 0.7]),
            Part::Dot([0.88, 0.3]),
            Part::Ring([0.5, 0.5, 0.11]),
        ],
    ),
    (
        NodeKind::PointCentroid,
        &[
            Part::Line(&[[0.5, 0.12], [0.88, 0.82], [0.12, 0.82], [0.5, 0.12]]),
            Part::Ring([0.5, 0.58, 0.09]),
            Part::Dot([0.5, 0.58]),
        ],
    ),
    (
        NodeKind::PointSort,
        &[
            Part::Dot([0.15, 0.75]),
            Part::Dot([0.38, 0.58]),
            Part::Dot([0.62, 0.4]),
            Part::Dot([0.85, 0.2]),
            Part::Line(&[[0.1, 0.9], [0.9, 0.9]]),
            Part::Line(&[[0.78, 0.8], [0.9, 0.9], [0.78, 0.95]]),
        ],
    ),
    (
        NodeKind::PointCullDuplicates,
        &[
            Part::Dot([0.2, 0.5]),
            Part::Dot([0.45, 0.5]),
            Part::Ring([0.75, 0.5, 0.12]),
            Part::Line(&[[0.62, 0.35], [0.88, 0.65]]),
        ],
    ),
    (
        NodeKind::CurveSimplify,
        &[
            Part::Line(&[
                [0.1, 0.3],
                [0.25, 0.15],
                [0.4, 0.35],
                [0.55, 0.15],
                [0.7, 0.3],
                [0.9, 0.2],
            ]),
            Part::Line(&[[0.1, 0.8], [0.5, 0.6], [0.9, 0.8]]),
        ],
    ),
    (
        NodeKind::CurveJoin,
        &[
            Part::Line(&[[0.1, 0.7], [0.3, 0.4], [0.5, 0.5]]),
            Part::Line(&[[0.5, 0.5], [0.7, 0.3], [0.9, 0.55]]),
            Part::Ring([0.5, 0.5, 0.1]),
        ],
    ),
    (
        NodeKind::CurveClose,
        &[
            Part::Line(&[[0.8, 0.8], [0.8, 0.2], [0.2, 0.2], [0.2, 0.8]]),
            Part::Line(&[[0.2, 0.8], [0.8, 0.8]]),
            Part::Line(&[[0.4, 0.7], [0.3, 0.8], [0.4, 0.9]]),
        ],
    ),
    (
        NodeKind::MoveAway,
        &[
            Part::Dot([0.15, 0.8]),
            Part::Line(&[[0.25, 0.7], [0.8, 0.2]]),
            Part::Line(&[[0.55, 0.2], [0.8, 0.2], [0.8, 0.45]]),
        ],
    ),
    (
        NodeKind::CenterToOrigin,
        &[
            Part::Line(&[[0.1, 0.5], [0.9, 0.5]]),
            Part::Line(&[[0.5, 0.1], [0.5, 0.9]]),
            Part::Line(&[
                [0.32, 0.32],
                [0.68, 0.32],
                [0.68, 0.68],
                [0.32, 0.68],
                [0.32, 0.32],
            ]),
        ],
    ),
    (
        NodeKind::MeshFaceAreas,
        &[
            Part::Line(&[[0.5, 0.15], [0.88, 0.82], [0.12, 0.82], [0.5, 0.15]]),
            Part::Line(&[[0.4, 0.55], [0.6, 0.55]]),
            Part::Line(&[[0.3, 0.7], [0.7, 0.7]]),
        ],
    ),
    (
        NodeKind::MeshFaceCenters,
        &[
            Part::Line(&[
                [0.12, 0.12],
                [0.88, 0.12],
                [0.88, 0.88],
                [0.12, 0.88],
                [0.12, 0.12],
            ]),
            Part::Line(&[[0.12, 0.88], [0.88, 0.12]]),
            Part::Dot([0.37, 0.37]),
            Part::Dot([0.63, 0.63]),
        ],
    ),
    (
        NodeKind::MeshSplitParts,
        &[
            Part::Line(&[[0.1, 0.3], [0.4, 0.3], [0.25, 0.7], [0.1, 0.3]]),
            Part::Line(&[[0.6, 0.3], [0.9, 0.3], [0.9, 0.7], [0.6, 0.7], [0.6, 0.3]]),
            Part::Line(&[[0.5, 0.1], [0.5, 0.9]]),
        ],
    ),
    (
        NodeKind::DisplayArrow,
        &[
            Part::Dot([0.12, 0.5]),
            Part::Line(&[[0.12, 0.5], [0.88, 0.5]]),
            Part::Line(&[[0.68, 0.3], [0.88, 0.5], [0.68, 0.7]]),
        ],
    ),
    (
        NodeKind::DisplayBoundingBox,
        &[
            Part::Line(&[
                [0.15, 0.4],
                [0.65, 0.4],
                [0.65, 0.9],
                [0.15, 0.9],
                [0.15, 0.4],
            ]),
            Part::Line(&[[0.35, 0.15], [0.85, 0.15], [0.85, 0.65]]),
            Part::Line(&[[0.15, 0.4], [0.35, 0.15]]),
            Part::Line(&[[0.65, 0.4], [0.85, 0.15]]),
            Part::Line(&[[0.65, 0.9], [0.85, 0.65]]),
        ],
    ),
    (
        NodeKind::DisplayAxes,
        &[
            Part::Line(&[[0.5, 0.5], [0.9, 0.5]]),
            Part::Line(&[[0.5, 0.5], [0.5, 0.1]]),
            Part::Line(&[[0.5, 0.5], [0.15, 0.85]]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    (
        NodeKind::SurfaceCorners,
        &[
            Part::Line(&[
                [0.15, 0.75],
                [0.75, 0.75],
                [0.9, 0.25],
                [0.3, 0.25],
                [0.15, 0.75],
            ]),
            Part::Dot([0.15, 0.75]),
            Part::Dot([0.75, 0.75]),
            Part::Dot([0.9, 0.25]),
            Part::Dot([0.3, 0.25]),
        ],
    ),
    (
        NodeKind::SurfaceBoundary,
        &[
            Part::Line(&[
                [0.15, 0.75],
                [0.75, 0.75],
                [0.9, 0.25],
                [0.3, 0.25],
                [0.15, 0.75],
            ]),
            Part::Line(&[[0.225, 0.5], [0.825, 0.5]]),
            Part::Line(&[[0.52, 0.25], [0.45, 0.75]]),
        ],
    ),
    (
        NodeKind::SetWeave,
        &[
            Part::Line(&[[0.1, 0.25], [0.4, 0.25], [0.6, 0.75], [0.9, 0.75]]),
            Part::Line(&[[0.1, 0.75], [0.4, 0.75], [0.6, 0.25], [0.9, 0.25]]),
        ],
    ),
    (
        NodeKind::SetDispatch,
        &[
            Part::Dot([0.12, 0.5]),
            Part::Line(&[[0.12, 0.5], [0.5, 0.5], [0.88, 0.25]]),
            Part::Line(&[[0.5, 0.5], [0.88, 0.75]]),
            Part::Dot([0.88, 0.25]),
            Part::Dot([0.88, 0.75]),
        ],
    ),
    (
        NodeKind::SetSift,
        &[Part::Line(&[
            [0.1, 0.2],
            [0.9, 0.2],
            [0.6, 0.5],
            [0.6, 0.85],
            [0.4, 0.85],
            [0.4, 0.5],
            [0.1, 0.2],
        ])],
    ),
    (
        NodeKind::SetDeleteConsecutive,
        &[
            Part::Ring([0.25, 0.5, 0.1]),
            Part::Ring([0.5, 0.5, 0.1]),
            Part::Ring([0.75, 0.5, 0.1]),
            Part::Line(&[[0.4, 0.8], [0.6, 0.2]]),
        ],
    ),
    (
        NodeKind::SetClosestMember,
        &[
            Part::Dot([0.15, 0.5]),
            Part::Dot([0.4, 0.5]),
            Part::Dot([0.85, 0.5]),
            Part::Ring([0.62, 0.5, 0.1]),
            Part::Line(&[[0.62, 0.2], [0.62, 0.3]]),
            Part::Line(&[[0.62, 0.7], [0.62, 0.8]]),
        ],
    ),
    (
        NodeKind::SetClosestIndex,
        &[
            Part::Dot([0.15, 0.7]),
            Part::Dot([0.45, 0.7]),
            Part::Dot([0.85, 0.7]),
            Part::Line(&[[0.45, 0.55], [0.45, 0.2]]),
            Part::Line(&[[0.35, 0.3], [0.45, 0.2], [0.55, 0.3]]),
        ],
    ),
    (
        NodeKind::SetReplaceMembers,
        &[
            Part::Ring([0.25, 0.5, 0.14]),
            Part::Line(&[[0.45, 0.5], [0.75, 0.5]]),
            Part::Line(&[[0.62, 0.35], [0.75, 0.5], [0.62, 0.65]]),
            Part::Dot([0.87, 0.5]),
        ],
    ),
    (
        NodeKind::SetCrossA,
        &[
            Part::Dot([0.25, 0.25]),
            Part::Dot([0.25, 0.5]),
            Part::Dot([0.25, 0.75]),
            Part::Dot([0.6, 0.25]),
            Part::Dot([0.6, 0.5]),
            Part::Dot([0.6, 0.75]),
            Part::Line(&[[0.8, 0.2], [0.8, 0.8]]),
        ],
    ),
    (
        NodeKind::SetCrossB,
        &[
            Part::Dot([0.25, 0.25]),
            Part::Dot([0.5, 0.25]),
            Part::Dot([0.75, 0.25]),
            Part::Dot([0.25, 0.6]),
            Part::Dot([0.5, 0.6]),
            Part::Dot([0.75, 0.6]),
            Part::Line(&[[0.2, 0.82], [0.8, 0.82]]),
        ],
    ),
    (
        NodeKind::SetMatchLength,
        &[
            Part::Line(&[[0.1, 0.3], [0.9, 0.3]]),
            Part::Line(&[[0.1, 0.7], [0.55, 0.7]]),
            Part::Line(&[[0.55, 0.7], [0.9, 0.7]]),
            Part::Dot([0.9, 0.7]),
            Part::Line(&[[0.1, 0.2], [0.1, 0.8]]),
        ],
    ),
    (
        NodeKind::StreamFilter,
        &[
            Part::Dot([0.12, 0.25]),
            Part::Dot([0.12, 0.75]),
            Part::Line(&[[0.12, 0.25], [0.5, 0.25], [0.75, 0.5], [0.88, 0.5]]),
            Part::Line(&[[0.12, 0.75], [0.5, 0.75]]),
        ],
    ),
    (
        NodeKind::StreamGate,
        &[
            Part::Line(&[[0.1, 0.5], [0.35, 0.5]]),
            Part::Line(&[[0.35, 0.2], [0.35, 0.8]]),
            Part::Line(&[[0.65, 0.2], [0.65, 0.8]]),
            Part::Line(&[[0.65, 0.5], [0.9, 0.5]]),
        ],
    ),
    (
        NodeKind::TreeClean,
        &[
            Part::Line(&[[0.5, 0.15], [0.5, 0.4]]),
            Part::Line(&[[0.5, 0.4], [0.25, 0.65]]),
            Part::Line(&[[0.5, 0.4], [0.75, 0.65]]),
            Part::Ring([0.25, 0.75, 0.08]),
            Part::Line(&[[0.68, 0.58], [0.82, 0.72]]),
            Part::Line(&[[0.82, 0.58], [0.68, 0.72]]),
        ],
    ),
    (
        NodeKind::TreeReverseBranches,
        &[
            Part::Line(&[[0.2, 0.15], [0.2, 0.85]]),
            Part::Line(&[[0.5, 0.15], [0.5, 0.85]]),
            Part::Line(&[[0.8, 0.15], [0.8, 0.85]]),
            Part::Line(&[[0.15, 0.2], [0.85, 0.2]]),
            Part::Line(&[[0.7, 0.08], [0.85, 0.2], [0.7, 0.32]]),
        ],
    ),
    (
        NodeKind::TreePathIndex,
        &[
            Part::Line(&[[0.1, 0.3], [0.4, 0.3]]),
            Part::Line(&[[0.4, 0.3], [0.6, 0.6]]),
            Part::Dot([0.7, 0.7]),
            Part::Line(&[[0.7, 0.7], [0.9, 0.7]]),
            Part::Ring([0.25, 0.3, 0.06]),
        ],
    ),
    (
        NodeKind::TreePathLength,
        &[
            Part::Line(&[
                [0.1, 0.3],
                [0.3, 0.3],
                [0.3, 0.5],
                [0.5, 0.5],
                [0.5, 0.7],
                [0.7, 0.7],
            ]),
            Part::Line(&[[0.1, 0.85], [0.7, 0.85]]),
            Part::Line(&[[0.1, 0.78], [0.1, 0.92]]),
            Part::Line(&[[0.7, 0.78], [0.7, 0.92]]),
        ],
    ),
    (
        NodeKind::TreeExplodeIndex,
        &[
            Part::Line(&[[0.5, 0.12], [0.5, 0.35]]),
            Part::Line(&[[0.5, 0.35], [0.2, 0.6]]),
            Part::Line(&[[0.5, 0.35], [0.8, 0.6]]),
            Part::Dot([0.2, 0.75]),
            Part::Dot([0.8, 0.75]),
            Part::Line(&[[0.5, 0.5], [0.5, 0.85]]),
            Part::Line(&[[0.38, 0.73], [0.5, 0.85], [0.62, 0.73]]),
        ],
    ),
    // Two values at a matching path: Merge appends on one branch;
    // Entwine prefixes each input, so the dots stay on separate rows.
    (
        NodeKind::MergeTree,
        &[
            Part::Line(&[
                [0.05, 0.18],
                [0.21, 0.18],
                [0.28, 0.2],
                [0.33, 0.25],
                [0.35, 0.32],
                [0.35, 0.68],
                [0.33, 0.75],
                [0.28, 0.8],
                [0.21, 0.82],
                [0.05, 0.82],
            ]),
            Part::Line(&[[0.35, 0.5], [0.9, 0.5]]),
            Part::Dot([0.6, 0.5]),
            Part::Dot([0.9, 0.5]),
        ],
    ),
    (
        NodeKind::EntwineTree,
        &[
            Part::Line(&[[0.05, 0.5], [0.4, 0.5]]),
            Part::Line(&[
                [0.9, 0.18],
                [0.54, 0.18],
                [0.47, 0.2],
                [0.42, 0.25],
                [0.4, 0.32],
                [0.4, 0.68],
                [0.42, 0.75],
                [0.47, 0.8],
                [0.54, 0.82],
                [0.9, 0.82],
            ]),
            Part::Dot([0.9, 0.18]),
            Part::Dot([0.9, 0.82]),
        ],
    ),
    (
        NodeKind::TreeMergeMany,
        &[
            Part::Line(&[[0.15, 0.15], [0.5, 0.5]]),
            Part::Line(&[[0.15, 0.4], [0.5, 0.5]]),
            Part::Line(&[[0.15, 0.65], [0.5, 0.5]]),
            Part::Line(&[[0.15, 0.88], [0.5, 0.5]]),
            Part::Line(&[[0.5, 0.5], [0.9, 0.5]]),
        ],
    ),
    (
        NodeKind::SplitTree,
        &[
            Part::Line(&[[0.5, 0.12], [0.5, 0.4]]),
            Part::Line(&[[0.5, 0.4], [0.2, 0.7]]),
            Part::Line(&[[0.5, 0.4], [0.8, 0.7]]),
            Part::Dot([0.2, 0.85]),
            Part::Dot([0.8, 0.85]),
        ],
    ),
    (
        NodeKind::CurveSegmentLengths,
        &[
            Part::Line(&[[0.1, 0.7], [0.4, 0.3], [0.7, 0.6], [0.9, 0.25]]),
            Part::Line(&[[0.1, 0.88], [0.4, 0.88]]),
            Part::Line(&[[0.55, 0.88], [0.9, 0.88]]),
        ],
    ),
    (
        NodeKind::CurvePlanarCheck,
        &[
            Part::Line(&[[0.1, 0.7], [0.3, 0.45], [0.9, 0.45], [0.7, 0.7], [0.1, 0.7]]),
            Part::Line(&[[0.2, 0.6], [0.4, 0.52], [0.6, 0.62], [0.8, 0.52]]),
            Part::Dot([0.5, 0.2]),
        ],
    ),
    (
        NodeKind::CurveKinks,
        &[
            Part::Line(&[[0.1, 0.8], [0.45, 0.3], [0.9, 0.7]]),
            Part::Ring([0.45, 0.3, 0.12]),
        ],
    ),
    (
        NodeKind::PointInCurve,
        &[
            Part::Ring([0.5, 0.5, 0.4]),
            Part::Dot([0.5, 0.5]),
            Part::Dot([0.95, 0.1]),
        ],
    ),
    (
        NodeKind::CurveDistance,
        &[
            Part::Line(&[[0.1, 0.3], [0.4, 0.15], [0.9, 0.3]]),
            Part::Line(&[[0.1, 0.8], [0.5, 0.9], [0.9, 0.75]]),
            Part::Line(&[[0.5, 0.2], [0.5, 0.88]]),
            Part::Line(&[[0.42, 0.3], [0.5, 0.2], [0.58, 0.3]]),
        ],
    ),
    (
        NodeKind::CurveNearestPoints,
        &[
            Part::Line(&[[0.1, 0.3], [0.4, 0.15], [0.9, 0.3]]),
            Part::Line(&[[0.1, 0.8], [0.5, 0.9], [0.9, 0.75]]),
            Part::Dot([0.5, 0.19]),
            Part::Dot([0.5, 0.88]),
        ],
    ),
    (
        NodeKind::CurveSelfIntersection,
        &[
            Part::Line(&[
                [0.1, 0.8],
                [0.8, 0.2],
                [0.9, 0.5],
                [0.7, 0.8],
                [0.25, 0.2],
                [0.1, 0.35],
            ]),
            Part::Ring([0.5, 0.5, 0.1]),
        ],
    ),
    (
        NodeKind::CurveFitLine,
        &[
            Part::Line(&[[0.1, 0.85], [0.9, 0.15]]),
            Part::Dot([0.2, 0.6]),
            Part::Dot([0.4, 0.7]),
            Part::Dot([0.55, 0.35]),
            Part::Dot([0.8, 0.4]),
        ],
    ),
    (
        NodeKind::CurveFitCircle,
        &[
            Part::Ring([0.5, 0.5, 0.35]),
            Part::Dot([0.2, 0.4]),
            Part::Dot([0.55, 0.9]),
            Part::Dot([0.85, 0.4]),
            Part::Dot([0.5, 0.1]),
        ],
    ),
    (
        NodeKind::CurveCircleCenter,
        &[
            Part::Line(&[[0.2, 0.75], [0.3, 0.35], [0.6, 0.15], [0.85, 0.4]]),
            Part::Dot([0.5, 0.55]),
            Part::Line(&[[0.5, 0.55], [0.6, 0.15]]),
        ],
    ),
    (
        NodeKind::CurveCircleRadius,
        &[
            Part::Line(&[[0.15, 0.3], [0.3, 0.12], [0.55, 0.1], [0.85, 0.3]]),
            Part::Line(&[[0.5, 0.85], [0.5, 0.1]]),
            Part::Line(&[[0.42, 0.2], [0.5, 0.1], [0.58, 0.2]]),
            Part::Dot([0.5, 0.85]),
        ],
    ),
    (
        NodeKind::CurveDivideDistance,
        &[
            Part::Line(&[[0.1, 0.7], [0.35, 0.3], [0.65, 0.7], [0.9, 0.3]]),
            Part::Dot([0.1, 0.7]),
            Part::Dot([0.3, 0.4]),
            Part::Dot([0.52, 0.58]),
            Part::Dot([0.75, 0.5]),
            Part::Dot([0.9, 0.3]),
        ],
    ),
    (
        NodeKind::CurveDashPattern,
        &[
            Part::Line(&[[0.08, 0.5], [0.28, 0.5]]),
            Part::Line(&[[0.4, 0.5], [0.6, 0.5]]),
            Part::Line(&[[0.72, 0.5], [0.92, 0.5]]),
        ],
    ),
    (
        NodeKind::CurveContour,
        &[
            Part::Line(&[[0.1, 0.9], [0.3, 0.2], [0.6, 0.8], [0.9, 0.1]]),
            Part::Line(&[[0.05, 0.3], [0.95, 0.3]]),
            Part::Line(&[[0.05, 0.6], [0.95, 0.6]]),
            Part::Dot([0.38, 0.6]),
            Part::Dot([0.27, 0.3]),
        ],
    ),
    (
        NodeKind::CurvePlaneIntersect,
        &[
            Part::Line(&[[0.15, 0.8], [0.45, 0.2], [0.85, 0.85]]),
            Part::Line(&[[0.05, 0.55], [0.95, 0.55]]),
            Part::Dot([0.3, 0.55]),
            Part::Dot([0.66, 0.55]),
        ],
    ),
    (
        NodeKind::CurveSplitByPlane,
        &[
            Part::Line(&[[0.1, 0.7], [0.5, 0.5], [0.9, 0.7]]),
            Part::Line(&[[0.5, 0.1], [0.5, 0.9]]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    (
        NodeKind::CurveTrimEnds,
        &[
            Part::Line(&[[0.3, 0.6], [0.5, 0.3], [0.7, 0.5]]),
            Part::Line(&[[0.1, 0.8], [0.3, 0.6]]),
            Part::Line(&[[0.7, 0.5], [0.9, 0.3]]),
            Part::Line(&[[0.3, 0.45], [0.3, 0.75]]),
            Part::Line(&[[0.7, 0.35], [0.7, 0.65]]),
        ],
    ),
    (
        NodeKind::CurveExtend,
        &[
            Part::Line(&[[0.35, 0.7], [0.5, 0.3], [0.7, 0.6]]),
            Part::Line(&[[0.1, 0.9], [0.35, 0.7]]),
            Part::Line(&[[0.7, 0.6], [0.9, 0.7]]),
            Part::Line(&[[0.8, 0.55], [0.9, 0.7], [0.75, 0.75]]),
        ],
    ),
    (
        NodeKind::PolylineFillet,
        &[
            Part::Line(&[[0.1, 0.9], [0.1, 0.1], [0.9, 0.1]]),
            Part::Line(&[[0.1, 0.9], [0.1, 0.5], [0.2, 0.25], [0.5, 0.1], [0.9, 0.1]]),
        ],
    ),
    (
        NodeKind::PolylineChamfer,
        &[
            Part::Line(&[[0.1, 0.9], [0.1, 0.1], [0.9, 0.1]]),
            Part::Line(&[[0.1, 0.9], [0.1, 0.45], [0.45, 0.1], [0.9, 0.1]]),
        ],
    ),
    (
        NodeKind::CurveSeam,
        &[
            Part::Ring([0.5, 0.5, 0.35]),
            Part::Dot([0.85, 0.5]),
            Part::Line(&[[0.85, 0.5], [0.85, 0.75]]),
            Part::Line(&[[0.78, 0.67], [0.85, 0.75], [0.92, 0.67]]),
        ],
    ),
    (
        NodeKind::CurveToPolyline,
        &[
            Part::Line(&[
                [0.1, 0.7],
                [0.2, 0.4],
                [0.4, 0.2],
                [0.6, 0.2],
                [0.8, 0.4],
                [0.9, 0.7],
            ]),
            Part::Dot([0.2, 0.4]),
            Part::Dot([0.4, 0.2]),
            Part::Dot([0.6, 0.2]),
            Part::Dot([0.8, 0.4]),
        ],
    ),
    (
        NodeKind::PolylineCollapse,
        &[
            Part::Line(&[[0.1, 0.7], [0.3, 0.3], [0.4, 0.35], [0.6, 0.8], [0.9, 0.3]]),
            Part::Ring([0.35, 0.33, 0.1]),
        ],
    ),
    (
        NodeKind::PolylineSmooth,
        &[
            Part::Line(&[[0.1, 0.8], [0.3, 0.2], [0.5, 0.8], [0.7, 0.2], [0.9, 0.8]]),
            Part::Line(&[[0.1, 0.5], [0.3, 0.35], [0.5, 0.5], [0.7, 0.65], [0.9, 0.5]]),
        ],
    ),
    (
        NodeKind::CurveTween,
        &[
            Part::Line(&[[0.1, 0.25], [0.5, 0.1], [0.9, 0.25]]),
            Part::Line(&[[0.1, 0.85], [0.5, 0.7], [0.9, 0.85]]),
            Part::Line(&[[0.1, 0.55], [0.5, 0.4], [0.9, 0.55]]),
        ],
    ),
    (
        NodeKind::CurveCatenary,
        &[
            Part::Dot([0.1, 0.2]),
            Part::Dot([0.9, 0.2]),
            Part::Line(&[
                [0.1, 0.2],
                [0.2, 0.55],
                [0.35, 0.75],
                [0.5, 0.8],
                [0.65, 0.75],
                [0.8, 0.55],
                [0.9, 0.2],
            ]),
        ],
    ),
    (
        NodeKind::RectangleTwoPoint,
        &[
            Part::Line(&[
                [0.2, 0.25],
                [0.8, 0.25],
                [0.8, 0.75],
                [0.2, 0.75],
                [0.2, 0.25],
            ]),
            Part::Dot([0.2, 0.25]),
            Part::Dot([0.8, 0.75]),
        ],
    ),
    (
        NodeKind::PolygonByEdge,
        &[
            Part::Line(&[
                [0.5, 0.1],
                [0.85, 0.35],
                [0.75, 0.8],
                [0.25, 0.8],
                [0.15, 0.35],
                [0.5, 0.1],
            ]),
            Part::Line(&[[0.25, 0.92], [0.75, 0.92]]),
        ],
    ),
    (
        NodeKind::ArcStartEndTangent,
        &[
            Part::Line(&[
                [0.15, 0.8],
                [0.2, 0.45],
                [0.4, 0.2],
                [0.7, 0.15],
                [0.88, 0.3],
            ]),
            Part::Dot([0.15, 0.8]),
            Part::Dot([0.88, 0.3]),
            Part::Line(&[[0.15, 0.8], [0.15, 0.55]]),
        ],
    ),
    (
        NodeKind::SurfaceFromGrid,
        &[
            Part::Line(&[[0.1, 0.6], [0.4, 0.4], [0.9, 0.55]]),
            Part::Line(&[[0.1, 0.85], [0.4, 0.7], [0.9, 0.85]]),
            Part::Line(&[[0.1, 0.35], [0.4, 0.15], [0.9, 0.3]]),
            Part::Dot([0.4, 0.4]),
            Part::Dot([0.4, 0.7]),
            Part::Dot([0.4, 0.15]),
        ],
    ),
    (
        NodeKind::SurfaceSum,
        &[
            Part::Line(&[[0.1, 0.8], [0.3, 0.5], [0.5, 0.6]]),
            Part::Line(&[[0.1, 0.8], [0.3, 0.55], [0.55, 0.15]]),
            Part::Line(&[[0.3, 0.5], [0.5, 0.2]]),
            Part::Line(&[[0.5, 0.6], [0.9, 0.25]]),
            Part::Line(&[[0.55, 0.15], [0.9, 0.25]]),
        ],
    ),
    (
        NodeKind::SurfaceEdge,
        &[
            Part::Line(&[[0.15, 0.8], [0.5, 0.9], [0.85, 0.8]]),
            Part::Line(&[[0.15, 0.2], [0.5, 0.1], [0.85, 0.2]]),
            Part::Line(&[[0.15, 0.2], [0.08, 0.5], [0.15, 0.8]]),
            Part::Line(&[[0.85, 0.2], [0.92, 0.5], [0.85, 0.8]]),
        ],
    ),
    (
        NodeKind::SurfaceIsotrim,
        &[
            Part::Line(&[[0.1, 0.2], [0.9, 0.2], [0.9, 0.8], [0.1, 0.8], [0.1, 0.2]]),
            Part::Line(&[[0.1, 0.5], [0.5, 0.5], [0.5, 0.8]]),
        ],
    ),
    (
        NodeKind::MathGateMajority,
        &[
            Part::Line(&[[0.12, 0.2], [0.62, 0.5]]),
            Part::Line(&[[0.12, 0.5], [0.62, 0.5]]),
            Part::Line(&[[0.12, 0.8], [0.62, 0.5]]),
            Part::Line(&[[0.62, 0.5], [0.9, 0.5]]),
            Part::Dot([0.12, 0.2]),
            Part::Dot([0.12, 0.5]),
            Part::Dot([0.12, 0.8]),
        ],
    ),
    (
        NodeKind::MathLargerOrEqual,
        &[
            Part::Line(&[[0.2, 0.12], [0.8, 0.37], [0.2, 0.62]]),
            Part::Line(&[[0.2, 0.82], [0.8, 0.82]]),
        ],
    ),
    (
        NodeKind::MathSmallerOrEqual,
        &[
            Part::Line(&[[0.8, 0.12], [0.2, 0.37], [0.8, 0.62]]),
            Part::Line(&[[0.2, 0.82], [0.8, 0.82]]),
        ],
    ),
    (
        NodeKind::MathNotEqual,
        &[
            Part::Line(&[[0.2, 0.35], [0.8, 0.35]]),
            Part::Line(&[[0.2, 0.65], [0.8, 0.65]]),
            Part::Line(&[[0.65, 0.15], [0.35, 0.85]]),
        ],
    ),
    (
        NodeKind::MathPow2,
        &[
            Part::Line(&[[0.12, 0.12], [0.12, 0.88], [0.9, 0.88]]),
            Part::Line(&[
                [0.12, 0.88],
                [0.217, 0.859],
                [0.315, 0.829],
                [0.412, 0.787],
                [0.51, 0.728],
                [0.608, 0.644],
                [0.705, 0.525],
                [0.802, 0.357],
                [0.9, 0.12],
            ]),
            Part::Dot([0.12, 0.64]),
        ],
    ),
    (
        NodeKind::MathPow10,
        &[
            Part::Line(&[[0.12, 0.12], [0.12, 0.88], [0.9, 0.88]]),
            Part::Line(&[
                [0.12, 0.88],
                [0.217, 0.852],
                [0.315, 0.814],
                [0.412, 0.764],
                [0.51, 0.697],
                [0.608, 0.608],
                [0.705, 0.49],
                [0.802, 0.331],
                [0.9, 0.12],
            ]),
            Part::Dot([0.12, 0.64]),
            Part::Dot([0.12, 0.4]),
        ],
    ),
    (
        NodeKind::MathReciprocal,
        &[
            Part::Line(&[[0.1, 0.1], [0.1, 0.9], [0.9, 0.9]]),
            Part::Line(&[
                [0.18, 0.12],
                [0.24, 0.4],
                [0.34, 0.6],
                [0.5, 0.72],
                [0.7, 0.8],
                [0.9, 0.84],
            ]),
        ],
    ),
    (
        NodeKind::MathSinc,
        &[
            Part::Line(&[[0.1, 0.5], [0.9, 0.5]]),
            Part::Line(&[
                [0.08, 0.52],
                [0.14, 0.58],
                [0.2, 0.5],
                [0.28, 0.38],
                [0.36, 0.2],
                [0.42, 0.1],
                [0.5, 0.1],
                [0.58, 0.1],
                [0.64, 0.2],
                [0.72, 0.38],
                [0.8, 0.5],
                [0.86, 0.58],
                [0.92, 0.52],
            ]),
        ],
    ),
    (
        NodeKind::MathSecant,
        &[
            Part::Line(&[[0.15, 0.1], [0.15, 0.9]]),
            Part::Line(&[[0.85, 0.1], [0.85, 0.9]]),
            Part::Line(&[
                [0.15, 0.15],
                [0.3, 0.6],
                [0.5, 0.72],
                [0.7, 0.6],
                [0.85, 0.15],
            ]),
        ],
    ),
    (
        NodeKind::MathCosecant,
        &[
            Part::Line(&[[0.15, 0.1], [0.15, 0.9]]),
            Part::Line(&[[0.85, 0.1], [0.85, 0.9]]),
            Part::Line(&[
                [0.15, 0.85],
                [0.3, 0.4],
                [0.5, 0.28],
                [0.7, 0.4],
                [0.85, 0.85],
            ]),
        ],
    ),
    (
        NodeKind::MathCotangent,
        &[
            Part::Line(&[[0.15, 0.1], [0.15, 0.9]]),
            Part::Line(&[[0.85, 0.1], [0.85, 0.9]]),
            Part::Line(&[
                [0.15, 0.15],
                [0.3, 0.38],
                [0.5, 0.5],
                [0.7, 0.62],
                [0.85, 0.85],
            ]),
        ],
    ),
    (
        NodeKind::MathGoldenRatio,
        &[
            Part::Line(&[
                [0.08, 0.25],
                [0.92, 0.25],
                [0.92, 0.75],
                [0.08, 0.75],
                [0.08, 0.25],
            ]),
            Part::Line(&[[0.6, 0.25], [0.6, 0.75]]),
            Part::Line(&[
                [0.6, 0.75],
                [0.5, 0.62],
                [0.44, 0.5],
                [0.5, 0.38],
                [0.6, 0.3],
            ]),
        ],
    ),
    (
        NodeKind::MathEpsilon,
        &[
            Part::Line(&[
                [0.75, 0.2],
                [0.45, 0.2],
                [0.27, 0.35],
                [0.27, 0.65],
                [0.45, 0.8],
                [0.75, 0.8],
            ]),
            Part::Line(&[[0.3, 0.5], [0.6, 0.5]]),
        ],
    ),
    (
        NodeKind::MathNaturalE,
        &[
            Part::Line(&[[0.12, 0.12], [0.12, 0.88], [0.9, 0.88]]),
            Part::Line(&[
                [0.12, 0.88],
                [0.217, 0.85],
                [0.315, 0.811],
                [0.412, 0.759],
                [0.51, 0.69],
                [0.608, 0.6],
                [0.705, 0.482],
                [0.802, 0.325],
                [0.9, 0.12],
            ]),
            Part::Line(&[[0.3, 0.5], [0.9, 0.2]]),
            Part::Dot([0.5, 0.66]),
        ],
    ),
    (
        NodeKind::MathRightTriangle,
        &[
            Part::Line(&[[0.12, 0.82], [0.88, 0.82], [0.88, 0.2], [0.12, 0.82]]),
            Part::Line(&[[0.72, 0.82], [0.72, 0.66], [0.88, 0.66]]),
        ],
    ),
    (
        NodeKind::MathTriangle,
        &[
            Part::Line(&[[0.1, 0.82], [0.9, 0.82], [0.36, 0.2], [0.1, 0.82]]),
            Part::Dot([0.1, 0.82]),
            Part::Dot([0.9, 0.82]),
            Part::Dot([0.36, 0.2]),
        ],
    ),
    (
        NodeKind::MathMassAddition,
        &[Part::Line(&[
            [0.1, 0.88],
            [0.1, 0.72],
            [0.3, 0.72],
            [0.3, 0.52],
            [0.5, 0.52],
            [0.5, 0.34],
            [0.7, 0.34],
            [0.7, 0.16],
            [0.9, 0.16],
        ])],
    ),
    (
        NodeKind::MathMassMultiplication,
        &[Part::Line(&[
            [0.1, 0.88],
            [0.1, 0.82],
            [0.3, 0.82],
            [0.3, 0.72],
            [0.5, 0.72],
            [0.5, 0.52],
            [0.7, 0.52],
            [0.7, 0.12],
            [0.9, 0.12],
        ])],
    ),
    (
        NodeKind::MathRelativeDifferences,
        &[
            Part::Dot([0.18, 0.7]),
            Part::Dot([0.5, 0.35]),
            Part::Dot([0.82, 0.58]),
            Part::Line(&[[0.18, 0.7], [0.5, 0.35], [0.82, 0.58]]),
            Part::Line(&[[0.5, 0.35], [0.5, 0.85]]),
            Part::Line(&[[0.18, 0.7], [0.18, 0.85]]),
            Part::Line(&[[0.82, 0.58], [0.82, 0.85]]),
        ],
    ),
    (
        NodeKind::MathBounds,
        &[
            Part::Line(&[[0.12, 0.25], [0.12, 0.75]]),
            Part::Line(&[[0.88, 0.25], [0.88, 0.75]]),
            Part::Line(&[[0.12, 0.5], [0.88, 0.5]]),
            Part::Dot([0.34, 0.5]),
            Part::Dot([0.52, 0.5]),
            Part::Dot([0.68, 0.5]),
        ],
    ),
    (
        NodeKind::MathTruncate,
        &[
            Part::Line(&[[0.1, 0.5], [0.9, 0.5]]),
            Part::Line(&[[0.24, 0.28], [0.24, 0.72]]),
            Part::Line(&[[0.76, 0.28], [0.76, 0.72]]),
            Part::Dot([0.4, 0.5]),
            Part::Dot([0.5, 0.5]),
            Part::Dot([0.6, 0.5]),
        ],
    ),
    (
        NodeKind::MathWeightedAverage,
        &[
            Part::Line(&[[0.5, 0.18], [0.5, 0.85]]),
            Part::Line(&[[0.14, 0.3], [0.86, 0.3]]),
            Part::Line(&[[0.22, 0.3], [0.22, 0.42]]),
            Part::Line(&[[0.78, 0.3], [0.78, 0.4]]),
            Part::Ring([0.22, 0.54, 0.12]),
            Part::Ring([0.78, 0.49, 0.07]),
            Part::Line(&[[0.3, 0.85], [0.7, 0.85]]),
        ],
    ),
    (
        NodeKind::MathBlur,
        &[
            Part::Line(&[
                [0.1, 0.3],
                [0.24, 0.12],
                [0.38, 0.38],
                [0.52, 0.12],
                [0.66, 0.38],
                [0.9, 0.2],
            ]),
            Part::Line(&[
                [0.1, 0.78],
                [0.3, 0.68],
                [0.5, 0.78],
                [0.7, 0.68],
                [0.9, 0.78],
            ]),
        ],
    ),
    (
        NodeKind::MathInterpolateData,
        &[
            Part::Line(&[[0.1, 0.7], [0.4, 0.3], [0.7, 0.6], [0.9, 0.35]]),
            Part::Dot([0.1, 0.7]),
            Part::Dot([0.4, 0.3]),
            Part::Dot([0.7, 0.6]),
            Part::Dot([0.9, 0.35]),
            Part::Ring([0.55, 0.45, 0.08]),
        ],
    ),
    (
        NodeKind::MathConsecutiveDomains,
        &[
            Part::Line(&[[0.1, 0.5], [0.9, 0.5]]),
            Part::Line(&[[0.1, 0.3], [0.1, 0.7]]),
            Part::Line(&[[0.4, 0.3], [0.4, 0.7]]),
            Part::Line(&[[0.65, 0.3], [0.65, 0.7]]),
            Part::Line(&[[0.9, 0.3], [0.9, 0.7]]),
        ],
    ),
    (
        NodeKind::MathFindDomain,
        &[
            Part::Line(&[[0.08, 0.75], [0.92, 0.75]]),
            Part::Line(&[[0.08, 0.65], [0.08, 0.85]]),
            Part::Line(&[[0.55, 0.65], [0.55, 0.85]]),
            Part::Line(&[[0.92, 0.65], [0.92, 0.85]]),
            Part::Ring([0.4, 0.34, 0.2]),
            Part::Line(&[[0.54, 0.48], [0.72, 0.66]]),
        ],
    ),
    (
        NodeKind::MathDivideDomain2,
        &[
            Part::Line(&[
                [0.12, 0.12],
                [0.88, 0.12],
                [0.88, 0.88],
                [0.12, 0.88],
                [0.12, 0.12],
            ]),
            Part::Line(&[[0.5, 0.12], [0.5, 0.88]]),
            Part::Line(&[[0.12, 0.5], [0.88, 0.5]]),
        ],
    ),
    (
        NodeKind::MathIncludes2d,
        &[
            Part::Line(&[
                [0.12, 0.12],
                [0.88, 0.12],
                [0.88, 0.88],
                [0.12, 0.88],
                [0.12, 0.12],
            ]),
            Part::Dot([0.5, 0.5]),
            Part::Ring([0.5, 0.5, 0.17]),
        ],
    ),
    (
        NodeKind::MathBounds2d,
        &[
            Part::Line(&[
                [0.12, 0.12],
                [0.88, 0.12],
                [0.88, 0.88],
                [0.12, 0.88],
                [0.12, 0.12],
            ]),
            Part::Dot([0.12, 0.4]),
            Part::Dot([0.7, 0.12]),
            Part::Dot([0.88, 0.62]),
            Part::Dot([0.35, 0.88]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    (
        NodeKind::SurfaceTiles,
        &[
            Part::Line(&[[0.1, 0.1], [0.9, 0.1], [0.9, 0.9], [0.1, 0.9], [0.1, 0.1]]),
            Part::Line(&[[0.37, 0.1], [0.37, 0.9]]),
            Part::Line(&[[0.63, 0.1], [0.63, 0.9]]),
            Part::Line(&[[0.1, 0.37], [0.9, 0.37]]),
            Part::Line(&[[0.1, 0.63], [0.9, 0.63]]),
        ],
    ),
    (
        NodeKind::SurfaceClosestUv,
        &[
            Part::Line(&[[0.1, 0.7], [0.5, 0.85], [0.9, 0.6], [0.5, 0.45], [0.1, 0.7]]),
            Part::Dot([0.55, 0.15]),
            Part::Line(&[[0.55, 0.15], [0.52, 0.62]]),
            Part::Dot([0.52, 0.65]),
        ],
    ),
    (
        NodeKind::SurfacePlanarCheck,
        &[
            Part::Line(&[[0.1, 0.7], [0.3, 0.3], [0.9, 0.3], [0.7, 0.7], [0.1, 0.7]]),
            Part::Line(&[[0.4, 0.5], [0.5, 0.6], [0.75, 0.4]]),
        ],
    ),
    (
        NodeKind::ExtrudeToPoint,
        &[
            Part::Dot([0.5, 0.1]),
            Part::Line(&[[0.5, 0.1], [0.12, 0.75]]),
            Part::Line(&[[0.5, 0.1], [0.88, 0.75]]),
            Part::Line(&[[0.5, 0.1], [0.5, 0.82]]),
            Part::Line(&[[0.12, 0.75], [0.5, 0.9], [0.88, 0.75]]),
        ],
    ),
    (
        NodeKind::MatrixSwapRows,
        &[
            Part::Line(&[[0.28, 0.1], [0.18, 0.1], [0.18, 0.9], [0.28, 0.9]]),
            Part::Line(&[[0.34, 0.3], [0.66, 0.3]]),
            Part::Line(&[[0.34, 0.7], [0.66, 0.7]]),
            Part::Line(&[[0.84, 0.3], [0.84, 0.7]]),
            Part::Line(&[[0.76, 0.38], [0.84, 0.3], [0.92, 0.38]]),
            Part::Line(&[[0.76, 0.62], [0.84, 0.7], [0.92, 0.62]]),
        ],
    ),
    (
        NodeKind::MatrixSwapColumns,
        &[
            Part::Line(&[[0.1, 0.28], [0.1, 0.18], [0.9, 0.18], [0.9, 0.28]]),
            Part::Line(&[[0.3, 0.34], [0.3, 0.66]]),
            Part::Line(&[[0.7, 0.34], [0.7, 0.66]]),
            Part::Line(&[[0.3, 0.84], [0.7, 0.84]]),
            Part::Line(&[[0.38, 0.76], [0.3, 0.84], [0.38, 0.92]]),
            Part::Line(&[[0.62, 0.76], [0.7, 0.84], [0.62, 0.92]]),
        ],
    ),
    (
        NodeKind::PointBarycentric,
        &[
            Part::Line(&[[0.1, 0.85], [0.9, 0.85], [0.5, 0.12], [0.1, 0.85]]),
            Part::Dot([0.5, 0.6]),
        ],
    ),
    (
        NodeKind::PointToPolar,
        &[
            Part::Line(&[[0.1, 0.85], [0.9, 0.85]]),
            Part::Line(&[[0.1, 0.85], [0.7, 0.2]]),
            Part::Ring([0.1, 0.85, 0.3]),
            Part::Dot([0.7, 0.2]),
        ],
    ),
    (
        NodeKind::PointsToNumbers,
        &[
            Part::Dot([0.2, 0.25]),
            Part::Dot([0.2, 0.55]),
            Part::Line(&[[0.4, 0.4], [0.62, 0.4]]),
            Part::Line(&[[0.56, 0.3], [0.66, 0.4], [0.56, 0.5]]),
            Part::Line(&[[0.75, 0.2], [0.75, 0.8]]),
            Part::Line(&[[0.9, 0.2], [0.9, 0.8]]),
        ],
    ),
    (
        NodeKind::NumbersToPoints,
        &[
            Part::Line(&[[0.1, 0.2], [0.1, 0.8]]),
            Part::Line(&[[0.25, 0.2], [0.25, 0.8]]),
            Part::Line(&[[0.4, 0.4], [0.6, 0.4]]),
            Part::Line(&[[0.54, 0.3], [0.64, 0.4], [0.54, 0.5]]),
            Part::Dot([0.8, 0.3]),
            Part::Dot([0.8, 0.7]),
        ],
    ),
    (
        NodeKind::SetDisjoint,
        &[
            Part::Ring([0.32, 0.5, 0.25]),
            Part::Ring([0.78, 0.5, 0.15]),
            Part::Dot([0.3, 0.5]),
        ],
    ),
    (
        NodeKind::BoxArray,
        &[
            Part::Line(&[[0.1, 0.1], [0.4, 0.1], [0.4, 0.4], [0.1, 0.4], [0.1, 0.1]]),
            Part::Line(&[[0.6, 0.1], [0.9, 0.1], [0.9, 0.4], [0.6, 0.4], [0.6, 0.1]]),
            Part::Line(&[[0.1, 0.6], [0.4, 0.6], [0.4, 0.9], [0.1, 0.9], [0.1, 0.6]]),
            Part::Line(&[[0.6, 0.6], [0.9, 0.6], [0.9, 0.9], [0.6, 0.9], [0.6, 0.6]]),
        ],
    ),
    (
        NodeKind::CameraObscura,
        &[
            Part::Line(&[[0.1, 0.15], [0.1, 0.85]]),
            Part::Line(&[[0.2, 0.2], [0.5, 0.5], [0.8, 0.8]]),
            Part::Line(&[[0.2, 0.8], [0.5, 0.5], [0.8, 0.2]]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    (
        NodeKind::CurveTangentAtLength,
        &[
            Part::Line(&[[0.1, 0.8], [0.35, 0.4], [0.65, 0.55], [0.9, 0.2]]),
            Part::Dot([0.5, 0.5]),
            Part::Line(&[[0.3, 0.65], [0.75, 0.35]]),
        ],
    ),
    (
        NodeKind::CurveShortestSegment,
        &[
            Part::Line(&[[0.1, 0.8], [0.3, 0.3], [0.4, 0.3], [0.9, 0.7]]),
            Part::Ring([0.35, 0.3, 0.1]),
        ],
    ),
    (
        NodeKind::CurveLongestSegment,
        &[
            Part::Line(&[[0.1, 0.8], [0.2, 0.3], [0.9, 0.3], [0.9, 0.7]]),
            Part::Line(&[[0.2, 0.18], [0.9, 0.18]]),
        ],
    ),
    (
        NodeKind::CurvePolygonCenterVertices,
        &[
            Part::Line(&[
                [0.15, 0.8],
                [0.85, 0.8],
                [0.7, 0.2],
                [0.3, 0.2],
                [0.15, 0.8],
            ]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    (
        NodeKind::CurvePolygonCenterEdges,
        &[
            Part::Line(&[
                [0.15, 0.8],
                [0.85, 0.8],
                [0.7, 0.2],
                [0.3, 0.2],
                [0.15, 0.8],
            ]),
            Part::Dot([0.5, 0.8]),
            Part::Dot([0.775, 0.5]),
            Part::Dot([0.5, 0.2]),
            Part::Dot([0.225, 0.5]),
        ],
    ),
    (
        NodeKind::CurveRectangleThree,
        &[
            Part::Line(&[
                [0.15, 0.8],
                [0.8, 0.8],
                [0.8, 0.3],
                [0.15, 0.3],
                [0.15, 0.8],
            ]),
            Part::Dot([0.15, 0.8]),
            Part::Dot([0.8, 0.8]),
            Part::Dot([0.5, 0.3]),
        ],
    ),
    (
        NodeKind::CurveIncircle,
        &[
            Part::Line(&[[0.1, 0.85], [0.9, 0.85], [0.35, 0.12], [0.1, 0.85]]),
            Part::Ring([0.45, 0.62, 0.18]),
        ],
    ),
    (
        NodeKind::CurveInEllipse,
        &[
            Part::Line(&[[0.1, 0.85], [0.9, 0.85], [0.35, 0.12], [0.1, 0.85]]),
            Part::Line(&[
                [0.3, 0.5],
                [0.45, 0.4],
                [0.62, 0.42],
                [0.7, 0.6],
                [0.55, 0.75],
                [0.38, 0.7],
                [0.3, 0.5],
            ]),
        ],
    ),
    (
        NodeKind::CurveSoftMove,
        &[
            Part::Line(&[
                [0.08, 0.78],
                [0.24, 0.71],
                [0.4, 0.43],
                [0.5, 0.37],
                [0.6, 0.43],
                [0.76, 0.71],
                [0.92, 0.78],
            ]),
            Part::Line(&[[0.4, 0.21], [0.5, 0.1], [0.6, 0.21]]),
            Part::Line(&[[0.5, 0.1], [0.5, 0.37]]),
            Part::Dot([0.5, 0.37]),
        ],
    ),
    (
        NodeKind::SurfaceSoftMove,
        &[
            Part::Line(&[
                [0.08, 0.55],
                [0.43, 0.35],
                [0.92, 0.54],
                [0.57, 0.85],
                [0.08, 0.55],
            ]),
            Part::Line(&[[0.25, 0.45], [0.49, 0.2], [0.75, 0.7]]),
            Part::Line(&[[0.32, 0.7], [0.49, 0.2], [0.68, 0.45]]),
            Part::Dot([0.49, 0.2]),
        ],
    ),
    (
        NodeKind::CurveLineFour,
        &[
            Part::Line(&[[0.1, 0.85], [0.9, 0.85]]),
            Part::Dot([0.3, 0.25]),
            Part::Dot([0.75, 0.4]),
            Part::Line(&[[0.3, 0.25], [0.3, 0.85]]),
            Part::Line(&[[0.75, 0.4], [0.75, 0.85]]),
            Part::Line(&[[0.3, 0.85], [0.75, 0.85]]),
        ],
    ),
    (
        NodeKind::ExactSeamEdges,
        &[
            Part::Line(&[[0.08, 0.72], [0.42, 0.14], [0.9, 0.72]]),
            Part::Line(&[[0.08, 0.86], [0.42, 0.28], [0.9, 0.86]]),
            Part::Line(&[[0.42, 0.14], [0.42, 0.28]]),
            Part::Dot([0.42, 0.21]),
        ],
    ),
    (
        NodeKind::ExactSeamMarkers,
        &[
            Part::Line(&[[0.09, 0.75], [0.43, 0.35], [0.92, 0.6]]),
            Part::Ring([0.43, 0.35, 0.24]),
            Part::Dot([0.43, 0.35]),
        ],
    ),
    (
        NodeKind::CurveCircleCircleXy,
        &[
            Part::Ring([0.35, 0.5, 0.3]),
            Part::Ring([0.65, 0.5, 0.3]),
            Part::Dot([0.5, 0.25]),
            Part::Dot([0.5, 0.75]),
        ],
    ),
    (
        NodeKind::CurveOrientationXy,
        &[
            Part::Ring([0.5, 0.5, 0.35]),
            Part::Line(&[[0.78, 0.2], [0.85, 0.32], [0.7, 0.34]]),
        ],
    ),
    (
        NodeKind::CurvePlaneNormal,
        &[
            Part::Line(&[
                [0.1, 0.8],
                [0.35, 0.55],
                [0.9, 0.55],
                [0.65, 0.8],
                [0.1, 0.8],
            ]),
            Part::Line(&[[0.5, 0.68], [0.5, 0.12]]),
            Part::Line(&[[0.42, 0.22], [0.5, 0.12], [0.58, 0.22]]),
        ],
    ),
    (
        NodeKind::CurveHorizontalFrameX,
        &[
            Part::Line(&[[0.1, 0.8], [0.9, 0.8]]),
            Part::Dot([0.3, 0.8]),
            Part::Line(&[[0.3, 0.8], [0.75, 0.8]]),
            Part::Line(&[[0.65, 0.7], [0.75, 0.8], [0.65, 0.9]]),
            Part::Line(&[[0.3, 0.8], [0.5, 0.3]]),
        ],
    ),
    (
        NodeKind::CurveFrameCircle,
        &[
            Part::Line(&[[0.1, 0.85], [0.5, 0.5], [0.9, 0.15]]),
            Part::Ring([0.5, 0.5, 0.25]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    (
        NodeKind::MeshFaceAspectRatio,
        &[
            Part::Line(&[[0.1, 0.85], [0.9, 0.85], [0.6, 0.15], [0.1, 0.85]]),
            Part::Line(&[[0.6, 0.15], [0.6, 0.85]]),
        ],
    ),
    (
        NodeKind::MeshDeleteFaces,
        &[
            Part::Line(&[[0.1, 0.85], [0.9, 0.85], [0.5, 0.15], [0.1, 0.85]]),
            Part::Line(&[[0.35, 0.45], [0.65, 0.7]]),
            Part::Line(&[[0.65, 0.45], [0.35, 0.7]]),
        ],
    ),
    (
        NodeKind::MeshDeleteVertices,
        &[
            Part::Line(&[[0.1, 0.85], [0.9, 0.85], [0.5, 0.15], [0.1, 0.85]]),
            Part::Dot([0.1, 0.85]),
            Part::Line(&[[0.04, 0.7], [0.24, 0.95]]),
        ],
    ),
    (
        NodeKind::MeshCullFaces,
        &[
            Part::Line(&[[0.1, 0.85], [0.5, 0.85], [0.3, 0.5], [0.1, 0.85]]),
            Part::Line(&[[0.55, 0.85], [0.9, 0.85], [0.72, 0.5], [0.55, 0.85]]),
            Part::Line(&[[0.3, 0.45], [0.7, 0.45], [0.5, 0.12], [0.3, 0.45]]),
        ],
    ),
    (
        NodeKind::MeshCullVertices,
        &[
            Part::Dot([0.15, 0.3]),
            Part::Dot([0.5, 0.3]),
            Part::Dot([0.85, 0.3]),
            Part::Dot([0.15, 0.75]),
            Part::Dot([0.85, 0.75]),
            Part::Ring([0.5, 0.75, 0.1]),
        ],
    ),
    (
        NodeKind::MeshInteriorEdges,
        &[
            Part::Line(&[[0.1, 0.1], [0.9, 0.1], [0.9, 0.9], [0.1, 0.9], [0.1, 0.1]]),
            Part::Line(&[[0.1, 0.1], [0.9, 0.9]]),
            Part::Line(&[[0.5, 0.1], [0.5, 0.9]]),
        ],
    ),
    (
        NodeKind::MeshFaceCircles,
        &[
            Part::Line(&[[0.15, 0.8], [0.85, 0.8], [0.5, 0.25], [0.15, 0.8]]),
            Part::Ring([0.5, 0.55, 0.4]),
        ],
    ),
    (
        NodeKind::MeshTriangle,
        &[
            Part::Line(&[[0.15, 0.85], [0.85, 0.85], [0.5, 0.15], [0.15, 0.85]]),
            Part::Dot([0.15, 0.85]),
            Part::Dot([0.85, 0.85]),
            Part::Dot([0.5, 0.15]),
        ],
    ),
    (
        NodeKind::MeshQuad,
        &[
            Part::Line(&[
                [0.15, 0.85],
                [0.85, 0.85],
                [0.85, 0.15],
                [0.15, 0.15],
                [0.15, 0.85],
            ]),
            Part::Line(&[[0.15, 0.85], [0.85, 0.15]]),
        ],
    ),
    (
        NodeKind::MeshBoundaryLoops,
        &[
            Part::Line(&[
                [0.15, 0.5],
                [0.35, 0.18],
                [0.8, 0.28],
                [0.85, 0.75],
                [0.35, 0.85],
                [0.15, 0.5],
            ]),
            Part::Dot([0.35, 0.18]),
            Part::Dot([0.85, 0.75]),
        ],
    ),
    (
        NodeKind::MeshIslands,
        &[
            Part::Line(&[[0.08, 0.72], [0.27, 0.22], [0.45, 0.72], [0.08, 0.72]]),
            Part::Line(&[[0.55, 0.72], [0.73, 0.22], [0.92, 0.72], [0.55, 0.72]]),
        ],
    ),
    (
        NodeKind::MeshMinThickness,
        &[
            Part::Line(&[[0.1, 0.3], [0.9, 0.3]]),
            Part::Line(&[[0.1, 0.46], [0.9, 0.46]]),
            Part::Line(&[[0.5, 0.3], [0.5, 0.46]]),
            Part::Dot([0.5, 0.38]),
            Part::Line(&[[0.1, 0.7], [0.9, 0.7]]),
        ],
    ),
    (
        NodeKind::MeshTopologyStats,
        &[
            Part::Line(&[[0.12, 0.78], [0.5, 0.14], [0.88, 0.78], [0.12, 0.78]]),
            Part::Dot([0.12, 0.78]),
            Part::Dot([0.5, 0.14]),
            Part::Dot([0.88, 0.78]),
        ],
    ),
    (
        NodeKind::FlowMesh,
        &[
            Part::Line(&[[0.08, 0.78], [0.92, 0.78]]),
            Part::Line(&[[0.1, 0.32], [0.5, 0.12], [0.9, 0.36]]),
            Part::Line(&[[0.3, 0.6], [0.42, 0.45], [0.54, 0.6], [0.3, 0.6]]),
            Part::Dot([0.08, 0.78]),
        ],
    ),
    (
        NodeKind::FlowCurve,
        &[
            Part::Line(&[[0.08, 0.78], [0.92, 0.78]]),
            Part::Line(&[[0.1, 0.32], [0.5, 0.12], [0.9, 0.36]]),
            Part::Line(&[[0.18, 0.62], [0.36, 0.5], [0.54, 0.62], [0.72, 0.5]]),
        ],
    ),
    (
        NodeKind::PullCurveToMesh,
        &[
            Part::Line(&[[0.08, 0.82], [0.5, 0.7], [0.92, 0.82]]),
            Part::Line(&[[0.1, 0.25], [0.5, 0.18], [0.9, 0.28]]),
            Part::Line(&[[0.5, 0.3], [0.5, 0.6]]),
            Part::Dot([0.5, 0.66]),
        ],
    ),
    // A solid corner in section. The same two endpoints are joined by
    // a quarter circle for a fillet or a single flat cut for a chamfer.
    (
        NodeKind::ExactFillet,
        &[Part::Line(&[
            [0.06, 0.06],
            [0.22, 0.06],
            [0.36, 0.074],
            [0.496, 0.115],
            [0.62, 0.181],
            [0.729, 0.271],
            [0.819, 0.38],
            [0.885, 0.504],
            [0.926, 0.64],
            [0.94, 0.78],
            [0.94, 0.94],
            [0.06, 0.94],
            [0.06, 0.06],
        ])],
    ),
    (
        NodeKind::ExactChamfer,
        &[Part::Line(&[
            [0.06, 0.06],
            [0.22, 0.06],
            [0.94, 0.78],
            [0.94, 0.94],
            [0.06, 0.94],
            [0.06, 0.06],
        ])],
    ),
    // Right-angle examples at the default settings. Mark one setback
    // and its 45° angle, or dimension the 1:2 setbacks independently.
    (
        NodeKind::ExactChamferAngle,
        &[
            Part::Line(&[[0.05, 0.14], [0.2, 0.14], [0.86, 0.8], [0.86, 0.95]]),
            Part::Line(&[[0.2, 0.14], [0.86, 0.14]]),
            Part::Line(&[
                [0.645, 0.14],
                [0.6395, 0.2096],
                [0.6232, 0.2775],
                [0.5965, 0.342],
                [0.56, 0.4016],
                [0.5147, 0.4547],
            ]),
            Part::Dot([0.2, 0.14]),
            Part::Dot([0.86, 0.14]),
        ],
    ),
    (
        NodeKind::ExactChamferUnequal,
        &[
            Part::Line(&[[0.09, 0.3], [0.26, 0.3], [0.51, 0.8], [0.51, 0.95]]),
            Part::Line(&[[0.26, 0.065], [0.51, 0.065]]),
            Part::Line(&[[0.81, 0.3], [0.81, 0.8]]),
            Part::Dot([0.26, 0.065]),
            Part::Dot([0.51, 0.065]),
            Part::Dot([0.81, 0.3]),
            Part::Dot([0.81, 0.8]),
        ],
    ),
    // One edge: the rounded sections grow in the default 2:4:6
    // radius ratio. Per-edge radii: mark two separate corners, each
    // with its own constant radius.
    (
        NodeKind::ExactFilletVariable,
        &[
            Part::Line(&[
                [0.1, 0.36],
                [0.1315, 0.401],
                [0.1512, 0.4488],
                [0.158, 0.5],
                [0.1512, 0.5512],
                [0.1315, 0.599],
                [0.1, 0.64],
                [0.74, 0.92],
                [0.8344, 0.797],
                [0.8937, 0.6537],
                [0.914, 0.5],
                [0.8937, 0.3463],
                [0.8344, 0.203],
                [0.74, 0.08],
                [0.1, 0.36],
            ]),
            Part::Line(&[
                [0.42, 0.22],
                [0.4829, 0.302],
                [0.5225, 0.3975],
                [0.536, 0.5],
                [0.5225, 0.6025],
                [0.4829, 0.698],
                [0.42, 0.78],
            ]),
        ],
    ),
    (
        NodeKind::ExactFilletEach,
        &[
            Part::Line(&[
                [0.06, 0.64],
                [0.06, 0.32],
                [0.0675, 0.2631],
                [0.0895, 0.21],
                [0.1244, 0.1644],
                [0.17, 0.1295],
                [0.2231, 0.1075],
                [0.28, 0.1],
                [0.62, 0.1],
            ]),
            Part::Line(&[
                [0.94, 0.36],
                [0.94, 0.48],
                [0.9257, 0.5887],
                [0.8837, 0.69],
                [0.817, 0.777],
                [0.73, 0.8437],
                [0.6287, 0.8857],
                [0.52, 0.9],
                [0.38, 0.9],
            ]),
            Part::Dot([0.1244, 0.1644]),
            Part::Dot([0.817, 0.777]),
        ],
    ),
    // Right-angle sections: three normal teeth show curvature on the
    // G2 quintic. Dimension the circular fillet with its contact chord,
    // shifted off the arc so the endpoints stay clear on small tiles.
    (
        NodeKind::ExactFilletG2,
        &[
            Part::Line(&[
                [0.1, 0.1],
                [0.2664, 0.1046],
                [0.4289, 0.132],
                [0.5796, 0.1938],
                [0.7083, 0.2917],
                [0.8062, 0.4204],
                [0.868, 0.5711],
                [0.8954, 0.7336],
                [0.9, 0.9],
            ]),
            Part::Line(&[[0.2664, 0.1046], [0.2425, 0.4053]]),
            Part::Line(&[[0.7083, 0.2917], [0.2982, 0.7018]]),
            Part::Line(&[[0.8954, 0.7336], [0.5947, 0.7575]]),
        ],
    ),
    (
        NodeKind::ExactFilletChord,
        &[
            Part::Line(&[
                [0.3, 0.06],
                [0.4249, 0.0723],
                [0.5449, 0.1087],
                [0.6556, 0.1679],
                [0.7525, 0.2475],
                [0.8321, 0.3444],
                [0.8913, 0.4551],
                [0.9277, 0.5751],
                [0.94, 0.7],
            ]),
            Part::Line(&[[0.09, 0.27], [0.73, 0.91]]),
            Part::Dot([0.09, 0.27]),
            Part::Dot([0.73, 0.91]),
        ],
    ),
    // Concentric profiles in section. Offset moves along the normal;
    // thickness joins the profiles at both ends to enclose material.
    (
        NodeKind::ExactOffsetSurface,
        &[
            Part::Line(&[
                [0.06, 0.06],
                [0.09, 0.288],
                [0.178, 0.5],
                [0.318, 0.682],
                [0.5, 0.822],
                [0.712, 0.91],
                [0.94, 0.94],
            ]),
            Part::Line(&[
                [0.74, 0.06],
                [0.755, 0.137],
                [0.799, 0.201],
                [0.863, 0.245],
                [0.94, 0.26],
            ]),
            Part::Line(&[[0.414, 0.375], [0.625, 0.375], [0.625, 0.586]]),
        ],
    ),
    (
        NodeKind::ExactThicken,
        &[Part::Line(&[
            [0.06, 0.06],
            [0.09, 0.288],
            [0.178, 0.5],
            [0.318, 0.682],
            [0.5, 0.822],
            [0.712, 0.91],
            [0.94, 0.94],
            [0.94, 0.58],
            [0.805, 0.562],
            [0.68, 0.51],
            [0.572, 0.428],
            [0.49, 0.32],
            [0.438, 0.195],
            [0.42, 0.06],
            [0.06, 0.06],
        ])],
    ),
    // The same normal arrow, but moving a face rebuilds the solid's
    // side walls. Offsetting a selected face returns just a sheet.
    (
        NodeKind::ExactMoveFaceNormal,
        &[
            Part::Line(&[
                [0.06, 0.62],
                [0.38, 0.40],
                [0.94, 0.40],
                [0.94, 0.72],
                [0.62, 0.94],
                [0.06, 0.94],
                [0.06, 0.62],
            ]),
            Part::Line(&[[0.06, 0.62], [0.62, 0.62], [0.94, 0.40]]),
            Part::Line(&[[0.62, 0.62], [0.62, 0.94]]),
            Part::Line(&[[0.50, 0.40], [0.50, 0.04]]),
            Part::Line(&[[0.34, 0.20], [0.50, 0.04], [0.66, 0.20]]),
        ],
    ),
    (
        NodeKind::ExactOffsetSelectedSurface,
        &[
            Part::Line(&[
                [0.06, 0.94],
                [0.30, 0.40],
                [0.94, 0.40],
                [0.70, 0.94],
                [0.06, 0.94],
            ]),
            Part::Line(&[[0.50, 0.40], [0.50, 0.04]]),
            Part::Line(&[[0.34, 0.20], [0.50, 0.04], [0.66, 0.20]]),
        ],
    ),
    // Edge indices mark the midpoints, not the vertices. Neighbors
    // mark the interiors of two faces sharing a complete edge.
    (
        NodeKind::ExactBrepFaceEdges,
        &[
            Part::Line(&[
                [0.1, 0.26],
                [0.76, 0.1],
                [0.9, 0.74],
                [0.24, 0.9],
                [0.1, 0.26],
            ]),
            Part::Dot([0.43, 0.18]),
            Part::Dot([0.83, 0.42]),
            Part::Dot([0.57, 0.82]),
            Part::Dot([0.17, 0.58]),
        ],
    ),
    (
        NodeKind::ExactBrepFaceNeighbors,
        &[
            Part::Line(&[
                [0.03, 0.20],
                [0.50, 0.06],
                [0.97, 0.20],
                [0.97, 0.94],
                [0.50, 0.80],
                [0.03, 0.94],
                [0.03, 0.20],
            ]),
            Part::Line(&[[0.5, 0.06], [0.5, 0.8]]),
            Part::Dot([0.265, 0.5]),
            Part::Dot([0.735, 0.5]),
        ],
    ),
    // Section views: lift the cap away to leave an opening, or join
    // the two sides with a continuous edge and a pair of repair marks.
    (
        NodeKind::ExactRemoveFace,
        &[
            Part::Line(&[
                [0.26, 0.40],
                [0.06, 0.40],
                [0.06, 0.92],
                [0.94, 0.92],
                [0.94, 0.40],
                [0.74, 0.40],
            ]),
            Part::Line(&[[0.26, 0.16], [0.74, 0.06]]),
        ],
    ),
    (
        NodeKind::ExactDeleteFace,
        &[
            Part::Line(&[
                [0.06, 0.40],
                [0.94, 0.40],
                [0.94, 0.92],
                [0.06, 0.92],
                [0.06, 0.40],
            ]),
            Part::Line(&[[0.42, 0.15], [0.31, 0.58]]),
            Part::Line(&[[0.69, 0.15], [0.58, 0.58]]),
        ],
    ),
    (
        NodeKind::ExactTrimByFace,
        &[
            // A sheet, a cut across it, and the point that picks the kept side.
            Part::Line(&[
                [0.12, 0.28],
                [0.72, 0.12],
                [0.88, 0.62],
                [0.28, 0.78],
                [0.12, 0.28],
            ]),
            Part::Line(&[[0.42, 0.14], [0.56, 0.76]]),
            Part::Dot([0.69, 0.45]),
        ],
    ),
    // Section views with the same rounded base. Shell shows its
    // default top opening and a constant wall; the cap spans the rim.
    (
        NodeKind::ExactShell,
        &[Part::Line(&[
            [0.04, 0.17],
            [0.04, 0.63],
            [0.0636, 0.74863],
            [0.1308, 0.8492],
            [0.23137, 0.9164],
            [0.35, 0.94],
            [0.65, 0.94],
            [0.76863, 0.9164],
            [0.8692, 0.8492],
            [0.9364, 0.74863],
            [0.96, 0.63],
            [0.96, 0.17],
            [0.705, 0.17],
            [0.705, 0.63],
            [0.70081, 0.65105],
            [0.68889, 0.66889],
            [0.67105, 0.68081],
            [0.65, 0.685],
            [0.35, 0.685],
            [0.32895, 0.68081],
            [0.31111, 0.66889],
            [0.29919, 0.65105],
            [0.295, 0.63],
            [0.295, 0.17],
            [0.04, 0.17],
        ])],
    ),
    (
        NodeKind::ExactCapHoles,
        &[
            Part::Line(&[
                [0.04, 0.49],
                [0.04, 0.63],
                [0.0636, 0.74863],
                [0.1308, 0.8492],
                [0.23137, 0.9164],
                [0.35, 0.94],
                [0.65, 0.94],
                [0.76863, 0.9164],
                [0.8692, 0.8492],
                [0.9364, 0.74863],
                [0.96, 0.63],
                [0.96, 0.49],
                [0.04, 0.49],
            ]),
            Part::Line(&[[0.5, 0.04], [0.5, 0.28]]),
            Part::Line(&[[0.28, 0.14], [0.5, 0.28], [0.72, 0.14]]),
        ],
    ),
    (
        NodeKind::ExactShellMulti,
        &[
            // A hollow box seen in section: the outer wall and the inner cavity.
            Part::Line(&[
                [0.14, 0.14],
                [0.86, 0.14],
                [0.86, 0.86],
                [0.14, 0.86],
                [0.14, 0.14],
            ]),
            Part::Line(&[
                [0.32, 0.32],
                [0.68, 0.32],
                [0.68, 0.68],
                [0.32, 0.68],
                [0.32, 0.32],
            ]),
        ],
    ),
    (
        NodeKind::ExactMutualTrim,
        &[
            // Two sheets crossing at a right angle, with the cut line where they meet.
            Part::Line(&[
                [0.08, 0.36],
                [0.5, 0.18],
                [0.92, 0.36],
                [0.5, 0.54],
                [0.08, 0.36],
            ]),
            Part::Line(&[
                [0.36, 0.08],
                [0.52, 0.5],
                [0.36, 0.92],
                [0.2, 0.5],
                [0.36, 0.08],
            ]),
            Part::Line(&[[0.24, 0.29], [0.48, 0.44], [0.44, 0.71]]),
        ],
    ),
    (
        NodeKind::ExactTrimRegions,
        &[
            // A sheet split by a cut, both pieces kept, and a dot on each kept region.
            Part::Line(&[
                [0.12, 0.24],
                [0.46, 0.14],
                [0.46, 0.86],
                [0.12, 0.76],
                [0.12, 0.24],
            ]),
            Part::Line(&[
                [0.54, 0.14],
                [0.88, 0.24],
                [0.88, 0.76],
                [0.54, 0.86],
                [0.54, 0.14],
            ]),
            Part::Line(&[[0.5, 0.1], [0.5, 0.9]]),
            Part::Dot([0.3, 0.5]),
            Part::Dot([0.7, 0.5]),
        ],
    ),
    (
        NodeKind::ExactTrimByCurve,
        &[
            // A sheet, a curved cut across it, and the dot that picks the kept side.
            Part::Line(&[
                [0.12, 0.24],
                [0.42, 0.14],
                [0.72, 0.2],
                [0.88, 0.46],
                [0.8, 0.76],
                [0.48, 0.86],
                [0.18, 0.76],
                [0.12, 0.24],
            ]),
            Part::Line(&[
                [0.66, 0.12],
                [0.58, 0.32],
                [0.44, 0.48],
                [0.42, 0.68],
                [0.52, 0.9],
            ]),
            Part::Dot([0.28, 0.48]),
        ],
    ),
    (
        NodeKind::Weave,
        &[
            // Warp threads and two weft ribbons crossing them.
            Part::Line(&[[0.2, 0.1], [0.2, 0.9]]),
            Part::Line(&[[0.5, 0.1], [0.5, 0.9]]),
            Part::Line(&[[0.8, 0.1], [0.8, 0.9]]),
            Part::Line(&[[0.1, 0.32], [0.9, 0.32]]),
            Part::Line(&[[0.1, 0.68], [0.9, 0.68]]),
        ],
    ),
    // Poles and tangent handles identify the curve; the larger isolated eye is a weight.
    (
        NodeKind::CurveNurbs,
        &[
            Part::Line(&[
                [0.05, 0.85],
                [0.13, 0.64],
                [0.26, 0.49],
                [0.38, 0.44],
                [0.6, 0.42],
                [0.76, 0.34],
                [0.87, 0.22],
                [0.95, 0.06],
            ]),
            Part::Line(&[[0.05, 0.85], [0.2, 0.13]]),
            Part::Line(&[[0.95, 0.06], [0.79, 0.79]]),
            Part::Dot([0.2, 0.13]),
            Part::Dot([0.79, 0.79]),
        ],
    ),
    (
        NodeKind::CurveWeightedNurbs,
        &[
            Part::Line(&[
                [0.05, 0.92],
                [0.13, 0.71],
                [0.25, 0.6],
                [0.42, 0.53],
                [0.57, 0.52],
                [0.76, 0.56],
                [0.95, 0.69],
            ]),
            Part::Ring([0.25, 0.2, 0.13]),
            Part::Dot([0.05, 0.92]),
            Part::Dot([0.95, 0.69]),
        ],
    ),
    // Both return points. Replace one of the two curves with a sheet
    // and hide the part of the other curve behind it.
    (
        NodeKind::ExactCurveCurve,
        &[
            Part::Line(&[
                [0.56, 0.04],
                [0.64, 0.13],
                [0.65, 0.24],
                [0.6, 0.37],
                [0.5, 0.5],
                [0.4, 0.63],
                [0.35, 0.76],
                [0.36, 0.87],
                [0.44, 0.96],
            ]),
            Part::Line(&[
                [0.06, 0.14],
                [0.13, 0.26],
                [0.23, 0.37],
                [0.36, 0.45],
                [0.5, 0.5],
                [0.64, 0.52],
                [0.76, 0.51],
                [0.86, 0.47],
                [0.95, 0.4],
            ]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    (
        NodeKind::ExactCurveBrep,
        &[
            Part::Line(&[
                [0.2, 0.24],
                [0.95, 0.24],
                [0.8, 0.76],
                [0.05, 0.76],
                [0.2, 0.24],
            ]),
            Part::Line(&[
                [0.56, 0.04],
                [0.64, 0.13],
                [0.65, 0.24],
                [0.6, 0.37],
                [0.5, 0.5],
            ]),
            Part::Line(&[[0.35, 0.76], [0.36, 0.87], [0.44, 0.96]]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    (
        NodeKind::ExactBlendCurve,
        &[
            Part::Line(&[
                [0.04, 0.76],
                [0.17, 0.76],
                [0.26, 0.72],
                [0.34, 0.56],
                [0.4, 0.35],
                [0.48, 0.25],
                [0.59, 0.21],
                [0.72, 0.21],
                [0.95, 0.21],
            ]),
            Part::Line(&[[0.17, 0.58], [0.17, 0.91]]),
            Part::Line(&[[0.8, 0.06], [0.8, 0.39]]),
        ],
    ),
    (
        NodeKind::ExactMatchCurve,
        &[
            Part::Line(&[
                [0.04, 0.83],
                [0.16, 0.79],
                [0.26, 0.69],
                [0.34, 0.48],
                [0.43, 0.36],
                [0.54, 0.32],
            ]),
            Part::Line(&[[0.41, 0.17], [0.56, 0.32], [0.41, 0.47]]),
            Part::Ring([0.83, 0.32, 0.12]),
        ],
    ),
    (
        NodeKind::ExactContinuity,
        &[
            Part::Line(&[
                [0.05, 0.83],
                [0.2, 0.71],
                [0.35, 0.65],
                [0.49, 0.63],
                [0.65, 0.65],
                [0.8, 0.71],
                [0.95, 0.83],
            ]),
            Part::Line(&[[0.29, 0.25], [0.43, 0.4], [0.72, 0.09]]),
            Part::Dot([0.49, 0.63]),
        ],
    ),
    (
        NodeKind::ExactCurvatureComb,
        &[
            Part::Line(&[
                [0.04, 0.85],
                [0.22, 0.67],
                [0.43, 0.57],
                [0.65, 0.54],
                [0.94, 0.58],
            ]),
            Part::Line(&[[0.22, 0.67], [0.09, 0.48]]),
            Part::Line(&[[0.43, 0.57], [0.33, 0.22]]),
            Part::Line(&[[0.65, 0.54], [0.65, 0.07]]),
            Part::Line(&[[0.89, 0.57], [0.96, 0.24]]),
        ],
    ),
    // Sheets have two rails. The curved pole net, stacked sections, and crossing
    // guides distinguish construction from a narrow bridge and a moving edge.
    (
        NodeKind::NurbsPanel,
        &[
            Part::Line(&[
                [0.06, 0.32],
                [0.3, 0.22],
                [0.56, 0.2],
                [0.94, 0.07],
                [0.84, 0.65],
                [0.54, 0.81],
                [0.32, 0.81],
                [0.06, 0.93],
                [0.06, 0.32],
            ]),
            Part::Line(&[[0.06, 0.62], [0.3, 0.51], [0.56, 0.51], [0.89, 0.37]]),
            Part::Line(&[[0.45, 0.21], [0.48, 0.51], [0.51, 0.81]]),
            Part::Dot([0.48, 0.51]),
        ],
    ),
    (
        NodeKind::ExactLoftSurface,
        &[
            Part::Line(&[
                [0.04, 0.19],
                [0.24, 0.29],
                [0.47, 0.33],
                [0.72, 0.29],
                [0.95, 0.19],
            ]),
            Part::Line(&[
                [0.04, 0.19],
                [0.19, 0.76],
                [0.38, 0.83],
                [0.6, 0.83],
                [0.8, 0.76],
                [0.95, 0.19],
            ]),
            Part::Line(&[
                [0.11, 0.48],
                [0.32, 0.55],
                [0.52, 0.57],
                [0.73, 0.54],
                [0.87, 0.48],
            ]),
        ],
    ),
    // Same closed profile, one or two guides. Keep the right side open
    // so the rails can still be counted without a label.
    (
        NodeKind::ExactSweep1,
        &[
            Part::Ring([0.25, 0.62, 0.19]),
            Part::Line(&[
                [0.44, 0.62],
                [0.56, 0.61],
                [0.69, 0.55],
                [0.81, 0.43],
                [0.89, 0.28],
                [0.95, 0.11],
            ]),
        ],
    ),
    (
        NodeKind::ExactSweep2,
        &[
            Part::Ring([0.25, 0.62, 0.19]),
            Part::Line(&[
                [0.25, 0.43],
                [0.45, 0.42],
                [0.62, 0.37],
                [0.77, 0.28],
                [0.93, 0.09],
            ]),
            Part::Line(&[
                [0.25, 0.81],
                [0.47, 0.81],
                [0.65, 0.79],
                [0.81, 0.74],
                [0.95, 0.64],
            ]),
        ],
    ),
    (
        NodeKind::ExactNetworkSurface,
        &[
            Part::Line(&[[0.04, 0.42], [0.34, 0.31], [0.65, 0.34], [0.95, 0.19]]),
            Part::Line(&[[0.04, 0.79], [0.34, 0.69], [0.65, 0.71], [0.95, 0.57]]),
            Part::Line(&[[0.33, 0.05], [0.34, 0.31], [0.34, 0.69], [0.29, 0.95]]),
            Part::Line(&[[0.71, 0.07], [0.65, 0.34], [0.65, 0.71], [0.58, 0.93]]),
        ],
    ),
    (
        NodeKind::ExactBlendSurface,
        &[
            Part::Line(&[
                [0.04, 0.48],
                [0.25, 0.48],
                [0.37, 0.42],
                [0.49, 0.22],
                [0.61, 0.14],
                [0.74, 0.13],
                [0.94, 0.13],
                [0.94, 0.52],
                [0.74, 0.52],
                [0.61, 0.56],
                [0.49, 0.74],
                [0.37, 0.85],
                [0.25, 0.87],
                [0.04, 0.87],
                [0.04, 0.48],
            ]),
            Part::Line(&[[0.25, 0.48], [0.25, 0.87]]),
            Part::Line(&[[0.74, 0.13], [0.74, 0.52]]),
        ],
    ),
    (
        NodeKind::ExactMatchSurface,
        &[
            Part::Line(&[[0.04, 0.22], [0.25, 0.1], [0.47, 0.15]]),
            Part::Line(&[[0.47, 0.89], [0.25, 0.84], [0.04, 0.94], [0.04, 0.22]]),
            Part::Line(&[[0.26, 0.51], [0.69, 0.51]]),
            Part::Line(&[[0.51, 0.33], [0.69, 0.51], [0.51, 0.69]]),
            Part::Line(&[[0.92, 0.08], [0.92, 0.92]]),
        ],
    ),
    (
        NodeKind::ExactStitch,
        &[
            Part::Line(&[[0.07, 0.14], [0.07, 0.86]]),
            Part::Line(&[[0.93, 0.14], [0.93, 0.86]]),
            Part::Line(&[
                [0.3, 0.06],
                [0.7, 0.28],
                [0.3, 0.5],
                [0.7, 0.72],
                [0.3, 0.94],
            ]),
            Part::Dot([0.3, 0.06]),
            Part::Dot([0.3, 0.94]),
        ],
    ),
    // A magnified joint, nested levels and reflected stripes are different analyses.
    (
        NodeKind::ExactSeamReport,
        &[
            Part::Ring([0.41, 0.4, 0.34]),
            Part::Line(&[[0.65, 0.64], [0.94, 0.93]]),
            Part::Line(&[[0.2, 0.52], [0.37, 0.52], [0.37, 0.29], [0.61, 0.29]]),
        ],
    ),
    (
        NodeKind::ExactCurvatureMap,
        &[
            Part::Line(&[
                [0.09, 0.54],
                [0.18, 0.29],
                [0.51, 0.12],
                [0.75, 0.09],
                [0.91, 0.23],
                [0.91, 0.48],
                [0.75, 0.72],
                [0.41, 0.88],
                [0.19, 0.84],
                [0.09, 0.7],
                [0.09, 0.54],
            ]),
            Part::Line(&[
                [0.31, 0.56],
                [0.4, 0.39],
                [0.63, 0.31],
                [0.7, 0.42],
                [0.59, 0.57],
                [0.39, 0.66],
                [0.31, 0.56],
            ]),
        ],
    ),
    (
        NodeKind::ExactZebra,
        &[
            Part::Line(&[
                [0.04, 0.36],
                [0.18, 0.19],
                [0.3, 0.15],
                [0.45, 0.2],
                [0.61, 0.3],
                [0.77, 0.32],
                [0.95, 0.18],
            ]),
            Part::Line(&[
                [0.04, 0.61],
                [0.18, 0.44],
                [0.3, 0.4],
                [0.45, 0.45],
                [0.61, 0.55],
                [0.77, 0.57],
                [0.95, 0.43],
            ]),
            Part::Line(&[
                [0.04, 0.86],
                [0.18, 0.69],
                [0.3, 0.65],
                [0.45, 0.7],
                [0.61, 0.8],
                [0.77, 0.82],
                [0.95, 0.68],
            ]),
        ],
    ),
    // The circular Booleans show the surviving silhouette. Box-only operations
    // use squared footprints and keep their axis-aligned rectangular result.
    (
        NodeKind::ExactUnion,
        &[
            Part::Line(&[
                [0.5, 0.23],
                [0.64, 0.13],
                [0.79, 0.16],
                [0.9, 0.28],
                [0.95, 0.5],
                [0.9, 0.72],
                [0.79, 0.84],
                [0.64, 0.87],
                [0.5, 0.77],
                [0.36, 0.87],
                [0.21, 0.84],
                [0.1, 0.72],
                [0.05, 0.5],
                [0.1, 0.28],
                [0.21, 0.16],
                [0.36, 0.13],
                [0.5, 0.23],
            ]),
            Part::Line(&[[0.37, 0.5], [0.63, 0.5]]),
            Part::Line(&[[0.5, 0.37], [0.5, 0.63]]),
        ],
    ),
    (
        NodeKind::ExactDifference,
        &[
            Part::Line(&[
                [0.67, 0.1],
                [0.43, 0.09],
                [0.23, 0.18],
                [0.11, 0.36],
                [0.1, 0.6],
                [0.22, 0.8],
                [0.43, 0.91],
                [0.67, 0.9],
                [0.5, 0.75],
                [0.44, 0.54],
                [0.48, 0.32],
                [0.67, 0.1],
            ]),
            Part::Line(&[[0.67, 0.5], [0.95, 0.5]]),
        ],
    ),
    (
        NodeKind::ExactIntersection,
        &[
            Part::Line(&[
                [0.5, 0.06],
                [0.69, 0.24],
                [0.76, 0.49],
                [0.7, 0.74],
                [0.5, 0.94],
                [0.3, 0.74],
                [0.24, 0.49],
                [0.31, 0.24],
                [0.5, 0.06],
            ]),
            Part::Line(&[[0.27, 0.62], [0.65, 0.22]]),
            Part::Line(&[[0.37, 0.81], [0.74, 0.43]]),
        ],
    ),
    (
        NodeKind::BrepUnion,
        &[
            Part::Line(&[
                [0.06, 0.17],
                [0.94, 0.17],
                [0.94, 0.83],
                [0.06, 0.83],
                [0.06, 0.17],
            ]),
            Part::Line(&[[0.34, 0.5], [0.66, 0.5]]),
            Part::Line(&[[0.5, 0.34], [0.5, 0.66]]),
        ],
    ),
    (
        NodeKind::BrepDifference,
        &[
            Part::Line(&[
                [0.06, 0.17],
                [0.48, 0.17],
                [0.48, 0.83],
                [0.06, 0.83],
                [0.06, 0.17],
            ]),
            Part::Line(&[[0.67, 0.5], [0.94, 0.5]]),
        ],
    ),
    (
        NodeKind::BrepIntersection,
        &[
            Part::Line(&[
                [0.29, 0.29],
                [0.71, 0.29],
                [0.71, 0.71],
                [0.29, 0.71],
                [0.29, 0.29],
            ]),
            Part::Line(&[[0.06, 0.5], [0.06, 0.06], [0.5, 0.06]]),
            Part::Line(&[[0.94, 0.5], [0.94, 0.94], [0.5, 0.94]]),
        ],
    ),
    // Keep the first surface tools legible even before their labels fit.
    (
        NodeKind::PlaneSurface,
        &[Part::Line(&[
            [0.05, 0.6],
            [0.42, 0.21],
            [0.95, 0.36],
            [0.58, 0.75],
            [0.05, 0.6],
        ])],
    ),
    (
        NodeKind::BilinearSurface,
        &[
            Part::Line(&[
                [0.12, 0.16],
                [0.8, 0.32],
                [0.9, 0.68],
                [0.19, 0.89],
                [0.12, 0.16],
            ]),
            Part::Dot([0.12, 0.16]),
            Part::Dot([0.8, 0.32]),
            Part::Dot([0.9, 0.68]),
            Part::Dot([0.19, 0.89]),
        ],
    ),
    (
        NodeKind::CylinderSurface,
        &[Part::Line(&[
            [0.17, 0.22],
            [0.25, 0.13],
            [0.5, 0.09],
            [0.75, 0.13],
            [0.83, 0.22],
            [0.75, 0.31],
            [0.5, 0.35],
            [0.25, 0.31],
            [0.17, 0.22],
            [0.17, 0.78],
            [0.25, 0.87],
            [0.5, 0.91],
            [0.75, 0.87],
            [0.83, 0.78],
            [0.83, 0.22],
        ])],
    ),
    (
        NodeKind::FrustumSurface,
        &[Part::Line(&[
            [0.33, 0.2],
            [0.39, 0.12],
            [0.5, 0.1],
            [0.61, 0.12],
            [0.67, 0.2],
            [0.61, 0.28],
            [0.5, 0.3],
            [0.39, 0.28],
            [0.33, 0.2],
            [0.05, 0.76],
            [0.19, 0.86],
            [0.5, 0.91],
            [0.81, 0.86],
            [0.95, 0.76],
            [0.67, 0.2],
        ])],
    ),
    (
        NodeKind::SphereSurface,
        &[
            Part::Ring([0.5, 0.5, 0.43]),
            Part::Line(&[
                [0.08, 0.46],
                [0.26, 0.58],
                [0.51, 0.62],
                [0.75, 0.58],
                [0.92, 0.46],
            ]),
            Part::Line(&[
                [0.47, 0.07],
                [0.32, 0.26],
                [0.28, 0.46],
                [0.33, 0.7],
                [0.49, 0.93],
            ]),
        ],
    ),
    // A horizontal datum and height tick versus a slanted section and
    // its perpendicular normal. Keep both recognizable without color.
    (
        NodeKind::ExactTrimPlane,
        &[
            Part::Line(&[[0.04, 0.46], [0.96, 0.46]]),
            Part::Line(&[[0.2, 0.46], [0.2, 0.9], [0.8, 0.9], [0.8, 0.46]]),
            Part::Line(&[[0.5, 0.46], [0.5, 0.1]]),
            Part::Line(&[[0.33, 0.1], [0.67, 0.1]]),
        ],
    ),
    (
        NodeKind::ExactTrimByPlane,
        &[
            Part::Line(&[[0.04, 0.83], [0.96, 0.14]]),
            Part::Line(&[[0.24, 0.68], [0.24, 0.92], [0.8, 0.92], [0.8, 0.26]]),
            Part::Line(&[[0.48, 0.5], [0.18, 0.1]]),
            Part::Line(&[[0.19, 0.36], [0.18, 0.1], [0.42, 0.18]]),
        ],
    ),
];

/// Draws the icon of `kind` into `rect`. `category` picks the fallback when the kind has no icon.
pub fn paint(painter: &egui::Painter, rect: Rect, kind: NodeKind, category: &str, color: Color32) {
    let glyph = KIND_GLYPHS
        .iter()
        .find(|(k, _)| *k == kind)
        .map(|(_, g)| *g)
        .or_else(|| crate::node_icons_pm::glyph(kind))
        .or_else(|| {
            CATEGORY_GLYPHS
                .iter()
                .find(|(c, _)| *c == category)
                .map(|(_, g)| *g)
        })
        .unwrap_or(GENERIC);
    draw(painter, rect, glyph, color);
}

/// Melt 3D icon proportions: a 64-unit box with 2.55 outlines, round caps and joins,
/// and a margin of 6 units. Icons carry no text.
const BOX_UNITS: f32 = 64.0;
const OUTLINE_UNITS: f32 = 2.55;
const MARGIN_UNITS: f32 = 6.0;

/// Outline width in pixels for an icon drawn in a square of `box_px`.
pub(crate) fn outline_width(box_px: f32) -> f32 {
    (box_px * OUTLINE_UNITS / BOX_UNITS).max(1.2)
}

pub(crate) fn draw(painter: &egui::Painter, rect: Rect, glyph: Glyph, color: Color32) {
    let inner = rect.shrink(rect.width() * MARGIN_UNITS / BOX_UNITS);
    let at = |p: [f32; 2]| {
        Pos2::new(
            inner.left() + p[0] * inner.width(),
            inner.top() + p[1] * inner.height(),
        )
    };
    let width = outline_width(rect.width());
    let stroke = Stroke::new(width, color);
    let unit = inner.width();
    for part in glyph {
        match *part {
            Part::Line(points) => {
                painter.line(points.iter().map(|p| at(*p)).collect(), stroke);
                // Round caps and joins.
                for p in points {
                    painter.circle_filled(at(*p), width / 2.0, color);
                }
            }
            Part::Dot(p) => {
                painter.circle_filled(at(p), (unit * 0.075).max(width * 0.8), color);
            }
            Part::Ring(c) => {
                painter.circle_stroke(at([c[0], c[1]]), c[2] * unit, stroke);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_shelf_arrows_match_the_svg_and_point_in_opposite_directions() {
        let sheet = include_str!("../assets/ui/step-transfer.svg");
        let ctx = egui::Context::default();
        for (kind, down) in [
            (NodeKind::ExactStepImport, true),
            (NodeKind::ExactStepExport, false),
        ] {
            let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(26.));
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                paint(
                    &ctx.debug_painter(),
                    rect,
                    kind,
                    kind.spec().category,
                    Color32::WHITE,
                );
            });
            let (_, tail) = sheet.split_once(kind.spec().label).unwrap();
            let (icon, _) = tail.split_once("</g>").unwrap();
            let mut arrow = None;
            for s in output.shapes {
                if let egui::Shape::Path(line) = s.shape {
                    let points = line
                        .points
                        .iter()
                        .map(|p| format!("{:.5},{:.5}", p.x, p.y))
                        .collect::<Vec<_>>()
                        .join(" ");
                    assert!(icon.contains(&points), "{kind:?}: {points}");
                    if let [a, tip, b] = line.points.as_slice() {
                        assert!(a.x < tip.x && tip.x < b.x && a.y == b.y);
                        arrow = Some(tip.y > a.y);
                    }
                }
            }
            assert_eq!(arrow, Some(down), "{kind:?}");
        }
    }

    #[test]
    fn shelf_lines_and_dots_match_their_svg() {
        let chamfers = include_str!("../assets/ui/chamfer-controls.svg");
        let radii = include_str!("../assets/ui/fillet-radii.svg");
        let fillets = include_str!("../assets/ui/fillet-sections.svg");
        let edits = include_str!("../assets/ui/face-edits.svg");
        let domains = include_str!("../assets/ui/surface-domains.svg");
        let trees = include_str!("../assets/ui/tree-combine.svg");
        let sections = include_str!("../assets/ui/shell-cap.svg");
        let intersections = include_str!("../assets/ui/curve-intersections.svg");
        let indices = include_str!("../assets/ui/face-indices.svg");
        let projections = include_str!("../assets/ui/plane-projections.svg");
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(26.));
        for (sheet, kind, counts) in [
            (chamfers, NodeKind::ExactChamferAngle, (3, 2)),
            (chamfers, NodeKind::ExactChamferUnequal, (3, 4)),
            (radii, NodeKind::ExactFilletVariable, (2, 0)),
            (radii, NodeKind::ExactFilletEach, (2, 2)),
            (fillets, NodeKind::ExactFilletG2, (4, 0)),
            (fillets, NodeKind::ExactFilletChord, (2, 2)),
            (edits, NodeKind::ExactMoveFaceNormal, (5, 0)),
            (edits, NodeKind::ExactOffsetSelectedSurface, (3, 0)),
            (domains, NodeKind::SurfaceDomain, (3, 2)),
            (domains, NodeKind::SurfaceDomainV, (3, 2)),
            (trees, NodeKind::MergeTree, (2, 2)),
            (trees, NodeKind::EntwineTree, (2, 2)),
            (sections, NodeKind::ExactShell, (1, 0)),
            (sections, NodeKind::ExactCapHoles, (3, 0)),
            (intersections, NodeKind::ExactCurveCurve, (2, 1)),
            (intersections, NodeKind::ExactCurveBrep, (3, 1)),
            (indices, NodeKind::ExactBrepFaceEdges, (1, 4)),
            (indices, NodeKind::ExactBrepFaceNeighbors, (2, 2)),
            (projections, NodeKind::ProjectPlane, (3, 1)),
            (projections, NodeKind::ProjectAlongPlane, (3, 1)),
        ] {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                paint(
                    &ctx.debug_painter(),
                    rect,
                    kind,
                    kind.spec().category,
                    Color32::WHITE,
                );
            });
            let (_, tail) = sheet.split_once(kind.spec().label).unwrap();
            let (icon, _) = tail.split_once("</g>").unwrap();
            let mut seen = (0, 0);
            for s in output.shapes {
                match s.shape {
                    egui::Shape::Path(line) => {
                        let points = line
                            .points
                            .iter()
                            .map(|p| format!("{:.5},{:.5}", p.x, p.y))
                            .collect::<Vec<_>>()
                            .join(" ");
                        assert!(icon.contains(&points), "{kind:?}: {points}");
                        seen.0 += 1;
                    }
                    // Ignore the round caps added to each polyline vertex.
                    egui::Shape::Circle(dot) if dot.radius > outline_width(rect.width()) / 2. => {
                        let marker = format!(
                            r#"cx="{:.5}" cy="{:.5}" r="{:.5}""#,
                            dot.center.x, dot.center.y, dot.radius
                        );
                        assert!(icon.contains(&marker), "{kind:?}: {marker}");
                        seen.1 += 1;
                    }
                    _ => {}
                }
            }
            assert_eq!(seen, counts, "{kind:?}");
        }
    }

    #[test]
    fn outline_follows_the_64_unit_style_guide() {
        assert!((outline_width(64.0) - 2.55).abs() < 1e-4);
        assert!(outline_width(10.0) >= 1.2);
    }

    #[test]
    fn each_kind_appears_once_and_every_point_stays_in_the_square() {
        let mut seen: Vec<NodeKind> = Vec::new();
        for (kind, glyph) in KIND_GLYPHS {
            assert!(!seen.contains(kind), "icon listed twice");
            seen.push(*kind);
            for part in glyph.iter() {
                let points: Vec<[f32; 2]> = match part {
                    Part::Line(p) => p.to_vec(),
                    Part::Dot(p) => vec![*p],
                    Part::Ring(c) => vec![[c[0], c[1]]],
                };
                for p in points {
                    assert!(p.iter().all(|v| (0.0f32..=1.0f32).contains(v)));
                }
            }
        }
    }

    #[test]
    fn small_sweep_icons_show_the_number_of_guide_rails() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(16.));
        let x = 0.75 * rect.width();
        for (kind, count) in [(NodeKind::ExactSweep1, 1), (NodeKind::ExactSweep2, 2)] {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                paint(
                    &ctx.debug_painter(),
                    rect,
                    kind,
                    kind.spec().category,
                    Color32::WHITE,
                );
            });
            let mut crossings = Vec::new();
            for s in output.shapes {
                if let egui::Shape::Path(line) = s.shape {
                    for pair in line.points.windows(2) {
                        let (a, b) = (pair[0], pair[1]);
                        if (a.x <= x) != (b.x <= x) {
                            crossings.push(a.y + (b.y - a.y) * (x - a.x) / (b.x - a.x));
                        }
                    }
                }
            }
            assert_eq!(crossings.len(), count, "{kind:?}");
            if count == 2 {
                assert!((crossings[0] - crossings[1]).abs() >= outline_width(rect.width()) + 2.);
            }
        }
    }

    #[test]
    fn only_the_repair_icon_closes_the_face_edit_outline() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(16.));
        for (kind, closed) in [
            (NodeKind::ExactRemoveFace, false),
            (NodeKind::ExactDeleteFace, true),
        ] {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                paint(
                    &ctx.debug_painter(),
                    rect,
                    kind,
                    kind.spec().category,
                    Color32::WHITE,
                );
            });
            let has_loop = output.shapes.iter().any(|s| {
                matches!(&s.shape, egui::Shape::Path(line)
                    if line.points.len() > 2 && line.points.first() == line.points.last())
            });
            assert_eq!(has_loop, closed, "{kind:?}");
        }
    }

    #[test]
    fn offset_profiles_stay_open_and_thickness_closes_the_band() {
        for (kind, closed) in [
            (NodeKind::ExactOffsetSurface, false),
            (NodeKind::ExactThicken, true),
        ] {
            let (_, glyph) = KIND_GLYPHS.iter().find(|(k, _)| *k == kind).unwrap();
            let outlines = glyph
                .iter()
                .filter_map(|part| match part {
                    Part::Line(points) if points.len() >= 4 => Some(points),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(outlines.len(), if closed { 1 } else { 2 });
            for points in outlines {
                assert_eq!(points.first() == points.last(), closed, "{kind:?}");
            }
        }
    }

    #[test]
    fn small_fillet_bows_out_beyond_the_flat_chamfer() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(16.));
        // Project onto the outward normal of the 45-degree cut. A mere
        // extra vertex on the same line should not count as a roundover.
        let reach = |kind: NodeKind| {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                paint(
                    &ctx.debug_painter(),
                    rect,
                    kind,
                    kind.spec().category,
                    Color32::WHITE,
                );
            });
            let mut furthest = f32::NEG_INFINITY;
            for s in output.shapes {
                if let egui::Shape::Path(line) = s.shape {
                    for p in line.points {
                        furthest = furthest.max(p.x - p.y);
                    }
                }
            }
            assert!(furthest.is_finite());
            furthest * std::f32::consts::FRAC_1_SQRT_2
        };
        assert!(
            reach(NodeKind::ExactFillet) - reach(NodeKind::ExactChamfer)
                > 2. * outline_width(rect.width())
        );
    }

    #[test]
    fn small_curve_seam_and_boolean_icons_have_distinct_monochrome_shapes() {
        let kinds = [
            NodeKind::CurveNurbs,
            NodeKind::CurveWeightedNurbs,
            NodeKind::ExactCurveCurve,
            NodeKind::ExactCurveBrep,
            NodeKind::CurvePlaneIntersect,
            NodeKind::CurveSelfIntersection,
            NodeKind::ExactBlendCurve,
            NodeKind::ExactMatchCurve,
            NodeKind::ExactContinuity,
            NodeKind::ExactCurvatureComb,
            NodeKind::NurbsPanel,
            NodeKind::ExactLoftSurface,
            NodeKind::ExactSweep1,
            NodeKind::ExactSweep2,
            NodeKind::ExactNetworkSurface,
            NodeKind::ExactBlendSurface,
            NodeKind::ExactMatchSurface,
            NodeKind::ExactStitch,
            NodeKind::ExactSeamReport,
            NodeKind::ExactCurvatureMap,
            NodeKind::ExactZebra,
            NodeKind::ExactUnion,
            NodeKind::ExactDifference,
            NodeKind::ExactIntersection,
            NodeKind::BrepUnion,
            NodeKind::BrepDifference,
            NodeKind::BrepIntersection,
            NodeKind::PlaneSurface,
            NodeKind::BilinearSurface,
            NodeKind::CylinderSurface,
            NodeKind::FrustumSurface,
            NodeKind::SphereSurface,
            NodeKind::ExactTrimPlane,
            NodeKind::ExactTrimByPlane,
            NodeKind::ExactFillet,
            NodeKind::ExactChamfer,
            NodeKind::PolylineFillet,
            NodeKind::PolylineChamfer,
            NodeKind::ExactOffsetSurface,
            NodeKind::ExactThicken,
            NodeKind::MeshOffset,
            NodeKind::MeshThicken,
            NodeKind::ProjectPlane,
            NodeKind::ProjectAlongPlane,
            NodeKind::VectorPlaneProject,
            NodeKind::PointProjectAlong,
            NodeKind::ExactBrepFaceEdges,
            NodeKind::ExactBrepFaceNeighbors,
            NodeKind::ExactRemoveFace,
            NodeKind::ExactDeleteFace,
            NodeKind::ExactShell,
            NodeKind::ExactCapHoles,
            NodeKind::ExactShellMulti,
            NodeKind::ExactTrimByFace,
            NodeKind::ExactTrimByCurve,
            NodeKind::ExactTrimRegions,
            NodeKind::ExactMutualTrim,
            NodeKind::MeshSplitPlane,
            NodeKind::CurveSplitByPlane,
            NodeKind::CurveTrimEnds,
            NodeKind::CurveJoin,
        ];
        let ctx = egui::Context::default();
        for size in [16., 20., 26.] {
            let rect = Rect::from_min_size(egui::pos2(4., 4.), egui::Vec2::splat(size));
            let mut seen = Vec::new();
            for kind in kinds {
                assert!(KIND_GLYPHS.iter().any(|(k, _)| *k == kind), "{kind:?}");
                let result = ctx.run(egui::RawInput::default(), |ctx| {
                    paint(
                        &ctx.debug_painter(),
                        rect,
                        kind,
                        kind.spec().category,
                        Color32::WHITE,
                    );
                });
                assert!(!result.shapes.is_empty());
                assert!(
                    !seen.contains(&result.shapes),
                    "duplicate {kind:?} at {size}"
                );
                seen.push(result.shapes);
            }
        }
    }
}
