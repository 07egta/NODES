//! Icons for the Params / Display / Mesh nodes of `gh_params_mesh`, kept apart from
//! `node_icons.rs` so that table does not collect every batch. Each icon shows what the node does.
use crate::node_icons::Part;
use nodes::model::NodeKind as K;

type Glyph = &'static [Part];

const TRI: &[[f32; 2]] = &[[0.5, 0.12], [0.88, 0.82], [0.12, 0.82], [0.5, 0.12]];

pub(crate) const GLYPHS: &[(K, Glyph)] = &[
    // Data Dam: flow stops against a movable barrier.
    (
        K::DataDam,
        &[
            Part::Line(&[[0.12, 0.5], [0.48, 0.5]]),
            Part::Line(&[[0.35, 0.37], [0.48, 0.5], [0.35, 0.63]]),
            Part::Line(&[[0.55, 0.18], [0.55, 0.82]]),
            Part::Line(&[[0.72, 0.5], [0.88, 0.5]]),
        ],
    ),
    // Whole-number slider: track with a knob and tick marks.
    (
        K::ParamInteger,
        &[
            Part::Line(&[[0.1, 0.5], [0.9, 0.5]]),
            Part::Line(&[[0.3, 0.38], [0.3, 0.62]]),
            Part::Line(&[[0.7, 0.38], [0.7, 0.62]]),
            Part::Ring([0.5, 0.5, 0.13]),
        ],
    ),
    // On/off switch.
    (
        K::ParamToggle,
        &[
            Part::Line(&[
                [0.2, 0.35],
                [0.8, 0.35],
                [0.8, 0.65],
                [0.2, 0.65],
                [0.2, 0.35],
            ]),
            Part::Dot([0.66, 0.5]),
        ],
    ),
    // Slider with end stops.
    (
        K::ParamRangeSlider,
        &[
            Part::Line(&[[0.15, 0.5], [0.85, 0.5]]),
            Part::Line(&[[0.15, 0.3], [0.15, 0.7]]),
            Part::Line(&[[0.85, 0.3], [0.85, 0.7]]),
            Part::Dot([0.45, 0.5]),
        ],
    ),
    // Square pad with a crosshair point.
    (
        K::ParamMdSlider,
        &[
            Part::Line(&[
                [0.12, 0.12],
                [0.88, 0.12],
                [0.88, 0.88],
                [0.12, 0.88],
                [0.12, 0.12],
            ]),
            Part::Line(&[[0.55, 0.12], [0.55, 0.88]]),
            Part::Line(&[[0.12, 0.4], [0.88, 0.4]]),
            Part::Dot([0.55, 0.4]),
        ],
    ),
    // Any number becomes yes (check) .
    (
        K::ParamBoolean,
        &[
            Part::Ring([0.5, 0.5, 0.36]),
            Part::Line(&[[0.3, 0.52], [0.45, 0.68], [0.72, 0.34]]),
        ],
    ),
    // Button press: a finger-width stem pushing down onto a base, with an arrow.
    (
        K::ManualTrigger,
        &[
            Part::Line(&[[0.2, 0.84], [0.8, 0.84]]),
            Part::Line(&[[0.5, 0.14], [0.5, 0.64]]),
            Part::Line(&[[0.36, 0.5], [0.5, 0.64], [0.64, 0.5]]),
        ],
    ),
    // Stopwatch: a dial with a hand and a crown on top.
    (
        K::Timer,
        &[
            Part::Ring([0.5, 0.56, 0.32]),
            Part::Line(&[[0.5, 0.56], [0.5, 0.38]]),
            Part::Line(&[[0.42, 0.1], [0.58, 0.1]]),
        ],
    ),
    // Pilot hole: a ring with a smaller ring inside, and a depth line below.
    (
        K::ScrewHoleDiameter,
        &[
            Part::Ring([0.5, 0.42, 0.34]),
            Part::Ring([0.5, 0.42, 0.14]),
            Part::Line(&[[0.5, 0.8], [0.5, 0.94]]),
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
    // Typed holders: a frame around the shape.
    (
        K::ParamMesh,
        &[
            Part::Line(&[[0.1, 0.1], [0.9, 0.1], [0.9, 0.9], [0.1, 0.9], [0.1, 0.1]]),
            Part::Line(&[[0.5, 0.25], [0.75, 0.7], [0.25, 0.7], [0.5, 0.25]]),
        ],
    ),
    (
        K::ParamCurve,
        &[
            Part::Line(&[[0.1, 0.1], [0.9, 0.1], [0.9, 0.9], [0.1, 0.9], [0.1, 0.1]]),
            Part::Line(&[[0.25, 0.7], [0.4, 0.3], [0.6, 0.7], [0.75, 0.3]]),
        ],
    ),
    (
        K::ParamPoint,
        &[
            Part::Line(&[[0.1, 0.1], [0.9, 0.1], [0.9, 0.9], [0.1, 0.9], [0.1, 0.1]]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    // Short list of values.
    (
        K::ParamNumberPanel,
        &[
            Part::Line(&[[0.2, 0.25], [0.8, 0.25]]),
            Part::Line(&[[0.2, 0.5], [0.8, 0.5]]),
            Part::Line(&[[0.2, 0.75], [0.8, 0.75]]),
            Part::Dot([0.1, 0.25]),
            Part::Dot([0.1, 0.5]),
            Part::Dot([0.1, 0.75]),
        ],
    ),
    // Typed vector: an arrow inside a frame.
    (
        K::ParamVector,
        &[
            Part::Line(&[[0.1, 0.1], [0.9, 0.1], [0.9, 0.9], [0.1, 0.9], [0.1, 0.1]]),
            Part::Line(&[[0.25, 0.75], [0.75, 0.25], [0.75, 0.52]]),
            Part::Line(&[[0.75, 0.25], [0.48, 0.25]]),
        ],
    ),
    (
        K::ParamSurface,
        &[
            Part::Line(&[
                [0.15, 0.25],
                [0.6, 0.12],
                [0.88, 0.5],
                [0.42, 0.85],
                [0.15, 0.25],
            ]),
            Part::Line(&[[0.28, 0.55], [0.74, 0.31]]),
            Part::Line(&[[0.38, 0.18], [0.65, 0.67]]),
        ],
    ),
    (
        K::ParamBrep,
        &[
            Part::Line(&[[0.1, 0.1], [0.9, 0.1], [0.9, 0.9], [0.1, 0.9], [0.1, 0.1]]),
            Part::Line(&[
                [0.23, 0.38],
                [0.57, 0.2],
                [0.78, 0.34],
                [0.45, 0.53],
                [0.23, 0.38],
            ]),
            Part::Line(&[
                [0.23, 0.38],
                [0.23, 0.67],
                [0.45, 0.8],
                [0.78, 0.63],
                [0.78, 0.34],
            ]),
            Part::Line(&[[0.45, 0.53], [0.45, 0.8]]),
        ],
    ),
    (
        K::ParamSolid,
        &[
            Part::Line(&[
                [0.2, 0.35],
                [0.55, 0.15],
                [0.82, 0.31],
                [0.48, 0.51],
                [0.2, 0.35],
            ]),
            Part::Line(&[
                [0.2, 0.35],
                [0.2, 0.7],
                [0.48, 0.86],
                [0.82, 0.66],
                [0.82, 0.31],
            ]),
            Part::Line(&[[0.48, 0.51], [0.48, 0.86]]),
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
    (
        K::ParamValueList,
        &[
            Part::Line(&[
                [0.12, 0.2],
                [0.68, 0.2],
                [0.68, 0.8],
                [0.12, 0.8],
                [0.12, 0.2],
            ]),
            Part::Line(&[[0.23, 0.4], [0.56, 0.4]]),
            Part::Line(&[[0.23, 0.6], [0.56, 0.6]]),
            Part::Line(&[[0.73, 0.4], [0.83, 0.55], [0.93, 0.4]]),
        ],
    ),
    // Cross marker.
    (
        K::DisplayDots,
        &[
            Part::Line(&[[0.2, 0.5], [0.8, 0.5]]),
            Part::Line(&[[0.5, 0.2], [0.5, 0.8]]),
            Part::Line(&[[0.3, 0.7], [0.7, 0.3]]),
        ],
    ),
    // Plane frame with normal.
    (
        K::DisplayPlaneFrame,
        &[
            Part::Line(&[
                [0.12, 0.7],
                [0.55, 0.7],
                [0.88, 0.4],
                [0.45, 0.4],
                [0.12, 0.7],
            ]),
            Part::Line(&[[0.5, 0.55], [0.5, 0.12]]),
            Part::Line(&[[0.4, 0.22], [0.5, 0.12], [0.6, 0.22]]),
        ],
    ),
    // Dimension line with arrow heads and extension lines.
    (
        K::DisplayLinearDimension,
        &[
            Part::Line(&[[0.15, 0.2], [0.15, 0.8]]),
            Part::Line(&[[0.85, 0.2], [0.85, 0.8]]),
            Part::Line(&[[0.15, 0.6], [0.85, 0.6]]),
            Part::Line(&[[0.27, 0.52], [0.15, 0.6], [0.27, 0.68]]),
            Part::Line(&[[0.73, 0.52], [0.85, 0.6], [0.73, 0.68]]),
        ],
    ),
    // Two rays and an arc between them.
    (
        K::DisplayAngleArc,
        &[
            Part::Line(&[[0.12, 0.85], [0.88, 0.85]]),
            Part::Line(&[[0.12, 0.85], [0.7, 0.2]]),
            Part::Line(&[[0.5, 0.85], [0.47, 0.65], [0.38, 0.5], [0.3, 0.42]]),
        ],
    ),
    // Surface with needles.
    (
        K::DisplayMeshNormals,
        &[
            Part::Line(&[[0.1, 0.7], [0.9, 0.7]]),
            Part::Line(&[[0.25, 0.7], [0.25, 0.3]]),
            Part::Line(&[[0.5, 0.7], [0.5, 0.2]]),
            Part::Line(&[[0.75, 0.7], [0.75, 0.3]]),
        ],
    ),
    // Grid.
    (
        K::DisplayGrid,
        &[
            Part::Line(&[[0.1, 0.1], [0.9, 0.1], [0.9, 0.9], [0.1, 0.9], [0.1, 0.1]]),
            Part::Line(&[[0.37, 0.1], [0.37, 0.9]]),
            Part::Line(&[[0.63, 0.1], [0.63, 0.9]]),
            Part::Line(&[[0.1, 0.37], [0.9, 0.37]]),
            Part::Line(&[[0.1, 0.63], [0.9, 0.63]]),
        ],
    ),
    // Eye.
    (
        K::DisplaySwitch,
        &[
            Part::Line(&[
                [0.1, 0.5],
                [0.3, 0.3],
                [0.7, 0.3],
                [0.9, 0.5],
                [0.7, 0.7],
                [0.3, 0.7],
                [0.1, 0.5],
            ]),
            Part::Ring([0.5, 0.5, 0.1]),
        ],
    ),
    // Surface with a normal at each vertex.
    (
        K::MeshVertexNormals,
        &[
            Part::Line(TRI),
            Part::Line(&[[0.5, 0.12], [0.5, 0.0]]),
            Part::Line(&[[0.88, 0.82], [0.98, 0.9]]),
            Part::Line(&[[0.12, 0.82], [0.02, 0.9]]),
        ],
    ),
    // One triangle outline with dots on corners.
    (
        K::MeshFaceBoundaries,
        &[
            Part::Line(TRI),
            Part::Dot([0.5, 0.12]),
            Part::Dot([0.88, 0.82]),
            Part::Dot([0.12, 0.82]),
        ],
    ),
    // Edge with measuring ticks.
    (
        K::MeshEdgeLengths,
        &[
            Part::Line(&[[0.1, 0.4], [0.9, 0.4]]),
            Part::Line(&[[0.1, 0.25], [0.1, 0.55]]),
            Part::Line(&[[0.9, 0.25], [0.9, 0.55]]),
            Part::Line(&[[0.1, 0.75], [0.5, 0.75]]),
        ],
    ),
    // Two faces meeting at an angle.
    (
        K::MeshEdgeAngles,
        &[
            Part::Line(&[[0.1, 0.8], [0.5, 0.8], [0.85, 0.3]]),
            Part::Line(&[[0.3, 0.8], [0.3, 0.7], [0.4, 0.7], [0.4, 0.8]]),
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
    // Hub with spokes.
    (
        K::MeshVertexValence,
        &[
            Part::Dot([0.5, 0.5]),
            Part::Line(&[[0.5, 0.5], [0.5, 0.1]]),
            Part::Line(&[[0.5, 0.5], [0.88, 0.7]]),
            Part::Line(&[[0.5, 0.5], [0.12, 0.7]]),
            Part::Line(&[[0.5, 0.5], [0.85, 0.3]]),
        ],
    ),
    // Peak with flat angles around it.
    (
        K::MeshAngleDefect,
        &[
            Part::Line(&[[0.1, 0.8], [0.5, 0.2], [0.9, 0.8]]),
            Part::Line(&[[0.1, 0.8], [0.9, 0.8]]),
            Part::Line(&[[0.38, 0.4], [0.5, 0.48], [0.62, 0.4]]),
        ],
    ),
    // Box with a centre point.
    (
        K::MeshVolumeCentroid,
        &[
            Part::Line(&[
                [0.5, 0.12],
                [0.85, 0.3],
                [0.5, 0.48],
                [0.15, 0.3],
                [0.5, 0.12],
            ]),
            Part::Line(&[
                [0.15, 0.3],
                [0.15, 0.7],
                [0.5, 0.88],
                [0.85, 0.7],
                [0.85, 0.3],
            ]),
            Part::Line(&[[0.5, 0.48], [0.5, 0.88]]),
            Part::Dot([0.5, 0.58]),
        ],
    ),
    // Three points make a triangle.
    (
        K::MeshTriangleFrom3,
        &[
            Part::Line(TRI),
            Part::Ring([0.5, 0.12, 0.05]),
            Part::Ring([0.88, 0.82, 0.05]),
            Part::Ring([0.12, 0.82, 0.05]),
        ],
    ),
    // Four points make a quad.
    (
        K::MeshQuadFrom4,
        &[
            Part::Line(&[
                [0.15, 0.2],
                [0.85, 0.2],
                [0.85, 0.8],
                [0.15, 0.8],
                [0.15, 0.2],
            ]),
            Part::Line(&[[0.15, 0.2], [0.85, 0.8]]),
            Part::Dot([0.15, 0.2]),
            Part::Dot([0.85, 0.2]),
            Part::Dot([0.85, 0.8]),
            Part::Dot([0.15, 0.8]),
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
    // A few faces picked out of a strip.
    (
        K::MeshFaceRange,
        &[
            Part::Line(&[[0.1, 0.3], [0.9, 0.3], [0.9, 0.7], [0.1, 0.7], [0.1, 0.3]]),
            Part::Line(&[[0.37, 0.3], [0.37, 0.7]]),
            Part::Line(&[[0.63, 0.3], [0.63, 0.7]]),
            Part::Line(&[[0.37, 0.85], [0.63, 0.85]]),
        ],
    ),
    // Many small faces merging into fewer.
    (
        K::MeshDecimate,
        &[
            Part::Line(&[
                [0.1, 0.1],
                [0.45, 0.1],
                [0.45, 0.45],
                [0.1, 0.45],
                [0.1, 0.1],
            ]),
            Part::Line(&[
                [0.55, 0.55],
                [0.9, 0.55],
                [0.9, 0.9],
                [0.55, 0.9],
                [0.55, 0.55],
            ]),
            Part::Line(&[[0.3, 0.45], [0.7, 0.55]]),
        ],
    ),
    // Ray piercing a plate.
    (
        K::MeshRayHits,
        &[
            Part::Line(&[[0.05, 0.9], [0.5, 0.5], [0.95, 0.1]]),
            Part::Line(&[[0.3, 0.3], [0.7, 0.3], [0.7, 0.7], [0.3, 0.7], [0.3, 0.3]]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    // Ray stopping at the first plate it meets.
    (
        K::MeshRayFirst,
        &[
            Part::Line(&[[0.05, 0.9], [0.3, 0.65]]),
            Part::Line(&[[0.3, 0.45], [0.3, 0.85]]),
            Part::Line(&[[0.7, 0.15], [0.7, 0.55]]),
            Part::Dot([0.3, 0.65]),
        ],
    ),
    // Ray towards a plate, with a yes mark.
    (
        K::MeshRayHit,
        &[
            Part::Line(&[[0.05, 0.75], [0.55, 0.75]]),
            Part::Line(&[[0.55, 0.5], [0.55, 0.95]]),
            Part::Line(&[[0.55, 0.25], [0.7, 0.4], [0.95, 0.1]]),
        ],
    ),
    // Solid cut by a tilted plane, rough outline of the cut.
    (
        K::BrepPlaneSectionApprox,
        &[
            Part::Line(&[[0.2, 0.2], [0.8, 0.2], [0.8, 0.8], [0.2, 0.8], [0.2, 0.2]]),
            Part::Line(&[[0.05, 0.7], [0.95, 0.3]]),
            Part::Line(&[
                [0.2, 0.63],
                [0.35, 0.58],
                [0.5, 0.5],
                [0.65, 0.44],
                [0.8, 0.37],
            ]),
        ],
    ),
    // Point inside a box.
    (
        K::MeshInclusion,
        &[
            Part::Line(&[[0.1, 0.1], [0.9, 0.1], [0.9, 0.9], [0.1, 0.9], [0.1, 0.1]]),
            Part::Dot([0.5, 0.5]),
            Part::Line(&[[0.5, 0.5], [0.95, 0.5]]),
        ],
    ),
    // Plane slicing a block.
    (
        K::MeshPlaneSection,
        &[
            Part::Line(&[[0.2, 0.2], [0.8, 0.2], [0.8, 0.8], [0.2, 0.8], [0.2, 0.2]]),
            Part::Line(&[[0.05, 0.5], [0.95, 0.5]]),
            Part::Dot([0.2, 0.5]),
            Part::Dot([0.8, 0.5]),
        ],
    ),
    // A point placed in a triangle.
    (K::MeshEvalPoint, &[Part::Line(TRI), Part::Dot([0.5, 0.58])]),
    // Board with columns down to the floor.
    (
        K::MeshSupportColumns,
        &[
            Part::Line(&[[0.1, 0.35], [0.9, 0.35]]),
            Part::Line(&[[0.3, 0.35], [0.3, 0.88]]),
            Part::Line(&[[0.7, 0.35], [0.7, 0.88]]),
            Part::Line(&[[0.1, 0.92], [0.9, 0.92]]),
        ],
    ),
    // Slope against the horizontal.
    (
        K::MeshFaceSlope,
        &[
            Part::Line(&[[0.1, 0.85], [0.9, 0.85]]),
            Part::Line(&[[0.1, 0.85], [0.8, 0.3]]),
            Part::Line(&[[0.45, 0.85], [0.45, 0.78], [0.38, 0.72]]),
        ],
    ),
    // Display nodes: overlapping channels, color ramp and point annotations.
    (
        K::DisplayColorSwatch,
        &[
            Part::Line(&[
                [0.12, 0.18],
                [0.88, 0.18],
                [0.88, 0.82],
                [0.12, 0.82],
                [0.12, 0.18],
            ]),
            Part::Line(&[[0.12, 0.55], [0.88, 0.55]]),
            Part::Dot([0.7, 0.35]),
        ],
    ),
    (
        K::DisplayColorRgb,
        &[
            Part::Ring([0.5, 0.33, 0.22]),
            Part::Ring([0.35, 0.62, 0.22]),
            Part::Ring([0.65, 0.62, 0.22]),
        ],
    ),
    (
        K::DisplayColorHsv,
        &[
            Part::Ring([0.5, 0.5, 0.37]),
            Part::Line(&[[0.5, 0.13], [0.5, 0.5], [0.83, 0.66]]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    (
        K::DisplayColorHsl,
        &[
            Part::Ring([0.5, 0.5, 0.37]),
            Part::Line(&[[0.5, 0.5], [0.5, 0.15]]),
            Part::Line(&[[0.5, 0.5], [0.82, 0.65]]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    (
        K::DisplayColorGradient,
        &[
            Part::Line(&[
                [0.12, 0.72],
                [0.88, 0.72],
                [0.88, 0.28],
                [0.12, 0.28],
                [0.12, 0.72],
            ]),
            Part::Line(&[[0.37, 0.28], [0.37, 0.72]]),
            Part::Line(&[[0.63, 0.28], [0.63, 0.72]]),
        ],
    ),
    (
        K::DisplayColorMix,
        &[
            Part::Ring([0.35, 0.5, 0.28]),
            Part::Ring([0.65, 0.5, 0.28]),
            Part::Dot([0.5, 0.5]),
        ],
    ),
    (
        K::DisplayColorChannel,
        &[
            Part::Line(&[[0.15, 0.2], [0.15, 0.8]]),
            Part::Line(&[[0.38, 0.2], [0.38, 0.8]]),
            Part::Line(&[[0.62, 0.2], [0.62, 0.8]]),
            Part::Line(&[[0.85, 0.2], [0.85, 0.8]]),
            Part::Ring([0.62, 0.44, 0.1]),
        ],
    ),
    (
        K::DisplayNumericTag,
        &[
            Part::Dot([0.15, 0.85]),
            Part::Line(&[
                [0.15, 0.85],
                [0.4, 0.52],
                [0.4, 0.2],
                [0.87, 0.2],
                [0.87, 0.52],
                [0.4, 0.52],
            ]),
            Part::Line(&[[0.52, 0.36], [0.75, 0.36]]),
        ],
    ),
    (
        K::DisplayPointIndices,
        &[
            Part::Dot([0.12, 0.8]),
            Part::Dot([0.43, 0.6]),
            Part::Dot([0.74, 0.4]),
            Part::Line(&[[0.17, 0.6], [0.32, 0.6]]),
            Part::Line(&[[0.48, 0.4], [0.63, 0.4]]),
            Part::Line(&[[0.79, 0.2], [0.94, 0.2]]),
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
    fn every_new_kind_has_one_icon_inside_the_square() {
        let mut seen: Vec<K> = Vec::new();
        for (kind, glyph) in GLYPHS {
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
        for kind in K::all().iter().filter(|k| {
            nodes::gh_params_mesh::is_kind(**k)
                || nodes::gh_display::is_item_kind(**k)
                || nodes::gh_display::is_list_kind(**k)
        }) {
            assert!(seen.contains(kind), "{kind:?} has no icon");
        }
    }
}
