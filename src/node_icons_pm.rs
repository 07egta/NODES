//! Icons for the Params / Display / Mesh nodes of `gh_params_mesh`, kept apart from
//! `node_icons.rs` so that table does not collect every batch. Each icon shows what the node does.
use crate::node_icons::Part;
use nodes::model::NodeKind as K;

type Glyph = &'static [Part];

const FRAME: &[[f32; 2]] = &[
    [0.09, 0.09],
    [0.91, 0.09],
    [0.91, 0.91],
    [0.09, 0.91],
    [0.09, 0.09],
];
const TRI: &[[f32; 2]] = &[[0.5, 0.12], [0.88, 0.82], [0.12, 0.82], [0.5, 0.12]];

pub(crate) const GLYPHS: &[(K, Glyph)] = &[
    // Whole values step up rather than sliding continuously.
    (
        K::ParamInteger,
        &[Part::Line(&[
            [0.07, 0.84],
            [0.28, 0.84],
            [0.28, 0.61],
            [0.49, 0.61],
            [0.49, 0.38],
            [0.7, 0.38],
            [0.7, 0.15],
            [0.93, 0.15],
        ])],
    ),
    // Pill switch with an inset thumb.
    (
        K::ParamToggle,
        &[
            Part::Line(&[
                [0.32, 0.22],
                [0.68, 0.22],
                [0.83, 0.26],
                [0.92, 0.36],
                [0.95, 0.5],
                [0.92, 0.64],
                [0.83, 0.74],
                [0.68, 0.78],
                [0.32, 0.78],
                [0.17, 0.74],
                [0.08, 0.64],
                [0.05, 0.5],
                [0.08, 0.36],
                [0.17, 0.26],
                [0.32, 0.22],
            ]),
            Part::Ring([0.66, 0.5, 0.11]),
        ],
    ),
    // Continuous thumb with distinct end stops.
    (
        K::ParamRangeSlider,
        &[
            Part::Line(&[[0.09, 0.28], [0.09, 0.72]]),
            Part::Line(&[[0.91, 0.28], [0.91, 0.72]]),
            Part::Line(&[[0.09, 0.5], [0.45, 0.5]]),
            Part::Line(&[[0.73, 0.5], [0.91, 0.5]]),
            Part::Ring([0.59, 0.5, 0.14]),
        ],
    ),
    // Two orthogonal guides locate a movable point on the pad.
    (
        K::ParamMdSlider,
        &[
            Part::Line(FRAME),
            Part::Line(&[[0.09, 0.37], [0.49, 0.37]]),
            Part::Line(&[[0.65, 0.53], [0.65, 0.91]]),
            Part::Dot([0.65, 0.37]),
        ],
    ),
    // A check in a ring represents a Boolean value.
    (
        K::ParamBoolean,
        &[
            Part::Ring([0.5, 0.5, 0.36]),
            Part::Line(&[[0.3, 0.52], [0.45, 0.68], [0.72, 0.34]]),
        ],
    ),
    // A press above a raised button.
    (
        K::ManualTrigger,
        &[
            Part::Line(&[[0.5, 0.07], [0.5, 0.47]]),
            Part::Line(&[[0.32, 0.3], [0.5, 0.48], [0.68, 0.3]]),
            Part::Line(&[[0.12, 0.86], [0.12, 0.68], [0.88, 0.68], [0.88, 0.86]]),
        ],
    ),
    // Separate the crown from the dial and angle the hand.
    (
        K::Timer,
        &[
            Part::Ring([0.5, 0.57, 0.34]),
            Part::Line(&[[0.36, 0.08], [0.64, 0.08]]),
            Part::Line(&[[0.5, 0.57], [0.64, 0.42]]),
        ],
    ),
    // Pilot hole in section, with a diameter gauge above it.
    (
        K::ScrewHoleDiameter,
        &[
            Part::Line(&[
                [0.08, 0.45],
                [0.3, 0.45],
                [0.3, 0.76],
                [0.5, 0.9],
                [0.7, 0.76],
                [0.7, 0.45],
                [0.92, 0.45],
            ]),
            Part::Line(&[[0.3, 0.09], [0.3, 0.29]]),
            Part::Line(&[[0.7, 0.09], [0.7, 0.29]]),
            Part::Line(&[[0.3, 0.19], [0.7, 0.19]]),
        ],
    ),
    // NOT symbol: a ring with a slash through it.
    (
        K::Invert,
        &[
            Part::Ring([0.5, 0.5, 0.36]),
            Part::Line(&[[0.22, 0.78], [0.78, 0.22]]),
        ],
    ),
    // Hold a triangulated face in the input frame.
    (
        K::ParamMesh,
        &[
            Part::Line(FRAME),
            Part::Line(&[[0.09, 0.71], [0.44, 0.35], [0.91, 0.67]]),
            Part::Line(&[[0.44, 0.35], [0.6, 0.91]]),
            Part::Line(&[[0.44, 0.35], [0.67, 0.09]]),
        ],
    ),
    // An open curve with two distinct endpoint anchors.
    (
        K::ParamCurve,
        &[
            Part::Line(&[
                [0.11, 0.83],
                [0.14, 0.66],
                [0.25, 0.55],
                [0.39, 0.5],
                [0.61, 0.5],
                [0.75, 0.45],
                [0.86, 0.34],
                [0.89, 0.17],
            ]),
            Part::Dot([0.11, 0.83]),
            Part::Dot([0.89, 0.17]),
        ],
    ),
    // A point located between registration corners.
    (
        K::ParamPoint,
        &[
            Part::Line(&[[0.09, 0.31], [0.09, 0.09], [0.31, 0.09]]),
            Part::Line(&[[0.69, 0.09], [0.91, 0.09], [0.91, 0.31]]),
            Part::Line(&[[0.09, 0.69], [0.09, 0.91], [0.31, 0.91]]),
            Part::Line(&[[0.69, 0.91], [0.91, 0.91], [0.91, 0.69]]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    // Keep the bullets separate from each row.
    (
        K::ParamNumberPanel,
        &[
            Part::Dot([0.13, 0.21]),
            Part::Dot([0.13, 0.5]),
            Part::Dot([0.13, 0.79]),
            Part::Line(&[[0.34, 0.21], [0.88, 0.21]]),
            Part::Line(&[[0.34, 0.5], [0.88, 0.5]]),
            Part::Line(&[[0.34, 0.79], [0.72, 0.79]]),
        ],
    ),
    // Directed segment shown against two axes.
    (
        K::ParamVector,
        &[
            Part::Line(&[[0.09, 0.22], [0.09, 0.91], [0.78, 0.91]]),
            Part::Line(&[[0.29, 0.71], [0.88, 0.12]]),
            Part::Line(&[[0.54, 0.12], [0.88, 0.12], [0.88, 0.46]]),
        ],
    ),
    // A curved sheet with a single sweeping isocurve.
    (
        K::ParamSurface,
        &[
            Part::Line(&[
                [0.07, 0.35],
                [0.25, 0.35],
                [0.42, 0.29],
                [0.65, 0.12],
                [0.92, 0.65],
                [0.74, 0.65],
                [0.57, 0.71],
                [0.34, 0.88],
                [0.07, 0.35],
            ]),
            Part::Line(&[[0.21, 0.62], [0.39, 0.62], [0.56, 0.56], [0.79, 0.39]]),
        ],
    ),
    // Two joined boundary faces; reserve the closed box for a solid.
    (
        K::ParamBrep,
        &[
            Part::Line(&[
                [0.09, 0.14],
                [0.5, 0.31],
                [0.91, 0.14],
                [0.91, 0.69],
                [0.5, 0.86],
                [0.09, 0.69],
                [0.09, 0.14],
            ]),
            Part::Line(&[[0.5, 0.31], [0.5, 0.86]]),
        ],
    ),
    // Closed three-face box.
    (
        K::ParamSolid,
        &[
            Part::Line(&[
                [0.5, 0.08],
                [0.89, 0.29],
                [0.5, 0.5],
                [0.11, 0.29],
                [0.5, 0.08],
            ]),
            Part::Line(&[
                [0.11, 0.29],
                [0.11, 0.71],
                [0.5, 0.92],
                [0.89, 0.71],
                [0.89, 0.29],
            ]),
            Part::Line(&[[0.5, 0.5], [0.5, 0.92]]),
        ],
    ),
    (
        K::ParamGeometry,
        &[
            Part::Ring([0.32, 0.32, 0.19]),
            Part::Line(&[[0.45, 0.8], [0.7, 0.32], [0.9, 0.8], [0.45, 0.8]]),
            Part::Dot([0.2, 0.75]),
        ],
    ),
    // One selected row with a dropdown arrow.
    (
        K::ParamValueList,
        &[
            Part::Line(&[[0.09, 0.21], [0.51, 0.21]]),
            Part::Line(&[[0.09, 0.5], [0.51, 0.5]]),
            Part::Line(&[[0.09, 0.79], [0.51, 0.79]]),
            Part::Line(&[[0.65, 0.43], [0.79, 0.57], [0.93, 0.43]]),
        ],
    ),
    // Three short projected axes through a point.
    (
        K::DisplayDots,
        &[
            Part::Line(&[[0.06, 0.5], [0.94, 0.5]]),
            Part::Line(&[[0.28, 0.12], [0.72, 0.88]]),
            Part::Line(&[[0.28, 0.88], [0.72, 0.12]]),
        ],
    ),
    // Plane with a raised normal.
    (
        K::DisplayPlaneFrame,
        &[
            Part::Line(&[
                [0.08, 0.82],
                [0.62, 0.82],
                [0.92, 0.48],
                [0.38, 0.48],
                [0.08, 0.82],
            ]),
            Part::Line(&[[0.5, 0.65], [0.5, 0.09]]),
            Part::Line(&[[0.34, 0.25], [0.5, 0.09], [0.66, 0.25]]),
        ],
    ),
    // Dimension line between two witness lines.
    (
        K::DisplayLinearDimension,
        &[
            Part::Line(&[[0.07, 0.16], [0.07, 0.85]]),
            Part::Line(&[[0.93, 0.16], [0.93, 0.85]]),
            Part::Line(&[[0.07, 0.52], [0.93, 0.52]]),
            Part::Line(&[[0.23, 0.39], [0.09, 0.52], [0.23, 0.65]]),
            Part::Line(&[[0.77, 0.39], [0.91, 0.52], [0.77, 0.65]]),
        ],
    ),
    // The circular sweep terminates on both rays.
    (
        K::DisplayAngleArc,
        &[
            Part::Line(&[[0.55, 0.11], [0.09, 0.83], [0.92, 0.83]]),
            Part::Line(&[
                [0.51, 0.83],
                [0.5, 0.73],
                [0.46, 0.63],
                [0.4, 0.55],
                [0.32, 0.48],
            ]),
        ],
    ),
    // A fan of normals along a bent section.
    (
        K::DisplayMeshNormals,
        &[
            Part::Line(&[
                [0.07, 0.8],
                [0.24, 0.67],
                [0.5, 0.61],
                [0.76, 0.67],
                [0.93, 0.8],
            ]),
            Part::Line(&[[0.24, 0.67], [0.08, 0.31]]),
            Part::Line(&[[0.5, 0.61], [0.5, 0.12]]),
            Part::Line(&[[0.76, 0.67], [0.92, 0.31]]),
        ],
    ),
    // The XY guide is an oblique floor grid. An upright three-by-three
    // tile border is already used by SurfaceTiles.
    (
        K::DisplayGrid,
        &[
            Part::Line(&[
                [0.06, 0.83],
                [0.28, 0.17],
                [0.94, 0.17],
                [0.72, 0.83],
                [0.06, 0.83],
            ]),
            Part::Line(&[[0.28, 0.83], [0.50, 0.17]]),
            Part::Line(&[[0.50, 0.83], [0.72, 0.17]]),
            Part::Line(&[[0.17, 0.50], [0.83, 0.50]]),
        ],
    ),
    // A pupil inside an open eye.
    (
        K::DisplaySwitch,
        &[
            Part::Line(&[
                [0.05, 0.5],
                [0.25, 0.3],
                [0.5, 0.21],
                [0.75, 0.3],
                [0.95, 0.5],
                [0.75, 0.7],
                [0.5, 0.79],
                [0.25, 0.7],
                [0.05, 0.5],
            ]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    // Vertex normals need to extend past the triangle at small sizes.
    (
        K::MeshVertexNormals,
        &[
            Part::Line(&[[0.5, 0.3], [0.73, 0.69], [0.27, 0.69], [0.5, 0.3]]),
            Part::Line(&[[0.5, 0.3], [0.5, 0.06]]),
            Part::Line(&[[0.27, 0.69], [0.07, 0.85]]),
            Part::Line(&[[0.73, 0.69], [0.93, 0.85]]),
        ],
    ),
    // Separate per-face outlines, not vertex handles.
    (
        K::MeshFaceBoundaries,
        &[
            Part::Line(&[[0.08, 0.09], [0.75, 0.09], [0.08, 0.76], [0.08, 0.09]]),
            Part::Line(&[[0.92, 0.91], [0.25, 0.91], [0.92, 0.24], [0.92, 0.91]]),
        ],
    ),
    // Diagonal edge with perpendicular end ticks.
    (
        K::MeshEdgeLengths,
        &[
            Part::Line(&[[0.19, 0.81], [0.81, 0.19]]),
            Part::Line(&[[0.08, 0.7], [0.3, 0.92]]),
            Part::Line(&[[0.7, 0.08], [0.92, 0.3]]),
        ],
    ),
    // Dihedral angle between two sides, shown in section.
    (
        K::MeshEdgeAngles,
        &[
            Part::Line(&[[0.07, 0.21], [0.5, 0.86], [0.93, 0.21]]),
            Part::Line(&[
                [0.24, 0.47],
                [0.36, 0.41],
                [0.5, 0.39],
                [0.64, 0.41],
                [0.76, 0.47],
            ]),
        ],
    ),
    // Fold with highlighted edge.
    (
        K::MeshSharpEdges,
        &[
            Part::Line(&[[0.1, 0.55], [0.5, 0.85], [0.9, 0.55]]),
            Part::Line(&[[0.1, 0.25], [0.5, 0.55], [0.9, 0.25]]),
            Part::Line(&[[0.5, 0.55], [0.5, 0.85]]),
        ],
    ),
    // Five edges meet around one vertex.
    (
        K::MeshVertexValence,
        &[
            Part::Ring([0.5, 0.5, 0.13]),
            Part::Line(&[[0.5, 0.37], [0.5, 0.07]]),
            Part::Line(&[[0.62, 0.46], [0.91, 0.36]]),
            Part::Line(&[[0.58, 0.6], [0.76, 0.85]]),
            Part::Line(&[[0.42, 0.6], [0.24, 0.85]]),
            Part::Line(&[[0.38, 0.46], [0.09, 0.36]]),
        ],
    ),
    // A missing wedge around a vertex.
    (
        K::MeshAngleDefect,
        &[Part::Line(&[
            [0.77, 0.23],
            [0.5, 0.5],
            [0.89, 0.56],
            [0.81, 0.75],
            [0.62, 0.88],
            [0.39, 0.88],
            [0.19, 0.75],
            [0.1, 0.53],
            [0.14, 0.32],
            [0.3, 0.15],
            [0.51, 0.1],
        ])],
    ),
    // Keep the centroid visibly apart from the shell.
    (
        K::MeshVolumeCentroid,
        &[
            Part::Line(&[
                [0.5, 0.07],
                [0.88, 0.26],
                [0.88, 0.73],
                [0.5, 0.93],
                [0.12, 0.73],
                [0.12, 0.26],
                [0.5, 0.07],
            ]),
            Part::Line(&[[0.12, 0.26], [0.5, 0.39], [0.88, 0.26]]),
            Part::Dot([0.5, 0.61]),
        ],
    ),
    // Three input handles connected by edges.
    (
        K::MeshTriangleFrom3,
        &[
            Part::Ring([0.5, 0.17, 0.11]),
            Part::Ring([0.17, 0.8, 0.11]),
            Part::Ring([0.83, 0.8, 0.11]),
            Part::Line(&[[0.45, 0.27], [0.22, 0.7]]),
            Part::Line(&[[0.28, 0.8], [0.72, 0.8]]),
            Part::Line(&[[0.78, 0.7], [0.55, 0.27]]),
        ],
    ),
    // Four handles and a single triangulation edge.
    (
        K::MeshQuadFrom4,
        &[
            Part::Ring([0.16, 0.16, 0.1]),
            Part::Ring([0.84, 0.16, 0.1]),
            Part::Ring([0.16, 0.84, 0.1]),
            Part::Ring([0.84, 0.84, 0.1]),
            Part::Line(&[[0.26, 0.16], [0.74, 0.16]]),
            Part::Line(&[[0.84, 0.26], [0.84, 0.74]]),
            Part::Line(&[[0.74, 0.84], [0.26, 0.84]]),
            Part::Line(&[[0.16, 0.74], [0.16, 0.26]]),
            Part::Line(&[[0.23, 0.23], [0.77, 0.77]]),
        ],
    ),
    // Pyramid on a face.
    (
        K::MeshFacetDome,
        &[
            Part::Line(&[[0.1, 0.8], [0.5, 0.65], [0.9, 0.8], [0.5, 0.9], [0.1, 0.8]]),
            Part::Line(&[[0.5, 0.15], [0.1, 0.8]]),
            Part::Line(&[[0.5, 0.15], [0.9, 0.8]]),
            Part::Line(&[[0.5, 0.15], [0.5, 0.65]]),
        ],
    ),
    // A selected run, set between two unselected faces.
    (
        K::MeshFaceRange,
        &[
            Part::Line(&[
                [0.08, 0.27],
                [0.92, 0.27],
                [0.92, 0.69],
                [0.08, 0.69],
                [0.08, 0.27],
            ]),
            Part::Line(&[[0.35, 0.27], [0.35, 0.69]]),
            Part::Line(&[[0.65, 0.27], [0.65, 0.69]]),
            Part::Line(&[[0.35, 0.87], [0.65, 0.87]]),
        ],
    ),
    // Two divisions converge to a single simplified outline.
    (
        K::MeshDecimate,
        &[
            Part::Line(&[[0.08, 0.12], [0.5, 0.8], [0.92, 0.12]]),
            Part::Line(&[[0.08, 0.12], [0.92, 0.12]]),
            Part::Line(&[[0.33, 0.12], [0.5, 0.47], [0.67, 0.12]]),
            Part::Line(&[[0.5, 0.47], [0.5, 0.8]]),
        ],
    ),
    // An oblique ray meets a face and continues past the hit.
    (
        K::MeshRayHits,
        &[
            Part::Line(&[[0.07, 0.62], [0.93, 0.62]]),
            Part::Line(&[[0.3, 0.08], [0.52, 0.62]]),
            Part::Line(&[[0.31, 0.48], [0.52, 0.62], [0.61, 0.37]]),
            Part::Line(&[[0.6, 0.8], [0.65, 0.92]]),
        ],
    ),
    // Interior point surrounded by an irregular mesh boundary.
    (
        K::MeshInclusion,
        &[
            Part::Line(&[
                [0.06, 0.35],
                [0.47, 0.09],
                [0.93, 0.4],
                [0.76, 0.86],
                [0.24, 0.86],
                [0.06, 0.35],
            ]),
            Part::Dot([0.5, 0.53]),
        ],
    ),
    // An oblique cut through a block.
    (
        K::MeshPlaneSection,
        &[
            Part::Line(&[
                [0.2, 0.13],
                [0.8, 0.13],
                [0.8, 0.87],
                [0.2, 0.87],
                [0.2, 0.13],
            ]),
            Part::Line(&[[0.06, 0.69], [0.94, 0.31]]),
        ],
    ),
    // A point placed in a triangle.
    (K::MeshEvalPoint, &[Part::Line(TRI), Part::Dot([0.5, 0.58])]),
    // Two braced supports under a ledge.
    (
        K::MeshSupportColumns,
        &[
            Part::Line(&[[0.07, 0.13], [0.93, 0.13]]),
            Part::Line(&[[0.1, 0.87], [0.9, 0.87]]),
            Part::Line(&[[0.3, 0.87], [0.3, 0.47], [0.18, 0.33]]),
            Part::Line(&[[0.3, 0.47], [0.42, 0.33]]),
            Part::Line(&[[0.7, 0.87], [0.7, 0.47], [0.58, 0.33]]),
            Part::Line(&[[0.7, 0.47], [0.82, 0.33]]),
        ],
    ),
    // Inclined surface with its upward normal.
    (
        K::MeshFaceSlope,
        &[
            Part::Line(&[[0.09, 0.88], [0.91, 0.46]]),
            Part::Line(&[[0.5, 0.67], [0.23, 0.15]]),
            Part::Line(&[[0.16, 0.35], [0.23, 0.15], [0.43, 0.22]]),
        ],
    ),
    // Two color chips joined at a pivot.
    (
        K::DisplayColorSwatch,
        &[
            Part::Line(&[
                [0.08, 0.1],
                [0.44, 0.1],
                [0.44, 0.89],
                [0.08, 0.89],
                [0.08, 0.1],
            ]),
            Part::Line(&[[0.44, 0.4], [0.72, 0.17], [0.94, 0.45], [0.44, 0.85]]),
            Part::Dot([0.26, 0.7]),
        ],
    ),
    // Three overlapping primary channels.
    (
        K::DisplayColorRgb,
        &[
            Part::Ring([0.5, 0.32, 0.23]),
            Part::Ring([0.31, 0.65, 0.23]),
            Part::Ring([0.69, 0.65, 0.23]),
        ],
    ),
    // Hue, saturation and value: a single cone with a hue rim.
    (
        K::DisplayColorHsv,
        &[
            Part::Line(&[
                [0.09, 0.28],
                [0.25, 0.13],
                [0.75, 0.13],
                [0.91, 0.28],
                [0.75, 0.43],
                [0.25, 0.43],
                [0.09, 0.28],
            ]),
            Part::Line(&[[0.09, 0.28], [0.5, 0.92], [0.91, 0.28]]),
        ],
    ),
    // Lightness has two poles; saturation peaks on the equator.
    (
        K::DisplayColorHsl,
        &[
            Part::Line(&[
                [0.5, 0.06],
                [0.92, 0.5],
                [0.5, 0.94],
                [0.08, 0.5],
                [0.5, 0.06],
            ]),
            Part::Line(&[[0.08, 0.5], [0.5, 0.63], [0.92, 0.5]]),
        ],
    ),
    // Ramp: tighter stops at the dark end.
    (
        K::DisplayColorGradient,
        &[
            Part::Line(&[
                [0.08, 0.22],
                [0.92, 0.22],
                [0.92, 0.78],
                [0.08, 0.78],
                [0.08, 0.22],
            ]),
            Part::Line(&[[0.42, 0.22], [0.42, 0.78]]),
            Part::Line(&[[0.64, 0.22], [0.64, 0.78]]),
            Part::Line(&[[0.79, 0.22], [0.79, 0.78]]),
        ],
    ),
    // Two overlapping sample areas.
    (
        K::DisplayColorMix,
        &[Part::Ring([0.33, 0.5, 0.26]), Part::Ring([0.67, 0.5, 0.26])],
    ),
    // Pick one channel from the four components.
    (
        K::DisplayColorChannel,
        &[
            Part::Line(&[[0.11, 0.24], [0.11, 0.76]]),
            Part::Line(&[[0.37, 0.24], [0.37, 0.76]]),
            Part::Line(&[[0.63, 0.09], [0.63, 0.34]]),
            Part::Line(&[[0.63, 0.6], [0.63, 0.91]]),
            Part::Ring([0.63, 0.47, 0.13]),
            Part::Line(&[[0.89, 0.24], [0.89, 0.76]]),
        ],
    ),
    // An anchored leader with a label.
    (
        K::DisplayNumericTag,
        &[
            Part::Dot([0.13, 0.85]),
            Part::Line(&[
                [0.13, 0.85],
                [0.39, 0.59],
                [0.39, 0.17],
                [0.92, 0.17],
                [0.92, 0.59],
                [0.39, 0.59],
            ]),
            Part::Line(&[[0.57, 0.38], [0.74, 0.38]]),
        ],
    ),
    // Three short leaders annotate points in sequence.
    (
        K::DisplayPointIndices,
        &[
            Part::Dot([0.11, 0.85]),
            Part::Line(&[[0.11, 0.85], [0.23, 0.73], [0.38, 0.73]]),
            Part::Dot([0.39, 0.56]),
            Part::Line(&[[0.39, 0.56], [0.51, 0.44], [0.66, 0.44]]),
            Part::Dot([0.67, 0.27]),
            Part::Line(&[[0.67, 0.27], [0.79, 0.15], [0.94, 0.15]]),
        ],
    ),
];

pub(crate) fn glyph(kind: K) -> Option<Glyph> {
    GLYPHS.iter().find(|(k, _)| *k == kind).map(|(_, g)| *g)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_and_surface_tiles_have_different_shapes_at_toolbar_sizes() {
        use eframe::egui::{Color32, Context, Pos2, RawInput, Rect, Vec2};

        let ctx = Context::default();
        for size in [16., 20.] {
            let rect = Rect::from_min_size(Pos2::new(4., 4.), Vec2::splat(size));
            let shapes = |kind| {
                ctx.run(RawInput::default(), |ctx| {
                    crate::node_icons::paint(&ctx.debug_painter(), rect, kind, "", Color32::WHITE);
                })
                .shapes
            };
            let grid = shapes(K::DisplayGrid);
            let tiles = shapes(K::SurfaceTiles);
            assert!(!grid.is_empty() && !tiles.is_empty());
            assert_ne!(grid, tiles, "grid aliases surface tiles at {size} px");
        }
    }

    #[test]
    fn every_new_kind_has_one_icon_inside_the_square() {
        let mut seen: Vec<K> = Vec::new();
        for (kind, glyph) in GLYPHS {
            assert!(!seen.contains(kind), "icon listed twice");
            seen.push(*kind);
            assert!(!glyph.is_empty(), "{kind:?}: empty icon");
            for part in glyph.iter() {
                let points: Vec<[f32; 2]> = match part {
                    Part::Line(p) => {
                        assert!(
                            p.len() >= 2 && p.windows(2).all(|pair| pair[0] != pair[1]),
                            "{kind:?}: degenerate path"
                        );
                        p.to_vec()
                    }
                    Part::Dot([x, y]) => vec![[x - 0.075, y - 0.075], [x + 0.075, y + 0.075]],
                    Part::Ring([x, y, r]) => {
                        // At 16 logical pixels a smaller hole can read as a solid dot.
                        assert!(*r >= 0.1, "{kind:?}: undersized ring");
                        vec![[x - r, y - r], [x + r, y + r]]
                    }
                };
                for p in points {
                    assert!(p.iter().all(|v| (0.0f32..=1.0f32).contains(v)));
                }
            }
        }
        for kind in K::all().iter().filter(|k| {
            nodes::gh_params_mesh::is_kind(**k)
                || nodes::gh_display::is_item_kind(**k)
                || nodes::gh_display::is_list_kind(**k)
        }) {
            assert!(seen.contains(kind), "{kind:?} has no icon");
        }
    }
}
