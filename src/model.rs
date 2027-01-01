//! Serializable, renderer-independent graph model. Geometry is evaluated separately.
use crate::cluster::ClusterDef;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub type NodeId = u64;
pub const MAX_NODES: usize = 16_384;
pub const MAX_ITEMS: usize = 16_384;
pub const MAX_VERTICES: usize = 250_000;
pub const MAX_TRIANGLES: usize = 500_000;
pub const MAX_TOTAL_WEIGHT: usize = 3_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DataType {
    Number,
    Point,
    Curve,
    Mesh,
    Geometry,
    Any,
    Surface,
    Solid,
    DisplayGeometry,
    /// Exact SolidCraft-kernel B-rep (solid or sheet); see `kernel_bridge`.
    Brep,
    /// SubD / T-spline control cage; see `subd`.
    Cage,
    /// A G-code job (printer, settings, toolpaths). See `gcode_job.rs`.
    Gcode,
    /// Native plane value (origin plus X and Y axes). See `Plane`.
    Plane,
    /// A data-tree branch path as one item (`Value::Path`). See `data_tree_nodes`.
    Path,
    /// The explicit null item (`Value::Null`), distinct from an empty branch.
    Null,
    /// A text string (テキストパネル and the 文字列 nodes). See `text_nodes.rs`.
    Text,
}
impl DataType {
    pub fn label(self) -> &'static str {
        match self {
            Self::Number => "数値",
            Self::Point => "点",
            Self::Curve => "曲線",
            Self::Mesh => "メッシュ",
            Self::Geometry => "形状",
            Self::Any => "データ",
            Self::Surface => "数学曲面",
            Self::Solid => "B-rep 立体",
            Self::DisplayGeometry => "表示形状",
            Self::Brep => "厳密 B-rep",
            Self::Cage => "SubD ケージ",
            Self::Gcode => "Gコード",
            Self::Plane => "平面",
            Self::Path => "パス",
            Self::Null => "Null",
            Self::Text => "文字列",
        }
    }
    pub fn accepts(self, source: Self) -> bool {
        self == Self::Any
            || source == Self::Any
            || self == source
            || (self == Self::Geometry && matches!(source, Self::Point | Self::Curve | Self::Mesh))
            || (source == Self::Geometry && matches!(self, Self::Point | Self::Curve | Self::Mesh))
            || (self == Self::DisplayGeometry
                && matches!(
                    source,
                    Self::Geometry
                        | Self::Point
                        | Self::Curve
                        | Self::Mesh
                        | Self::Surface
                        | Self::Solid
                        | Self::Brep
                        | Self::Cage
                ))
            || (source == Self::DisplayGeometry
                && matches!(
                    self,
                    Self::Geometry
                        | Self::Point
                        | Self::Curve
                        | Self::Mesh
                        | Self::Surface
                        | Self::Solid
                        | Self::Brep
                        | Self::Cage
                ))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct InputSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: DataType,
    pub default: Option<f64>,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub integer: bool,
}
#[derive(Debug)]
pub struct NodeSpec {
    pub label: &'static str,
    pub category: &'static str,
    pub description: &'static str,
    pub keywords: &'static str,
    pub inputs: &'static [InputSpec],
    pub output: DataType,
}
pub(crate) const fn n(
    key: &'static str,
    label: &'static str,
    default: f64,
    min: f64,
    max: f64,
    step: f64,
) -> InputSpec {
    InputSpec {
        key,
        label,
        kind: DataType::Number,
        default: Some(default),
        min,
        max,
        step,
        integer: false,
    }
}
pub(crate) const fn i(
    key: &'static str,
    label: &'static str,
    default: f64,
    min: f64,
    max: f64,
) -> InputSpec {
    InputSpec {
        key,
        label,
        kind: DataType::Number,
        default: Some(default),
        min,
        max,
        step: 1.,
        integer: true,
    }
}
pub(crate) const fn g(key: &'static str, label: &'static str, kind: DataType) -> InputSpec {
    InputSpec {
        key,
        label,
        kind,
        default: None,
        min: 0.,
        max: 0.,
        step: 0.,
        integer: false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Number,
    Add,
    Multiply,
    Divide,
    Subtract,
    Power,
    Abs,
    Min,
    Max,
    Modulo,
    Sine,
    Series,
    Range,
    Point,
    Circle,
    Polygon,
    Star,
    Rectangle,
    Helix,
    Extrude,
    Loft,
    Revolve,
    Vase,
    Sphere,
    Box,
    Cylinder,
    Cone,
    Torus,
    Plane,
    Move,
    Rotate,
    Scale,
    ScaleXyz,
    Mirror,
    Twist,
    Wave,
    LinearArray,
    RadialArray,
    Merge,
    Flatten,
    Graft,
    Output,
    /// User script (see `script.rs`). Added after `Output` to ease merging.
    Script,
    /// Instance of a cluster definition stored in `Graph::clusters` (see `cluster.rs`).
    Cluster,
    // List, number, pattern and print-checking nodes (see `gh_nodes.rs`). Appended at the
    // end so the serde names and the order of the older kinds stay as they were.
    ListItem,
    ListLength,
    ReverseList,
    SortList,
    CullPattern,
    ShiftList,
    ConcatList,
    SubList,
    Bounds,
    Remap,
    /// Typed formula of x, y, z, w; its text is kept in `Node::script`.
    Expression,
    Random,
    Populate,
    Noise,
    NoiseDeform,
    GraphProfile,
    Shell,
    OverhangCheck,
    Distance,
    PointComponent,
    /// Mesh file import (STL, OBJ or 3DM, see `import.rs`). The file path is kept in `Node::script`.
    ImportMesh,
    SimplifyTree,
    TrimTree,
    PruneTree,
    MergeTree,
    EntwineTree,
    FlipMatrix,
    UnflattenTree,
    PathMapper,
    PartitionList,
    TreeBranch,
    TreeItem,
    TreeStatistics,
    CullNth,
    CullIndex,
    DuplicateData,
    RepeatData,
    MassAddition,
    MassMultiplication,
    ReplaceItems,
    InsertItems,
    MemberIndex,
    RandomReduce,
    Jitter,
    // Mathematics mission: appended to preserve existing serialized node identities.
    Negate,
    Round,
    Floor,
    Ceiling,
    Exponential,
    Sinh,
    Cosh,
    Tanh,
    Degrees,
    Radians,
    Asin,
    Acos,
    Atan,
    SinRadians,
    CosRadians,
    TanRadians,
    Atan2,
    Root,
    Logarithm,
    Factorial,
    Clamp,
    Summation,
    Product,
    Average,
    Median,
    Variance,
    StdDeviation,
    GhRange,
    ConstructDomain,
    DomainEndpoint,
    DomainLength,
    EvaluateDomain,
    DivideDomain,
    DomainIntersection,
    DomainUnion,
    GraphMapper,
    BoolAnd,
    BoolOr,
    BoolXor,
    BoolNot,
    BoolNand,
    BoolNor,
    BoolXnor,
    Equals,
    LargerThan,
    SmallerThan,
    SetContains,
    SetUnion,
    SetIntersection,
    SetDifference,
    CreateSet,
    DuplicateDetection,
    ConstructVector,
    VectorComponent,
    UnitX,
    UnitY,
    UnitZ,
    VectorLength,
    Unitize,
    ReverseVector,
    DotProduct,
    CrossProduct,
    VectorAngle,
    VectorAddition,
    VectorSubtraction,
    VectorProjection,
    VectorBetweenPoints,
    RotateVector,
    ClosestPoint,
    PlaneProject,
    PlaneCoordinates,
    PlanePoint,
    PointInPlane,
    PlaneNormal3Pt,
    RandomNormal,
    VectorMultiply,
    VectorDivide,
    VectorAmplitude,
    Lerp,
    SmoothStep,
    BezierValue,
    NormalPdf,
    MatrixTranspose,
    MatrixMultiply,
    MatrixInverse,
    LinearSolve,
    FourierMagnitude,
    PlaneIntersectionPoint,
    PlaneIntersectionDirection,
    PlaneRotateAxis,
    PlaneAlignAxis,
    WorldPlaneAxis,
    ChangeBasis,
    // Procedural design (append-only serialized kinds).
    RectGrid,
    TriangularGrid,
    HexGrid,
    RadialGrid,
    HexPanels,
    TriPanels,
    Voronoi2d,
    ConvexHull2d,
    MultiAttractor,
    CurveAttractor,
    GridArray,
    PointArray,
    Rotate3d,
    Shear,
    Taper,
    FractalTree,
    CylinderWrap,
    Delaunay2d,
    PopulateMesh,
    CurveArray,
    NoiseField,
    LifeGrid,
    // Mesh and fabrication nodes; append-only serialized identifiers.
    MeshArea,
    MeshVolume,
    MeshCenter,
    MeshDimensions,
    MeshMass,
    MeshAudit,
    MeshVertices,
    MeshFaces,
    MeshNormals,
    MeshEdges,
    MeshBoundary,
    MeshClosest,
    MeshFlip,
    MeshWeldExact,
    MeshUnweld,
    MeshUnify,
    MeshSmooth,
    MeshSubdivide,
    MeshCatmullClark,
    MeshOnBed,
    MeshDeleteFace,
    MeshConstruct,
    MeshSelfContact,
    MeshThicknessSample,
    MeshBedFit,
    MeshCompact,
    MeshNonManifold,
    // Mathematical curve nodes: appended to preserve legacy serde names.
    CurveLine,
    CurveLineSdl,
    CurvePolyline,
    CurveCircleCnr,
    CurveCircleThree,
    CurveArc,
    CurveArcThree,
    CurveEllipse,
    CurveSpiral,
    CurveBezier,
    CurveNurbs,
    CurveWeightedNurbs,
    CurveInterpolate,
    CurveCircleInFrame,
    CurveArcInFrame,
    CurveEllipseInFrame,
    CurveRectangleInFrame,
    CurvePolygonInFrame,
    CurveLength,
    CurveEvaluate,
    CurveEvaluateLength,
    CurveClosestParameter,
    CurveClosestPoint,
    CurveStart,
    CurveEnd,
    CurveMiddle,
    CurveTangent,
    CurveCurvature,
    CurveDomain,
    CurveClosed,
    CurveDivide,
    CurveDivideLength,
    CurveSubcurve,
    CurveShatter,
    CurveReverse,
    CurveControls,
    CurveWeights,
    CurveKnots,
    CurveDegree,
    CurveInsertKnot,
    CurveOffsetPreview,
    CurveFrameX,
    CurveFrameY,
    CurveLineLine,
    CurveLinePlane,
    // Mathematical geometry, appended for stable old node ordering and names.
    PlaneSurface,
    NurbsPanel,
    BilinearSurface,
    CylinderSurface,
    FrustumSurface,
    SphereSurface,
    TorusSurface,
    EvaluateSurface,
    SurfaceDirection,
    SurfaceNormalLine,
    SurfaceArea,
    SurfaceClosestPoint,
    SurfaceIsoCurve,
    DivideSurface,
    SurfaceMesh,
    BrepBox,
    BrepVolume,
    BrepArea,
    BrepIntersection,
    BrepMove,
    BrepFaces,
    BrepEdges,
    BrepVertices,
    BrepMesh,
    NurbsVase,
    RuledSurface,
    SurfaceExtrude,
    BrepUnion,
    BrepDifference,
    BrepOffset,
    SurfaceGaussianCurvature,
    SurfaceMeanCurvature,
    SurfacePrincipalCurvatures,
    SurfaceInsertKnot,
    // Curve, tube, mesh-repair, transform and gyroid nodes (see `nodes_shape.rs`). Appended
    // after the kinds above; the serde names are the snake_case names of these variants.
    ArcCurve,
    Polyline,
    SmoothCurve,
    OffsetCurve,
    PointOnCurve,
    DivideCurve,
    Pipe,
    Sweep,
    SmoothMesh,
    Subdivide,
    WeldMesh,
    UnifyNormals,
    MeshInfo,
    // Same meaning as `Taper` but base/top scale ports; renamed to avoid a serde-name clash.
    TaperScale,
    Bend,
    // 3D grid; `GridArray` (generative) is the 2D one.
    GridArray3d,
    Gyroid,
    RevolvePoints,
    // Exact NURBS / B-rep / T-spline nodes on the vendored SolidCraft kernel (`nurbs_nodes`).
    ExactBox,
    ExactCylinder,
    ExactSphere,
    ExactExtrude,
    ExactRevolve,
    ExactLoft,
    ExactLoftSurface,
    ExactSweep1,
    ExactSweep2,
    ExactNetworkSurface,
    ExactRebuildCurve,
    ExactCurveCurve,
    ExactCurveBrep,
    ExactBrepBrep,
    ExactUnion,
    ExactDifference,
    ExactIntersection,
    ExactFillet,
    ExactChamfer,
    ExactShell,
    ExactCapHoles,
    ExactBrepMesh,
    ExactMove,
    ExactVolume,
    ExactStepExport,
    ExactStepImport,
    SolidcraftCommand,
    SubdBoxCage,
    SubdCylinderCage,
    SubdSubdivide,
    SubdCrease,
    SubdExtrudeFace,
    SubdToBrep,
    SubdToMesh,
    // G-code nodes (see `gcode_nodes.rs`); appended, serde names are snake_case.
    GcodePrinter,
    GcodeSlice,
    GcodeContour,
    GcodeSpiral,
    GcodeSort,
    GcodeSplit,
    GcodeExtrusion,
    GcodeSpeed,
    GcodeTemp,
    GcodeRetract,
    GcodeZHop,
    GcodeNonplanar,
    GcodeTexture,
    GcodeClay,
    GcodeStart,
    GcodeEnd,
    GcodeJoin,
    GcodeWrite,
    GcodePreview,
    GcodeEstimate,
    GcodeSafety,
    // Mathematical and biomorphic patterns (append-only IDs).
    Phyllotaxis,
    FibonacciSphere,
    RoseCurve,
    SuperformulaCurve,
    TorusKnot,
    Lissajous3d,
    HilbertCurve,
    KochSnowflake,
    SierpinskiCells,
    ReactionDiffusion,
    PoissonDisk2d,
    GcodeColorChange,
    GcodeColorGradient,
    // More exact NURBS / SubD nodes (`nurbs_nodes`), appended.
    SubdCageEdit,
    ExactTrimPlane,
    ExactFilletVariable,
    ExactOffsetSurface,
    ExactDraft,
    ExactMirror,
    ExactLinearArray,
    ExactPolarArray,
    ExactPipe,
    ExactPatch,
    ExactBlendCurve,
    ExactMatchCurve,
    ExactContinuity,
    ExactCurvatureComb,
    ExactOffsetCurve,
    /// Reroute dot placed on a wire (passes its input through unchanged), appended.
    Reroute,
    // Standard components that were missing (see `gh_gaps.rs`), appended.
    MathSquareRoot,
    MathSquare,
    MathCube,
    MathCubeRoot,
    MathLn,
    MathLog10,
    GateNand,
    GateNor,
    GateXnor,
    DomainIncludes,
    PointPolar,
    PointCylindrical,
    CurveArea,
    CurveAreaCentroid,
    CurveExplode,
    RotateDirection,
    ProjectToZ,
    // Mesh physics and mesh tools (`physics_nodes`), appended.
    PhysSpringRelax,
    PhysHang,
    PhysSoapFilm,
    PhysDrape,
    PhysMinimalSurface,
    MeshLoop,
    MeshSplitFaces,
    MeshTaubin,
    MeshRemesh,
    MeshFillHoles,
    MeshThicken,
    MeshOffset,
    // Sampled shape interpolation and panelization (append-only IDs).
    ShapeMorph,
    InsetCell,
    MeshFacePanels,
    MatterRotatingSquares,
    MatterExpansionRatio,
    MatterPlateContact,
    MatterInverseAngle,
    // Ornament nodes: append-only serialized identifiers.
    TruchetPattern,
    AsanohaPattern,
    ShippoPattern,
    PowerDiagram2d,
    LloydRelax2d,
    // Mathematical surfaces (analytic formulas, mesh outputs).
    Catenoid,
    Helicoid,
    EnneperSurface,
    MobiusStrip,
    KleinBottle,
    DiniSurface,
    // GENESIS: append-only stable serialized IDs.
    GenesisScopes,
    GenesisScopeIds,
    GenesisRelief,
    ExactTorus,
    OrigamiMiura,
    OrigamiMiuraCreases,
    // BioMorph growth (append-only serialized IDs).
    BioSpaceColonization,
    BioCoiledShell,
    // More standard components (`gh_gaps2`), appended.
    MathIntDivide,
    MathSimilar,
    MathPi,
    SetFibonacci,
    SetSortByKeys,
    SetSplitHead,
    SetSplitTail,
    SetStack,
    SetSymmetricDifference,
    SetIsSubset,
    PointMidpoint,
    PointCentroid,
    PointSort,
    PointCullDuplicates,
    CurveSimplify,
    CurveJoin,
    CurveClose,
    MoveAway,
    CenterToOrigin,
    MeshFaceAreas,
    MeshFaceCenters,
    MeshSplitParts,
    DisplayArrow,
    DisplayBoundingBox,
    DisplayAxes,
    SurfaceCorners,
    SurfaceBoundary,
    ExactSketch,
    ExactZebra,
    ExactDraftAnalysis,
    ExactDiagnose,
    SubdTsplinePatch,
    ExactThicken,
    SpurGearProfile,
    MeshBoundaryLoops,
    MeshIslands,
    MeshTopologyStats,
    // Computational mechanism design, appended for stable saved identifiers.
    MechSpurGearProfile,
    MechGearAngle,
    MechRackTravel,
    MechFourBar,
    MechSliderCrank,
    MechArm2r,
    MechArm2rInverse,
    MechJacobian2r,
    // Sets / Trees additions (`gh_sets`), appended.
    SetWeave,
    SetDispatch,
    SetSift,
    SetDeleteConsecutive,
    SetClosestMember,
    SetClosestIndex,
    SetReplaceMembers,
    SetCrossA,
    SetCrossB,
    SetMatchLength,
    StreamFilter,
    StreamGate,
    TreeClean,
    TreeReverseBranches,
    TreePathIndex,
    TreePathLength,
    TreeExplodeIndex,
    TreeMergeMany,
    // Params / Display / Mesh standard-style components (`gh_params_mesh`), appended.
    ParamInteger,
    ParamToggle,
    ParamRangeSlider,
    ParamMdSlider,
    ParamBoolean,
    ParamMesh,
    ParamCurve,
    ParamPoint,
    ParamNumberPanel,
    DisplayDots,
    DisplayPlaneFrame,
    DisplayLinearDimension,
    DisplayAngleArc,
    DisplayMeshNormals,
    DisplayGrid,
    DisplaySwitch,
    MeshVertexNormals,
    MeshFaceBoundaries,
    MeshEdgeLengths,
    MeshEdgeAngles,
    MeshSharpEdges,
    MeshVertexValence,
    MeshAngleDefect,
    MeshVolumeCentroid,
    MeshTriangleFrom3,
    MeshQuadFrom4,
    MeshFacetDome,
    MeshFaceRange,
    MeshDecimate,
    MeshRayHits,
    MeshInclusion,
    MeshPlaneSection,
    MeshEvalPoint,
    MeshFaceSlope,
    // Curve and surface components (`gh_curve_surface`), appended.
    CurveSegmentLengths,
    CurvePlanarCheck,
    CurveKinks,
    PointInCurve,
    CurveDistance,
    CurveNearestPoints,
    CurveSelfIntersection,
    CurveCircleCenter,
    CurveCircleRadius,
    CurveDivideDistance,
    CurveDashPattern,
    CurveContour,
    CurvePlaneIntersect,
    CurveSplitByPlane,
    CurveTrimEnds,
    CurveExtend,
    PolylineFillet,
    PolylineChamfer,
    CurveSeam,
    CurveToPolyline,
    PolylineCollapse,
    PolylineSmooth,
    CurveTween,
    CurveCatenary,
    RectangleTwoPoint,
    PolygonByEdge,
    ArcStartEndTangent,
    SurfaceSum,
    SurfaceEdge,
    SurfaceIsotrim,
    SurfaceTiles,
    SurfaceClosestUv,
    SurfacePlanarCheck,
    ExtrudeToPoint,
    CurveFitLine,
    CurveFitCircle,
    SurfaceFromGrid,
    // Missing Maths components (`gh_maths`), appended.
    MathGateMajority,
    MathLargerOrEqual,
    MathSmallerOrEqual,
    MathNotEqual,
    MathPow2,
    MathPow10,
    MathReciprocal,
    MathSinc,
    MathSecant,
    MathCosecant,
    MathCotangent,
    MathGoldenRatio,
    MathEpsilon,
    MathNaturalE,
    MathRightTriangle,
    MathTriangle,
    MathMassAddition,
    MathMassMultiplication,
    MathRelativeDifferences,
    MathBounds,
    MathTruncate,
    MathWeightedAverage,
    MathBlur,
    MathInterpolateData,
    MathConsecutiveDomains,
    MathFindDomain,
    MathDivideDomain2,
    MathIncludes2d,
    MathBounds2d,
    MatrixSwapRows,
    MatrixSwapColumns,
    // Vector, plane and point components (`gh_vector`), appended.
    VectorPlaneAngle,
    PointAngle3,
    VectorReflect,
    VectorPlaneProject,
    PointProjectAlong,
    PlaneFromNormal,
    PlaneOffsetNormal,
    PlaneFlip,
    PlaneDeconstruct,
    PlaneFromLinePoint,
    PlaneSignedDistance,
    PointsCollinear,
    PlaneFit,
    PointClosestN,
    PointGroups,
    VectorSum,
    MeshVertexNeighbours,
    MeshVertexFacets,
    MeshEdgeFacets,
    MeshFacetNeighbours,
    // Mesh contact / transverse plane split, append-only serialized IDs.
    MeshContactPairs,
    MeshSplitPlane,
    MeshOrthogonalUnion,
    MeshOrthogonalDifference,
    MeshOrthogonalIntersection,
    MeshExactContactPairs,
    CloudVoxelCentroids,
    CloudStatisticalFilter,
    CloudEstimateNormals,
    CloudPlaneDeviation,
    CloudDirectedDeviation,
    CloudDeviationRms,
    // Independent scalar fields and bounded implicit meshing.
    ImplicitFormula,
    ImplicitSchwarzP,
    ImplicitSchwarzD,
    ImplicitSmoothUnion,
    ImplicitSmoothDifference,
    ImplicitSmoothIntersection,
    ImplicitLattice,
    ImplicitMetaballs,
    ImplicitPerlinSurface,
    ImplicitCellularSurface,
    ImplicitSphereSdf,
    ImplicitBoxSdf,
    // Explicit mesh-only GPU preparation; appended to preserve saved identifiers.
    MeshGpuVertexFetch,
    MeshGpuCacheOptimize,
    MeshGpuCacheMissRatio,
    // Bounded scalar optimization and iteration.
    OptGridSearch,
    OptGradientDescent,
    OptAnnealing,
    OptParetoIndices,
    IterationRepeat,
    IterationUntil,
    // Sampled vector fields and procedural branching (append-only IDs).
    FieldPointChargeSample,
    FieldLineChargeSample,
    FieldSpinSample,
    FieldNoiseGradient,
    FieldCurlNoise2d,
    FieldCurlNoise3d,
    FieldCurlTrajectory,
    FieldVectorArrow,
    FieldCurlDeform,
    BioLSystemPlant,
    // Deterministic time, sunlight and view components (append-only IDs).
    DateFromYmd,
    DateFromYearDay,
    DateDissect,
    TimeFromHms,
    TimeDissect,
    TimeFromHours,
    TimeFromDays,
    CombineDateTime,
    OffsetDateTime,
    ElapsedTime,
    FrameTime,
    FramePulse,
    AnimationEase,
    AnimationKeyframe,
    MotionVelocity,
    MotionAcceleration,
    MotionTrajectory,
    SolarAzimuth,
    SolarAltitude,
    SolarDirection,
    SolarDailyPath,
    SolarAnalemma,
    SolarDaylightHours,
    SolarShadowPoint,
    CameraDirection,
    CameraParallelPoint,
    CameraPerspectivePoint,
    // Advanced solid editing (kernel evolution omega 07).
    ExactFilletG2,
    ExactFilletChord,
    ExactFilletEach,
    ExactChamferAngle,
    ExactChamferUnequal,
    ExactOffsetSolid,
    ExactMoveFaceNormal,
    ExactDeleteFace,
    ExactExtendSurface,
    ExactStitch,
    ExactOffsetSelectedSurface,
    // Affine transforms (append-only serialized IDs).
    OrientFrames,
    OrientDirectionAtPoints,
    ProjectPlane,
    ProjectAlongPlane,
    BoxMapAxisAligned,
    // Implicit fields: graded TPMS and signed-distance blends (append-only IDs).
    TpmsLattice,
    ImplicitBlend,
    // Independent XPBD form finding; append for stable saved identifiers.
    PhysXpbdCloth,
    NetRelax,
    NetForces,
    NetForceDensity,
    PanelPlanarize,
    MeshShrinkWrap,
    // Reworked from closed PRs #50 / #7 / #9 (`gh_extra`), appended.
    PointBarycentric,
    PointToPolar,
    PointsToNumbers,
    NumbersToPoints,
    SetDisjoint,
    BoxArray,
    CameraObscura,
    CurveTangentAtLength,
    CurveShortestSegment,
    CurveLongestSegment,
    CurvePolygonCenterVertices,
    CurvePolygonCenterEdges,
    CurveRectangleThree,
    CurveIncircle,
    CurveInEllipse,
    CurveLineFour,
    CurveCircleCircleXy,
    CurveOrientationXy,
    CurvePlaneNormal,
    CurveHorizontalFrameX,
    CurveFrameCircle,
    MeshFaceAspectRatio,
    MeshDeleteFaces,
    MeshDeleteVertices,
    MeshCullFaces,
    MeshCullVertices,
    MeshInteriorEdges,
    MeshFaceCircles,
    MeshTriangle,
    MeshQuad,
    // Scientific computing: append stable serialized identifiers.
    ScientificLeastSquares,
    ScientificPolynomialFit,
    ScientificSparseMatVec,
    ScientificParetoIndices,
    ScientificBoxLeastSquares,
    ScientificBoxConvergence,
    ScientificSampleIntegral,
    // Intrinsic mesh fields (append-only IDs).
    MeshGeodesicContours,
    MeshGeodesicRipple,
    MeshDiffuseRelief,
    ExactBlendSurface,
    ExactMatchSurface,
    ExactTrimByPlane,
    ExactSeamReport,
    ExactSeamEdges,
    ExactSeamMarkers,
    ExactCurvatureMap,
    PhysSphereDrop,
    ManifoldMeshBoolean,
    // Native B-rep editing, appended.
    ExactBrepFaces,
    ExactBrepVertices,
    ExactBrepFaceEdges,
    ExactBrepFaceNeighbors,
    ExactBrepTopologyClosed,
    ExactRemoveFace,
    ExactHealFace,
    ExactUntrimFace,
    ExactReverseSheet,
    // Mass properties, appended.
    ExactArea,
    ExactCentroid,
    // Healing bridge, appended.
    ExactHeal,
    // Tree path mask (`gh_tree_mask`), appended.
    SplitTree,
    // SDF hollow shells and lattice types, appended.
    ImplicitHollowSphere,
    ImplicitHollowBox,
    ImplicitLatticeType,
    // Loop history and evolution solver, appended.
    IterationHistory,
    OptEvolution,
    // Trigger, timer and invert (counter-driven, no wall clock), appended.
    ManualTrigger,
    Timer,
    Invert,
    // Flow and pull, appended.
    FlowMesh,
    FlowCurve,
    PullCurveToMesh,
    /// Remote parameter: publishes its input under the name in `Node::script` (see `remote_nodes.rs`).
    RemoteSend,
    /// Remote parameter: outputs the value of the sender with the same name.
    RemoteReceive,
    // Differential surface measurements, appended.
    SurfacePrincipalLines,
    SurfaceCurvatureDirections,
    SurfacePrincipalTrace,
    SurfaceNormalCurvature,
    SurfaceGeodesic,
    SurfaceUvCondition,
    // Minimum wall thickness colour check (per-face classes), appended.
    MeshMinThickness,
    // Axis-wise tolerance and shrink compensation (`mesh_fabrication`), appended.
    MeshTolerance,
    // Quaternion and coordinate adapters, appended.
    QuaternionCoefficients,
    QuaternionAxisAngle,
    QuaternionYawPitchRoll,
    QuaternionUnitize,
    QuaternionInverse,
    QuaternionMultiply,
    QuaternionSlerp,
    QuaternionDistance,
    QuaternionRotatePoints,
    QuaternionToYawPitchRoll,
    PointToCylindrical,
    PointToSpherical,
    PlaneEquationAxis,
    // Support candidates for overhangs (`gh_params_mesh`), appended.
    MeshSupportColumns,
    // Curve torsion and surface U/V transpose, appended.
    CurveTorsion,
    SurfaceTranspose,
    // Trim by another B-rep's face (extended surface), appended.
    ExactTrimByFace,
    // Hollow a solid while opening several faces, appended.
    ExactShellMulti,
    // Trim two one-face sheets by each other, appended.
    ExactMutualTrim,
    // Woven ribbon surfaces (Loom), appended.
    Weave,
    // Planar B-rep import from Rhino `.3dm`, appended.
    Exact3dmImport,
    // Trim by another B-rep's face while keeping several picked regions, appended.
    ExactTrimRegions,
    // Sets: majority membership across three input sets (append-only serialized ID).
    SetMajority,
    // Trim by a planar curve swept along a direction (its plane normal by default), appended.
    ExactTrimByCurve,
    // Three-point orientation and affine matrix application, appended.
    OrientThreePoints,
    ApplyAffineMatrix,
    // Surface analysis adapters (no new geometry representations).
    SurfaceFrameAt,
    SurfaceClosestDistance,
    SurfaceDomainBounds,
    SurfacePrincipalDirection,
    // Surface parameter editing, appended to preserve saved node IDs.
    SurfaceReverseUv,
    SurfaceReparameterize,
    // Read-only manufacturing diagnostics (append-only).
    PrintPreflight,
    PrintRiskFaces,
    // Structured mesh generation (triangle-backed, legacy primitives unchanged).
    MeshPlaneGrid,
    MeshBoxGrid,
    MeshCylinderGrid,
    MeshFromGrid,
    MeshConstructQuads,
    // Bounded design simulation adapters (append-only serialized kinds).
    SimGrayScottField,
    SimLife3d,
    SimPhysarumPoints,
    SimCellDivision,
    SimBallistic,
    SimMagneticTrajectory,
    SimFlock,
    SimSphParticles,
    SimSphDensity,
    SimSphPressure,
    SimPhysarumField,
    SimMyceliumNetwork,
    SimSphVelocity,
    // Bounded scientific design adapters (append-only serialized IDs).
    ScientificTapeGradient,
    ScientificTapeHessian,
    ScientificTensorAxisSum,
    ScientificOdeLinear,
    ScientificHeat1d,
    ScientificCantilever,
    ScientificTruss2d,
    ScientificThermalResistance,
    ScientificRobotYawFk,
    ScientificRobotYawIk,
    ScientificRobotTrajectory,
    ScientificRobot2rClearance,
    ScientificImageLuminance,
    ScientificImageContours,
    ScientificImageHeightMesh,
    ScientificAssemblyConnections,
    ScientificCirclePacking,
    ScientificMeshFrameRods,
    ScientificLocalDeform,
    ScientificAssemblyBlocks,
    ScientificTapeJacobian,
    ScientificImageResample,
    ScientificTruss2dForces,
    // Bounded lattice, substitution tiling and planar textile generators, appended.
    CrystalGrid,
    PenroseTriangles,
    TextilePlainWeave,
    // Signed path removal (Grasshopper Shift Paths), appended.
    ShiftPaths,
    // Typed input holders and bounded numeric selection (Params), appended.
    ParamVector,
    ParamSurface,
    ParamBrep,
    ParamSolid,
    ParamGeometry,
    ParamValueList,
    // Read-only preview of the existing B-rep repair operation, appended.
    ExactHealReport,
    // GH2 Surface Domains, with a separate legacy V adapter.
    SurfaceDomain,
    SurfaceDomainV,
    // Pilot hole diameters for tapped holes and heat-set inserts, appended.
    ScrewHoleDiameter,
    // Native plane value: build from three points, and take parts back out, appended.
    ConstructPlane,
    DeconstructPlane,
    // Display-only ARGB numbers and curve annotations, appended.
    DisplayColorSwatch,
    DisplayColorRgb,
    DisplayColorHsv,
    DisplayColorGradient,
    DisplayColorMix,
    DisplayColorChannel,
    DisplayNumericTag,
    DisplayPointIndices,
    // HSL construction; appended to preserve serialized NodeKind identifiers.
    DisplayColorHsl,
    // Bridge-span speed and fan override for G-code, appended.
    GcodeBridge,
    // SubD primitives (stage 1 of the SolidCraft Forms import), appended.
    SubdPlaneCage,
    SubdQuadballCage,
    // Local-coordinate affine transforms; preserve existing serialized kinds.
    MoveByVector,
    RotateInPlane,
    ScaleAtPoint,
    ScaleInFrame,
    MirrorInPlane,
    ShearInFrame,
    BoxMapOriented,
    // Soft control-point moves for NURBS curves and surfaces, appended.
    CurveSoftMove,
    SurfaceSoftMove,
    // Print preparation nodes (#1156), appended.
    GcodeHeightColorPlan,
    PrintAxisCompensation,
    PrintCalibrationCoupon,
    PrintSnapFit,
    PrintScrewHole,
    // Adaptive knot removal with a whole-curve position bound.
    CurveReduceKnots,
    // Cluster loop: repeats a definition N times, appended (see `cluster.rs`).
    ClusterLoop,
    // Curve/surface compatibility adapters, appended for saved ID stability.
    CurveProjectToPlane,
    CurveSplitAtCurve,
    CurveTweenThrough,
    BoundarySurfaces,
    CurveExtremeInDirection,
    CurveSideInPlane,
    CurveFilletAtParameter,
    // Cantilever snap-fit hook profile with a strain check, appended.
    SnapFitHook,
    // G-code path and travel optimisation (`gcode_job`), appended.
    GcodeOptimize,
    // Path and Null values (#401), appended.
    NullValue,
    ConstructPath,
    PathCompare,
    IsNull,
    ReplaceNull,
    ReplacePaths,
    // Intersect component adapters (single-output companions, #405), appended.
    ExactCurveCurveParamA,
    ExactCurveCurveParamB,
    ExactCurveCurveEventKind,
    MeshRayFirst,
    MeshRayHit,
    BrepPlaneSectionApprox,
    CurvePlaneFramePoints,
    CurvePlaneFrameParams,
    CurvePlaneFrameUv,
    // Branch-local sample quantiles (Quartiles, Percentile), appended.
    Quartiles,
    Percentile,
    // Session Data Recorder (#695), appended.
    DataRecorder,
    // Indexed mesh topology query outputs, appended.
    MeshVertexValenceAt,
    MeshFaceComponentIds,
    MeshBoundaryLoopIndices,
    // Stateful data barrier, appended for stable legacy registry order.
    DataDam,
    // Dense row-major matrix operations, appended.
    MatrixAdd,
    MatrixDeterminant,
    // Scalar numeric rounding, appended to preserve existing serialized identities.
    Truncate,
    RoundToMultiple,
    // GH1 Curve Extremes: plane-normal high/low selections (single-output compatibility mode).
    CurveExtremes,
    // Split a curve at its intersections with another curve, appended.
    CurveSplitByCurve,
    // Text values and the 文字列 nodes (`text_nodes.rs`), appended.
    TextPanel,
    TextJoin,
    TextSplit,
    TextLength,
    TextCase,
    TextReplace,
    TextFormat,
    TextJoinList,
    TextSubstring,
    TextMatch,
    TextTrim,
    TextFormatList,
    // 2D offset of planar curves with arcs, multiple offsets; appended.
    CurveOffset2d,
    // Composable physical goals, solver and result readers. Append only.
    GoalAnchor,
    GoalLength,
    GoalAngle,
    GoalHinge,
    GoalCoplanar,
    GoalCocircular,
    GoalEqualLength,
    GoalOnCurve,
    GoalOnPlane,
    GoalOnMesh,
    GoalLoad,
    GoalPressure,
    GoalSmooth,
    GoalSpheres,
    GoalFloor,
    GoalBox,
    GoalPlanarQuad,
    GoalDevelopable,
    GoalCombine,
    GoalSolver,
    SolverPoints,
    SolverCurves,
    SolverMeshes,
    SolverResiduals,
    SolverIterations,
    SolverConverged,
    SolverReport,
}
impl NodeKind {
    /// Integer is a cast, as in Grasshopper: a wired fraction is rounded by
    /// the node, while the value stored on the node itself stays whole.
    pub(crate) fn rounds_wired_numbers(self) -> bool {
        self == Self::ParamInteger
    }

    /// Preserve the input keys used by the independent generative-design mission.
    /// ClosestPoint is one operation in the unified registry; canonical keys are
    /// candidates/queries. Unknown keys remain unknown and are still rejected.
    pub fn canonical_input_key(self, key: &str) -> &str {
        match (self, key) {
            (Self::ClosestPoint, "points") => "candidates",
            (Self::ClosestPoint, "targets") => "queries",
            _ => key,
        }
    }

    /// Legacy names of kinds that the library now offers under one canonical node.
    /// They stay in the enum (and keep computing as before) so saved `.morph` files
    /// load unchanged, but the shelf, search and suggestions no longer offer them.
    /// Canonical targets: TPMS lattice (Schwarz P/D), Implicit blend (smooth union),
    /// Scientific Pareto indices (2 or more objectives).
    pub fn is_library_alias(self) -> bool {
        matches!(
            self,
            Self::ImplicitSchwarzP
                | Self::ImplicitSchwarzD
                | Self::ImplicitSmoothUnion
                | Self::OptParetoIndices
        )
    }

    /// The node kinds offered in the library, in `all()` order without the aliases.
    pub fn library() -> Vec<Self> {
        Self::all()
            .iter()
            .copied()
            .filter(|kind| !kind.is_library_alias())
            .collect()
    }

    pub fn all() -> &'static [Self] {
        &[
            Self::Number,
            Self::Add,
            Self::Multiply,
            Self::Divide,
            Self::Subtract,
            Self::Power,
            Self::Abs,
            Self::Min,
            Self::Max,
            Self::Modulo,
            Self::Sine,
            Self::Series,
            Self::Range,
            Self::Point,
            Self::Circle,
            Self::Polygon,
            Self::Star,
            Self::Rectangle,
            Self::Helix,
            Self::Extrude,
            Self::Loft,
            Self::Revolve,
            Self::Vase,
            Self::Sphere,
            Self::Box,
            Self::Cylinder,
            Self::Cone,
            Self::Torus,
            Self::Plane,
            Self::Move,
            Self::Rotate,
            Self::Scale,
            Self::ScaleXyz,
            Self::Mirror,
            Self::Twist,
            Self::Wave,
            Self::LinearArray,
            Self::RadialArray,
            Self::Merge,
            Self::Flatten,
            Self::Graft,
            Self::Output,
            Self::Script,
            // `Cluster` is intentionally not listed: it is created from a definition.
            Self::ListItem,
            Self::ListLength,
            Self::ReverseList,
            Self::SortList,
            Self::CullPattern,
            Self::ShiftList,
            Self::ConcatList,
            Self::SubList,
            Self::Bounds,
            Self::Remap,
            Self::Expression,
            Self::Random,
            Self::Populate,
            Self::Noise,
            Self::NoiseDeform,
            Self::GraphProfile,
            Self::Shell,
            Self::OverhangCheck,
            Self::Distance,
            Self::PointComponent,
            Self::ImportMesh,
            Self::SimplifyTree,
            Self::TrimTree,
            Self::PruneTree,
            Self::MergeTree,
            Self::EntwineTree,
            Self::FlipMatrix,
            Self::UnflattenTree,
            Self::PathMapper,
            Self::PartitionList,
            Self::TreeBranch,
            Self::TreeItem,
            Self::TreeStatistics,
            Self::CullNth,
            Self::CullIndex,
            Self::DuplicateData,
            Self::RepeatData,
            Self::MassAddition,
            Self::MassMultiplication,
            Self::ReplaceItems,
            Self::InsertItems,
            Self::MemberIndex,
            Self::RandomReduce,
            Self::Jitter,
            Self::Negate,
            Self::Round,
            Self::Floor,
            Self::Ceiling,
            Self::Exponential,
            Self::Sinh,
            Self::Cosh,
            Self::Tanh,
            Self::Degrees,
            Self::Radians,
            Self::Asin,
            Self::Acos,
            Self::Atan,
            Self::SinRadians,
            Self::CosRadians,
            Self::TanRadians,
            Self::Atan2,
            Self::Root,
            Self::Logarithm,
            Self::Factorial,
            Self::Clamp,
            Self::Summation,
            Self::Product,
            Self::Average,
            Self::Median,
            Self::Variance,
            Self::StdDeviation,
            Self::GhRange,
            Self::ConstructDomain,
            Self::DomainEndpoint,
            Self::DomainLength,
            Self::EvaluateDomain,
            Self::DivideDomain,
            Self::DomainIntersection,
            Self::DomainUnion,
            Self::GraphMapper,
            Self::BoolAnd,
            Self::BoolOr,
            Self::BoolXor,
            Self::BoolNot,
            Self::BoolNand,
            Self::BoolNor,
            Self::BoolXnor,
            Self::Equals,
            Self::LargerThan,
            Self::SmallerThan,
            Self::SetContains,
            Self::SetUnion,
            Self::SetIntersection,
            Self::SetDifference,
            Self::CreateSet,
            Self::DuplicateDetection,
            Self::ConstructVector,
            Self::VectorComponent,
            Self::UnitX,
            Self::UnitY,
            Self::UnitZ,
            Self::VectorLength,
            Self::Unitize,
            Self::ReverseVector,
            Self::DotProduct,
            Self::CrossProduct,
            Self::VectorAngle,
            Self::VectorAddition,
            Self::VectorSubtraction,
            Self::VectorProjection,
            Self::VectorBetweenPoints,
            Self::RotateVector,
            Self::ClosestPoint,
            Self::PlaneProject,
            Self::PlaneCoordinates,
            Self::PlanePoint,
            Self::PointInPlane,
            Self::PlaneNormal3Pt,
            Self::RandomNormal,
            Self::VectorMultiply,
            Self::VectorDivide,
            Self::VectorAmplitude,
            Self::Lerp,
            Self::SmoothStep,
            Self::BezierValue,
            Self::NormalPdf,
            Self::MatrixTranspose,
            Self::MatrixMultiply,
            Self::MatrixInverse,
            Self::LinearSolve,
            Self::FourierMagnitude,
            Self::PlaneIntersectionPoint,
            Self::PlaneIntersectionDirection,
            Self::PlaneRotateAxis,
            Self::PlaneAlignAxis,
            Self::WorldPlaneAxis,
            Self::ChangeBasis,
            Self::RectGrid,
            Self::TriangularGrid,
            Self::HexGrid,
            Self::RadialGrid,
            Self::HexPanels,
            Self::TriPanels,
            Self::Voronoi2d,
            Self::ConvexHull2d,
            Self::MultiAttractor,
            Self::CurveAttractor,
            Self::GridArray,
            Self::PointArray,
            Self::Rotate3d,
            Self::Shear,
            Self::Taper,
            Self::FractalTree,
            Self::CylinderWrap,
            Self::Delaunay2d,
            Self::PopulateMesh,
            Self::CurveArray,
            Self::NoiseField,
            Self::LifeGrid,
            Self::MeshArea,
            Self::MeshVolume,
            Self::MeshCenter,
            Self::MeshDimensions,
            Self::MeshMass,
            Self::MeshAudit,
            Self::MeshVertices,
            Self::MeshFaces,
            Self::MeshNormals,
            Self::MeshEdges,
            Self::MeshBoundary,
            Self::MeshClosest,
            Self::MeshFlip,
            Self::MeshWeldExact,
            Self::MeshUnweld,
            Self::MeshUnify,
            Self::MeshSmooth,
            Self::MeshSubdivide,
            Self::MeshCatmullClark,
            Self::MeshOnBed,
            Self::MeshDeleteFace,
            Self::MeshConstruct,
            Self::MeshSelfContact,
            Self::MeshThicknessSample,
            Self::MeshBedFit,
            Self::MeshCompact,
            Self::MeshNonManifold,
            Self::CurveLine,
            Self::CurveLineSdl,
            Self::CurvePolyline,
            Self::CurveCircleCnr,
            Self::CurveCircleThree,
            Self::CurveArc,
            Self::CurveArcThree,
            Self::CurveEllipse,
            Self::CurveSpiral,
            Self::CurveBezier,
            Self::CurveNurbs,
            Self::CurveWeightedNurbs,
            Self::CurveInterpolate,
            Self::CurveCircleInFrame,
            Self::CurveArcInFrame,
            Self::CurveEllipseInFrame,
            Self::CurveRectangleInFrame,
            Self::CurvePolygonInFrame,
            Self::CurveLength,
            Self::CurveEvaluate,
            Self::CurveEvaluateLength,
            Self::CurveClosestParameter,
            Self::CurveClosestPoint,
            Self::CurveStart,
            Self::CurveEnd,
            Self::CurveMiddle,
            Self::CurveTangent,
            Self::CurveCurvature,
            Self::CurveDomain,
            Self::CurveClosed,
            Self::CurveDivide,
            Self::CurveDivideLength,
            Self::CurveSubcurve,
            Self::CurveShatter,
            Self::CurveReverse,
            Self::CurveControls,
            Self::CurveWeights,
            Self::CurveKnots,
            Self::CurveDegree,
            Self::CurveInsertKnot,
            Self::CurveOffsetPreview,
            Self::CurveFrameX,
            Self::CurveFrameY,
            Self::CurveLineLine,
            Self::CurveLinePlane,
            Self::PlaneSurface,
            Self::NurbsPanel,
            Self::BilinearSurface,
            Self::CylinderSurface,
            Self::FrustumSurface,
            Self::SphereSurface,
            Self::TorusSurface,
            Self::EvaluateSurface,
            Self::SurfaceDirection,
            Self::SurfaceNormalLine,
            Self::SurfaceArea,
            Self::SurfaceClosestPoint,
            Self::SurfaceIsoCurve,
            Self::DivideSurface,
            Self::SurfaceMesh,
            Self::BrepBox,
            Self::BrepVolume,
            Self::BrepArea,
            Self::BrepIntersection,
            Self::BrepMove,
            Self::BrepFaces,
            Self::BrepEdges,
            Self::BrepVertices,
            Self::BrepMesh,
            Self::NurbsVase,
            Self::RuledSurface,
            Self::SurfaceExtrude,
            Self::BrepUnion,
            Self::BrepDifference,
            Self::BrepOffset,
            Self::SurfaceGaussianCurvature,
            Self::SurfaceMeanCurvature,
            Self::SurfacePrincipalCurvatures,
            Self::SurfacePrincipalLines,
            Self::SurfaceCurvatureDirections,
            Self::SurfacePrincipalTrace,
            Self::SurfaceNormalCurvature,
            Self::SurfaceGeodesic,
            Self::SurfaceUvCondition,
            Self::SurfaceInsertKnot,
            Self::MeshMinThickness,
            Self::ArcCurve,
            Self::Polyline,
            Self::SmoothCurve,
            Self::OffsetCurve,
            Self::PointOnCurve,
            Self::DivideCurve,
            Self::Pipe,
            Self::Sweep,
            Self::SmoothMesh,
            Self::Subdivide,
            Self::WeldMesh,
            Self::UnifyNormals,
            Self::MeshInfo,
            Self::TaperScale,
            Self::Bend,
            Self::GridArray3d,
            Self::Gyroid,
            Self::RevolvePoints,
            Self::ExactBox,
            Self::ExactCylinder,
            Self::ExactSphere,
            Self::ExactExtrude,
            Self::ExactRevolve,
            Self::ExactLoft,
            Self::ExactLoftSurface,
            Self::ExactSweep1,
            Self::ExactSweep2,
            Self::ExactNetworkSurface,
            Self::ExactRebuildCurve,
            Self::ExactCurveCurve,
            Self::ExactCurveBrep,
            Self::ExactBrepBrep,
            Self::ExactUnion,
            Self::ExactDifference,
            Self::ExactIntersection,
            Self::ExactFillet,
            Self::ExactChamfer,
            Self::ExactShell,
            Self::ExactCapHoles,
            Self::ExactBrepMesh,
            Self::ExactMove,
            Self::ExactVolume,
            Self::ExactStepExport,
            Self::ExactStepImport,
            Self::SolidcraftCommand,
            Self::SubdBoxCage,
            Self::SubdCylinderCage,
            Self::SubdSubdivide,
            Self::SubdCrease,
            Self::SubdExtrudeFace,
            Self::SubdToBrep,
            Self::SubdToMesh,
            Self::GcodePrinter,
            Self::GcodeSlice,
            Self::GcodeContour,
            Self::GcodeSpiral,
            Self::GcodeSort,
            Self::GcodeSplit,
            Self::GcodeExtrusion,
            Self::GcodeSpeed,
            Self::GcodeTemp,
            Self::GcodeRetract,
            Self::GcodeZHop,
            Self::GcodeNonplanar,
            Self::GcodeTexture,
            Self::GcodeClay,
            Self::GcodeStart,
            Self::GcodeEnd,
            Self::GcodeJoin,
            Self::GcodeWrite,
            Self::GcodePreview,
            Self::GcodeEstimate,
            Self::GcodeSafety,
            Self::Phyllotaxis,
            Self::FibonacciSphere,
            Self::RoseCurve,
            Self::SuperformulaCurve,
            Self::TorusKnot,
            Self::Lissajous3d,
            Self::HilbertCurve,
            Self::KochSnowflake,
            Self::SierpinskiCells,
            Self::ReactionDiffusion,
            Self::PoissonDisk2d,
            Self::GcodeColorChange,
            Self::GcodeColorGradient,
            Self::SubdCageEdit,
            Self::ExactTrimPlane,
            Self::ExactFilletVariable,
            Self::ExactOffsetSurface,
            Self::ExactDraft,
            Self::ExactMirror,
            Self::ExactLinearArray,
            Self::ExactPolarArray,
            Self::ExactPipe,
            Self::ExactPatch,
            Self::ExactBlendCurve,
            Self::ExactMatchCurve,
            Self::ExactContinuity,
            Self::ExactCurvatureComb,
            Self::ExactOffsetCurve,
            Self::Reroute,
            Self::MathSquareRoot,
            Self::MathSquare,
            Self::MathCube,
            Self::MathCubeRoot,
            Self::MathLn,
            Self::MathLog10,
            Self::GateNand,
            Self::GateNor,
            Self::GateXnor,
            Self::DomainIncludes,
            Self::PointPolar,
            Self::PointCylindrical,
            Self::CurveArea,
            Self::CurveAreaCentroid,
            Self::CurveExplode,
            Self::RotateDirection,
            Self::ProjectToZ,
            Self::PhysSpringRelax,
            Self::PhysHang,
            Self::PhysSoapFilm,
            Self::PhysDrape,
            Self::PhysSphereDrop,
            Self::PhysMinimalSurface,
            Self::MeshLoop,
            Self::MeshSplitFaces,
            Self::MeshTaubin,
            Self::MeshRemesh,
            Self::MeshFillHoles,
            Self::ManifoldMeshBoolean,
            Self::MeshThicken,
            Self::MeshOffset,
            Self::ShapeMorph,
            Self::InsetCell,
            Self::MeshFacePanels,
            Self::MatterRotatingSquares,
            Self::MatterExpansionRatio,
            Self::MatterPlateContact,
            Self::MatterInverseAngle,
            Self::TruchetPattern,
            Self::AsanohaPattern,
            Self::ShippoPattern,
            Self::PowerDiagram2d,
            Self::LloydRelax2d,
            Self::Catenoid,
            Self::Helicoid,
            Self::EnneperSurface,
            Self::MobiusStrip,
            Self::KleinBottle,
            Self::DiniSurface,
            Self::GenesisScopes,
            Self::GenesisScopeIds,
            Self::GenesisRelief,
            Self::ExactTorus,
            Self::OrigamiMiura,
            Self::OrigamiMiuraCreases,
            Self::BioSpaceColonization,
            Self::BioCoiledShell,
            Self::MathIntDivide,
            Self::MathSimilar,
            Self::MathPi,
            Self::SetFibonacci,
            Self::SetSortByKeys,
            Self::SetSplitHead,
            Self::SetSplitTail,
            Self::SetStack,
            Self::SetSymmetricDifference,
            Self::SetIsSubset,
            Self::PointMidpoint,
            Self::PointCentroid,
            Self::PointSort,
            Self::PointCullDuplicates,
            Self::CurveSimplify,
            Self::CurveJoin,
            Self::CurveClose,
            Self::MoveAway,
            Self::CenterToOrigin,
            Self::MeshFaceAreas,
            Self::MeshFaceCenters,
            Self::MeshSplitParts,
            Self::DisplayArrow,
            Self::DisplayBoundingBox,
            Self::DisplayAxes,
            Self::SurfaceCorners,
            Self::SurfaceBoundary,
            Self::ExactSketch,
            Self::ExactZebra,
            Self::ExactDraftAnalysis,
            Self::ExactDiagnose,
            Self::SubdTsplinePatch,
            Self::SubdPlaneCage,
            Self::SubdQuadballCage,
            Self::ExactThicken,
            Self::SpurGearProfile,
            Self::MeshBoundaryLoops,
            Self::MeshIslands,
            Self::MeshTopologyStats,
            Self::MeshTolerance,
            Self::MechSpurGearProfile,
            Self::MechGearAngle,
            Self::MechRackTravel,
            Self::MechFourBar,
            Self::MechSliderCrank,
            Self::MechArm2r,
            Self::MechArm2rInverse,
            Self::MechJacobian2r,
            Self::SetWeave,
            Self::SetDispatch,
            Self::SetSift,
            Self::SetDeleteConsecutive,
            Self::SetClosestMember,
            Self::SetClosestIndex,
            Self::SetReplaceMembers,
            Self::SetCrossA,
            Self::SetCrossB,
            Self::SetMatchLength,
            Self::StreamFilter,
            Self::StreamGate,
            Self::TreeClean,
            Self::TreeReverseBranches,
            Self::TreePathIndex,
            Self::TreePathLength,
            Self::TreeExplodeIndex,
            Self::TreeMergeMany,
            Self::ParamInteger,
            Self::ParamToggle,
            Self::ParamRangeSlider,
            Self::ParamMdSlider,
            Self::ParamBoolean,
            Self::ParamMesh,
            Self::ParamCurve,
            Self::ParamPoint,
            Self::ParamNumberPanel,
            Self::DisplayDots,
            Self::DisplayPlaneFrame,
            Self::DisplayLinearDimension,
            Self::DisplayAngleArc,
            Self::DisplayMeshNormals,
            Self::DisplayGrid,
            Self::DisplaySwitch,
            Self::MeshVertexNormals,
            Self::MeshFaceBoundaries,
            Self::MeshEdgeLengths,
            Self::MeshEdgeAngles,
            Self::MeshSharpEdges,
            Self::MeshVertexValence,
            Self::MeshAngleDefect,
            Self::MeshVolumeCentroid,
            Self::MeshTriangleFrom3,
            Self::MeshQuadFrom4,
            Self::MeshFacetDome,
            Self::MeshFaceRange,
            Self::MeshDecimate,
            Self::MeshRayHits,
            Self::MeshInclusion,
            Self::MeshPlaneSection,
            Self::MeshEvalPoint,
            Self::MeshFaceSlope,
            Self::CurveSegmentLengths,
            Self::CurvePlanarCheck,
            Self::CurveKinks,
            Self::PointInCurve,
            Self::CurveDistance,
            Self::CurveNearestPoints,
            Self::CurveSelfIntersection,
            Self::CurveCircleCenter,
            Self::CurveCircleRadius,
            Self::CurveDivideDistance,
            Self::CurveDashPattern,
            Self::CurveContour,
            Self::CurvePlaneIntersect,
            Self::CurveSplitByPlane,
            Self::CurveTrimEnds,
            Self::CurveExtend,
            Self::PolylineFillet,
            Self::PolylineChamfer,
            Self::CurveSeam,
            Self::CurveToPolyline,
            Self::PolylineCollapse,
            Self::PolylineSmooth,
            Self::CurveTween,
            Self::CurveCatenary,
            Self::RectangleTwoPoint,
            Self::PolygonByEdge,
            Self::ArcStartEndTangent,
            Self::SurfaceSum,
            Self::SurfaceEdge,
            Self::SurfaceIsotrim,
            Self::SurfaceTiles,
            Self::SurfaceClosestUv,
            Self::SurfacePlanarCheck,
            Self::ExtrudeToPoint,
            Self::CurveFitLine,
            Self::CurveFitCircle,
            Self::SurfaceFromGrid,
            Self::MathGateMajority,
            Self::MathLargerOrEqual,
            Self::MathSmallerOrEqual,
            Self::MathNotEqual,
            Self::MathPow2,
            Self::MathPow10,
            Self::MathReciprocal,
            Self::MathSinc,
            Self::MathSecant,
            Self::MathCosecant,
            Self::MathCotangent,
            Self::MathGoldenRatio,
            Self::MathEpsilon,
            Self::MathNaturalE,
            Self::MathRightTriangle,
            Self::MathTriangle,
            Self::MathMassAddition,
            Self::MathMassMultiplication,
            Self::MathRelativeDifferences,
            Self::MathBounds,
            Self::MathTruncate,
            Self::MathWeightedAverage,
            Self::MathBlur,
            Self::MathInterpolateData,
            Self::MathConsecutiveDomains,
            Self::MathFindDomain,
            Self::MathDivideDomain2,
            Self::MathIncludes2d,
            Self::MathBounds2d,
            Self::MatrixSwapRows,
            Self::MatrixSwapColumns,
            Self::VectorPlaneAngle,
            Self::PointAngle3,
            Self::VectorReflect,
            Self::VectorPlaneProject,
            Self::PointProjectAlong,
            Self::PlaneFromNormal,
            Self::PlaneOffsetNormal,
            Self::PlaneFlip,
            Self::PlaneDeconstruct,
            Self::PlaneFromLinePoint,
            Self::PlaneSignedDistance,
            Self::PointsCollinear,
            Self::PlaneFit,
            Self::PointClosestN,
            Self::PointGroups,
            Self::VectorSum,
            Self::MeshVertexNeighbours,
            Self::MeshVertexFacets,
            Self::MeshEdgeFacets,
            Self::MeshFacetNeighbours,
            Self::MeshContactPairs,
            Self::MeshSplitPlane,
            Self::MeshOrthogonalUnion,
            Self::MeshOrthogonalDifference,
            Self::MeshOrthogonalIntersection,
            Self::MeshExactContactPairs,
            Self::CloudVoxelCentroids,
            Self::CloudStatisticalFilter,
            Self::CloudEstimateNormals,
            Self::CloudPlaneDeviation,
            Self::CloudDirectedDeviation,
            Self::CloudDeviationRms,
            Self::ImplicitFormula,
            Self::ImplicitSchwarzP,
            Self::ImplicitSchwarzD,
            Self::ImplicitSmoothUnion,
            Self::ImplicitSmoothDifference,
            Self::ImplicitSmoothIntersection,
            Self::ImplicitLattice,
            Self::ImplicitMetaballs,
            Self::ImplicitPerlinSurface,
            Self::ImplicitCellularSurface,
            Self::ImplicitSphereSdf,
            Self::ImplicitBoxSdf,
            Self::MeshGpuVertexFetch,
            Self::MeshGpuCacheOptimize,
            Self::MeshGpuCacheMissRatio,
            Self::OptGridSearch,
            Self::OptGradientDescent,
            Self::OptAnnealing,
            Self::OptParetoIndices,
            Self::IterationRepeat,
            Self::IterationUntil,
            Self::FieldPointChargeSample,
            Self::FieldLineChargeSample,
            Self::FieldSpinSample,
            Self::FieldNoiseGradient,
            Self::FieldCurlNoise2d,
            Self::FieldCurlNoise3d,
            Self::FieldCurlTrajectory,
            Self::FieldVectorArrow,
            Self::FieldCurlDeform,
            Self::BioLSystemPlant,
            Self::DateFromYmd,
            Self::DateFromYearDay,
            Self::DateDissect,
            Self::TimeFromHms,
            Self::TimeDissect,
            Self::TimeFromHours,
            Self::TimeFromDays,
            Self::CombineDateTime,
            Self::OffsetDateTime,
            Self::ElapsedTime,
            Self::FrameTime,
            Self::FramePulse,
            Self::AnimationEase,
            Self::AnimationKeyframe,
            Self::MotionVelocity,
            Self::MotionAcceleration,
            Self::MotionTrajectory,
            Self::SolarAzimuth,
            Self::SolarAltitude,
            Self::SolarDirection,
            Self::SolarDailyPath,
            Self::SolarAnalemma,
            Self::SolarDaylightHours,
            Self::SolarShadowPoint,
            Self::CameraDirection,
            Self::CameraParallelPoint,
            Self::CameraPerspectivePoint,
            Self::ExactFilletG2,
            Self::ExactFilletChord,
            Self::ExactFilletEach,
            Self::ExactChamferAngle,
            Self::ExactChamferUnequal,
            Self::ExactOffsetSolid,
            Self::ExactMoveFaceNormal,
            Self::ExactDeleteFace,
            Self::ExactExtendSurface,
            Self::ExactStitch,
            Self::ExactOffsetSelectedSurface,
            Self::OrientFrames,
            Self::OrientDirectionAtPoints,
            Self::ProjectPlane,
            Self::ProjectAlongPlane,
            Self::BoxMapAxisAligned,
            Self::TpmsLattice,
            Self::ImplicitBlend,
            Self::PhysXpbdCloth,
            Self::NetRelax,
            Self::NetForces,
            Self::NetForceDensity,
            Self::PanelPlanarize,
            Self::MeshShrinkWrap,
            Self::PointBarycentric,
            Self::PointToPolar,
            Self::PointsToNumbers,
            Self::NumbersToPoints,
            Self::SetDisjoint,
            Self::BoxArray,
            Self::CameraObscura,
            Self::CurveTangentAtLength,
            Self::CurveShortestSegment,
            Self::CurveLongestSegment,
            Self::CurvePolygonCenterVertices,
            Self::CurvePolygonCenterEdges,
            Self::CurveRectangleThree,
            Self::CurveIncircle,
            Self::CurveInEllipse,
            Self::CurveLineFour,
            Self::CurveCircleCircleXy,
            Self::CurveOrientationXy,
            Self::CurvePlaneNormal,
            Self::CurveHorizontalFrameX,
            Self::CurveFrameCircle,
            Self::MeshFaceAspectRatio,
            Self::MeshDeleteFaces,
            Self::MeshDeleteVertices,
            Self::MeshCullFaces,
            Self::MeshCullVertices,
            Self::MeshInteriorEdges,
            Self::MeshFaceCircles,
            Self::MeshTriangle,
            Self::MeshQuad,
            Self::ScientificLeastSquares,
            Self::ScientificPolynomialFit,
            Self::ScientificSparseMatVec,
            Self::ScientificParetoIndices,
            Self::ScientificBoxLeastSquares,
            Self::ScientificBoxConvergence,
            Self::ScientificSampleIntegral,
            Self::MeshGeodesicContours,
            Self::MeshGeodesicRipple,
            Self::MeshDiffuseRelief,
            Self::ExactBlendSurface,
            Self::ExactMatchSurface,
            Self::ExactTrimByPlane,
            Self::ExactSeamReport,
            Self::ExactSeamEdges,
            Self::ExactSeamMarkers,
            Self::ExactCurvatureMap,
            Self::ExactBrepFaces,
            Self::ExactBrepVertices,
            Self::ExactBrepFaceEdges,
            Self::ExactBrepFaceNeighbors,
            Self::ExactBrepTopologyClosed,
            Self::ExactRemoveFace,
            Self::ExactHealFace,
            Self::ExactUntrimFace,
            Self::ExactReverseSheet,
            Self::ExactArea,
            Self::ExactCentroid,
            Self::ExactHeal,
            Self::SplitTree,
            Self::ImplicitHollowSphere,
            Self::ImplicitHollowBox,
            Self::ImplicitLatticeType,
            Self::IterationHistory,
            Self::OptEvolution,
            Self::ManualTrigger,
            Self::Timer,
            Self::Invert,
            Self::FlowMesh,
            Self::FlowCurve,
            Self::PullCurveToMesh,
            Self::RemoteSend,
            Self::RemoteReceive,
            Self::QuaternionCoefficients,
            Self::QuaternionAxisAngle,
            Self::QuaternionYawPitchRoll,
            Self::QuaternionUnitize,
            Self::QuaternionInverse,
            Self::QuaternionMultiply,
            Self::QuaternionSlerp,
            Self::QuaternionDistance,
            Self::QuaternionRotatePoints,
            Self::QuaternionToYawPitchRoll,
            Self::PointToCylindrical,
            Self::PointToSpherical,
            Self::PlaneEquationAxis,
            Self::MeshSupportColumns,
            Self::CurveTorsion,
            Self::SurfaceTranspose,
            Self::ExactTrimByFace,
            Self::ExactShellMulti,
            Self::ExactMutualTrim,
            Self::Weave,
            Self::Exact3dmImport,
            Self::ExactTrimRegions,
            Self::SetMajority,
            Self::ExactTrimByCurve,
            Self::OrientThreePoints,
            Self::ApplyAffineMatrix,
            Self::SurfaceFrameAt,
            Self::SurfaceClosestDistance,
            Self::SurfaceDomainBounds,
            Self::SurfacePrincipalDirection,
            Self::SurfaceReverseUv,
            Self::SurfaceReparameterize,
            Self::PrintPreflight,
            Self::PrintRiskFaces,
            Self::MeshPlaneGrid,
            Self::MeshBoxGrid,
            Self::MeshCylinderGrid,
            Self::MeshFromGrid,
            Self::MeshConstructQuads,
            Self::SimGrayScottField,
            Self::SimLife3d,
            Self::SimPhysarumPoints,
            Self::SimCellDivision,
            Self::SimBallistic,
            Self::SimMagneticTrajectory,
            Self::SimFlock,
            Self::SimSphParticles,
            Self::SimSphDensity,
            Self::SimSphPressure,
            Self::SimPhysarumField,
            Self::SimMyceliumNetwork,
            Self::SimSphVelocity,
            Self::ScientificTapeGradient,
            Self::ScientificTapeHessian,
            Self::ScientificTensorAxisSum,
            Self::ScientificOdeLinear,
            Self::ScientificHeat1d,
            Self::ScientificCantilever,
            Self::ScientificTruss2d,
            Self::ScientificThermalResistance,
            Self::ScientificRobotYawFk,
            Self::ScientificRobotYawIk,
            Self::ScientificRobotTrajectory,
            Self::ScientificRobot2rClearance,
            Self::ScientificImageLuminance,
            Self::ScientificImageContours,
            Self::ScientificImageHeightMesh,
            Self::ScientificAssemblyConnections,
            Self::ScientificCirclePacking,
            Self::ScientificMeshFrameRods,
            Self::ScientificLocalDeform,
            Self::ScientificAssemblyBlocks,
            Self::ScientificTapeJacobian,
            Self::ScientificImageResample,
            Self::ScientificTruss2dForces,
            Self::CrystalGrid,
            Self::PenroseTriangles,
            Self::TextilePlainWeave,
            Self::ShiftPaths,
            Self::ParamVector,
            Self::ParamSurface,
            Self::ParamBrep,
            Self::ParamSolid,
            Self::ParamGeometry,
            Self::ParamValueList,
            Self::ExactHealReport,
            Self::SurfaceDomain,
            Self::SurfaceDomainV,
            Self::ScrewHoleDiameter,
            Self::ConstructPlane,
            Self::DeconstructPlane,
            Self::DisplayColorSwatch,
            Self::DisplayColorRgb,
            Self::DisplayColorHsv,
            Self::DisplayColorHsl,
            Self::DisplayColorGradient,
            Self::DisplayColorMix,
            Self::DisplayColorChannel,
            Self::DisplayNumericTag,
            Self::DisplayPointIndices,
            Self::GcodeBridge,
            Self::MoveByVector,
            Self::RotateInPlane,
            Self::ScaleAtPoint,
            Self::ScaleInFrame,
            Self::MirrorInPlane,
            Self::ShearInFrame,
            Self::BoxMapOriented,
            Self::CurveSoftMove,
            Self::SurfaceSoftMove,
            Self::GcodeHeightColorPlan,
            Self::PrintAxisCompensation,
            Self::PrintCalibrationCoupon,
            Self::PrintSnapFit,
            Self::PrintScrewHole,
            Self::CurveReduceKnots,
            Self::CurveProjectToPlane,
            Self::CurveSplitAtCurve,
            Self::CurveTweenThrough,
            Self::BoundarySurfaces,
            Self::CurveExtremeInDirection,
            Self::CurveSideInPlane,
            Self::CurveFilletAtParameter,
            Self::SnapFitHook,
            Self::GcodeOptimize,
            Self::NullValue,
            Self::ConstructPath,
            Self::PathCompare,
            Self::IsNull,
            Self::ReplaceNull,
            Self::ReplacePaths,
            Self::ExactCurveCurveParamA,
            Self::ExactCurveCurveParamB,
            Self::ExactCurveCurveEventKind,
            Self::MeshRayFirst,
            Self::MeshRayHit,
            Self::BrepPlaneSectionApprox,
            Self::CurvePlaneFramePoints,
            Self::CurvePlaneFrameParams,
            Self::CurvePlaneFrameUv,
            Self::Quartiles,
            Self::Percentile,
            Self::DataRecorder,
            Self::MeshVertexValenceAt,
            Self::MeshFaceComponentIds,
            Self::MeshBoundaryLoopIndices,
            Self::DataDam,
            Self::MatrixAdd,
            Self::MatrixDeterminant,
            Self::Truncate,
            Self::RoundToMultiple,
            Self::CurveExtremes,
            Self::CurveSplitByCurve,
            Self::TextPanel,
            Self::TextJoin,
            Self::TextSplit,
            Self::TextLength,
            Self::TextCase,
            Self::TextReplace,
            Self::TextFormat,
            Self::TextJoinList,
            Self::TextSubstring,
            Self::TextMatch,
            Self::TextTrim,
            Self::TextFormatList,
            Self::CurveOffset2d,
            Self::GoalAnchor,
            Self::GoalLength,
            Self::GoalAngle,
            Self::GoalHinge,
            Self::GoalCoplanar,
            Self::GoalCocircular,
            Self::GoalEqualLength,
            Self::GoalOnCurve,
            Self::GoalOnPlane,
            Self::GoalOnMesh,
            Self::GoalLoad,
            Self::GoalPressure,
            Self::GoalSmooth,
            Self::GoalSpheres,
            Self::GoalFloor,
            Self::GoalBox,
            Self::GoalPlanarQuad,
            Self::GoalDevelopable,
            Self::GoalCombine,
            Self::GoalSolver,
            Self::SolverPoints,
            Self::SolverCurves,
            Self::SolverMeshes,
            Self::SolverResiduals,
            Self::SolverIterations,
            Self::SolverConverged,
            Self::SolverReport,
        ]
    }
    pub fn spec(self) -> &'static NodeSpec {
        match self {
            Self::DataDam => &crate::data_dam::SPEC,
            Self::Number => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "数値",
                    category: "数値",
                    description: "数値を他のノードへ渡します。複数の形の寸法を一緒に調整できます。",
                    keywords: "number slider パラメータ スライダー",
                    inputs: &[n("value", "値", 1., -1e6, 1e6, 0.1)],
                    output: DataType::Number,
                };
                &SPEC
            }
            Self::Add => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "足し算",
                    category: "数値",
                    description: "A + B を計算。リストは順に対応し、短い側の最後の値を繰り返します。",
                    keywords: "add plus sum 和 加算",
                    inputs: &[
                        n("a", "A", 0., -1e6, 1e6, 0.1),
                        n("b", "B", 10., -1e6, 1e6, 0.1),
                    ],
                    output: DataType::Number,
                };
                &SPEC
            }
            Self::Multiply => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "掛け算",
                    category: "数値",
                    description: "A × B を計算します。",
                    keywords: "multiply product 積 乗算 倍",
                    inputs: &[
                        n("a", "A", 1., -1e6, 1e6, 0.1),
                        n("b", "B", 2., -1e6, 1e6, 0.1),
                    ],
                    output: DataType::Number,
                };
                &SPEC
            }
            Self::Divide => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "割り算",
                    category: "数値",
                    description: "A ÷ B を計算します。ゼロでの割り算はエラーを表示します。",
                    keywords: "divide quotient 除算 比率",
                    inputs: &[
                        n("a", "A", 1., -1e6, 1e6, 0.1),
                        n("b", "B", 2., -1e6, 1e6, 0.1),
                    ],
                    output: DataType::Number,
                };
                &SPEC
            }
            Self::Subtract => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "引き算",
                    category: "数値",
                    description: "A − B を計算します。リストは順に対応し、短い側の最後の値を繰り返します。",
                    keywords: "subtract minus difference 差 減算 引く マイナス",
                    inputs: &[
                        n("a", "A", 10., -1e6, 1e6, 0.1),
                        n("b", "B", 3., -1e6, 1e6, 0.1),
                    ],
                    output: DataType::Number,
                };
                &SPEC
            }
            Self::Power => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "べき乗",
                    category: "数値",
                    description: "底を指数で累乗します。0 の負の指数、負の数の小数乗、結果が大きすぎる場合はエラーを表示します。",
                    keywords: "power pow exponent square 累乗 べき乗 二乗 指数 冪",
                    inputs: &[
                        n("base", "底", 2., -1e6, 1e6, 0.1),
                        n("exponent", "指数", 2., -64., 64., 0.5),
                    ],
                    output: DataType::Number,
                };
                &SPEC
            }
            Self::Abs => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "絶対値",
                    category: "数値",
                    description: "値の符号を取り除き、0 以上の値にします。",
                    keywords: "abs absolute magnitude 絶対値 符号 正の数",
                    inputs: &[n("value", "値", -1., -1e6, 1e6, 0.1)],
                    output: DataType::Number,
                };
                &SPEC
            }
            Self::Min => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "最小",
                    category: "数値",
                    description: "A と B の小さい方を返します。",
                    keywords: "min minimum smaller lower 最小 小さい方 下限 クランプ",
                    inputs: &[
                        n("a", "A", 0., -1e6, 1e6, 0.1),
                        n("b", "B", 10., -1e6, 1e6, 0.1),
                    ],
                    output: DataType::Number,
                };
                &SPEC
            }
            Self::Max => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "最大",
                    category: "数値",
                    description: "A と B の大きい方を返します。",
                    keywords: "max maximum larger upper 最大 大きい方 上限 クランプ",
                    inputs: &[
                        n("a", "A", 0., -1e6, 1e6, 0.1),
                        n("b", "B", 10., -1e6, 1e6, 0.1),
                    ],
                    output: DataType::Number,
                };
                &SPEC
            }
            Self::Modulo => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "剰余",
                    category: "数値",
                    description: "A を B で割った余りを 0 以上 |B| 未満で返します。B が 0 のときはエラーを表示します。",
                    keywords: "modulo mod remainder wrap 剰余 余り 割った余り 繰り返し",
                    inputs: &[
                        n("a", "A", 10., -1e6, 1e6, 0.1),
                        n("b", "B", 3., -1e6, 1e6, 0.1),
                    ],
                    output: DataType::Number,
                };
                &SPEC
            }
            Self::Sine => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "三角関数",
                    category: "数値",
                    description: "振幅 × sin(2π × 周波数 × 入力 + 位相) を計算します。位相は度。範囲や数列をつなぐと波の値のリストになります。",
                    keywords: "sine sin cosine trig wave oscillate 三角関数 サイン 正弦 波 周期",
                    inputs: &[
                        n("x", "入力", 0.25, -1e6, 1e6, 0.05),
                        n("amp", "振幅", 1., -1e6, 1e6, 0.5),
                        n("frequency", "周波数", 1., -1000., 1000., 0.1),
                        n("phase", "位相", 0., -3600., 3600., 5.),
                    ],
                    output: DataType::Number,
                };
                &SPEC
            }
            Self::Series => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "数列",
                    category: "データ",
                    description: "開始値から等間隔の数値リストを生成。位置や角度をまとめて変えられます。",
                    keywords: "series range list 連番 リスト 配列",
                    inputs: &[
                        n("start", "開始", 0., -1e5, 1e5, 1.),
                        n("step", "間隔", 10., -1e4, 1e4, 0.1),
                        i("count", "個数", 8., 0., 512.),
                    ],
                    output: DataType::Number,
                };
                &SPEC
            }
            Self::Range => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "範囲",
                    category: "データ",
                    description: "開始値から終了値までを等間隔に分けた数値リストを作ります。個数が 1 のときは開始値だけを返します。",
                    keywords: "range domain linspace interval divide 範囲 区間 等分 リスト 分割",
                    inputs: &[
                        n("start", "開始", 0., -1e5, 1e5, 1.),
                        n("end", "終了", 100., -1e5, 1e5, 1.),
                        i("count", "個数", 11., 1., 512.),
                    ],
                    output: DataType::Number,
                };
                &SPEC
            }
            Self::Point => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "点",
                    category: "曲線",
                    description: "X・Y・Z 座標から点を作ります。単位は mm。",
                    keywords: "point xyz 座標",
                    inputs: &[
                        n("x", "X", 0., -1e5, 1e5, 1.),
                        n("y", "Y", 0., -1e5, 1e5, 1.),
                        n("z", "Z", 0., -1e5, 1e5, 1.),
                    ],
                    output: DataType::Point,
                };
                &SPEC
            }
            Self::Circle => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "円",
                    category: "曲線",
                    description: "XY 平面に正確な有理円を作ります。分割数は表示とメッシュ変換だけに使います。",
                    keywords: "circle ring 丸 輪",
                    inputs: &[
                        n("radius", "半径", 30., 0.1, 1000., 0.5),
                        i("segments", "分割数", 64., 8., 256.),
                    ],
                    output: DataType::Curve,
                };
                &SPEC
            }
            Self::Polygon => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "正多角形",
                    category: "曲線",
                    description: "外接円半径と辺数で正多角形を作ります。",
                    keywords: "polygon triangle hexagon 六角形 三角形",
                    inputs: &[
                        n("radius", "半径", 30., 0.1, 1000., 0.5),
                        i("sides", "辺の数", 6., 3., 64.),
                    ],
                    output: DataType::Curve,
                };
                &SPEC
            }
            Self::Star => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "星形",
                    category: "曲線",
                    description: "外半径と内半径を交互に結んだ閉じた断面を作ります。",
                    keywords: "star flower 星 花 断面",
                    inputs: &[
                        n("radius", "外半径", 30., 0.1, 1000., 0.5),
                        n("inner_radius", "内半径", 16., 0.1, 1000., 0.5),
                        i("points", "角の数", 7., 3., 48.),
                    ],
                    output: DataType::Curve,
                };
                &SPEC
            }
            Self::Rectangle => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "長方形",
                    category: "曲線",
                    description: "原点を中心に、XY 平面上の長方形を作ります。",
                    keywords: "rectangle square 四角 四角形",
                    inputs: &[
                        n("width", "幅", 40., 0.1, 2000., 1.),
                        n("depth", "奥行", 30., 0.1, 2000., 1.),
                    ],
                    output: DataType::Curve,
                };
                &SPEC
            }
            Self::Helix => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "らせん",
                    category: "曲線",
                    description: "Z 軸を中心に上昇する解析的ならせんを作ります。分割数は表示とメッシュ変換だけに使います。",
                    keywords: "helix spiral 螺旋 バネ スパイラル",
                    inputs: &[
                        n("radius", "半径", 25., 0.1, 1000., 0.5),
                        n("height", "高さ", 100., 0.1, 2000., 1.),
                        n("turns", "巻き数", 3., 0.1, 30., 0.1),
                        i("segments", "分割数", 192., 16., 1024.),
                    ],
                    output: DataType::Curve,
                };
                &SPEC
            }
            Self::Extrude => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "押し出し",
                    category: "立体",
                    description: "閉じた平面の断面を Z 方向に押し出します。凹形状も三角形に分割。",
                    keywords: "extrude extrusion 押出 厚み プリズム",
                    inputs: &[
                        g("curve", "断面", DataType::Curve),
                        n("height", "高さ", 40., 0.1, 2000., 1.),
                        i("layers", "縦の分割", 16., 1., 128.),
                    ],
                    output: DataType::Mesh,
                };
                &SPEC
            }
            Self::Loft => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "ロフト",
                    category: "立体",
                    description: "同じ点数の曲線を順に結びます。1 ブランチに 2 本以上の曲線を接続。",
                    keywords: "loft surface 曲面 断面 接続",
                    inputs: &[
                        g("curves", "断面リスト", DataType::Curve),
                        i("cap", "端を閉じる", 1., 0., 1.),
                    ],
                    output: DataType::Mesh,
                };
                &SPEC
            }
            Self::Revolve => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "回転面",
                    category: "立体",
                    description: "断面を Z 軸の周りに回転。断面は XZ 平面上で半径 X > 0 に配置。端の開いた断面は開いた面になります。",
                    keywords: "revolve lathe 回転体 回転 曲面",
                    inputs: &[
                        g("curve", "断面", DataType::Curve),
                        n("angle", "回転角度", 360., 1., 360., 1.),
                        i("steps", "分割数", 64., 8., 192.),
                    ],
                    output: DataType::Mesh,
                };
                &SPEC
            }
            Self::Vase => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "花器",
                    category: "立体",
                    description: "底・内壁・外壁・上縁を備えた中空の花器を生成。肉厚は半径方向の厚さです。",
                    keywords: "vase pot vessel 花瓶 容器 花器 プリント",
                    inputs: &[
                        n("radius", "半径", 32., 3., 500., 0.5),
                        n("height", "高さ", 100., 5., 1000., 1.),
                        n("thickness", "肉厚", 2.4, 0.5, 40., 0.1),
                        i("lobes", "波の数", 7., 0., 24.),
                        n("amplitude", "凹凸", 0.12, 0., 0.4, 0.01),
                        i("segments", "周の分割", 64., 16., 192.),
                        i("layers", "縦の分割", 32., 4., 128.),
                    ],
                    output: DataType::Mesh,
                };
                &SPEC
            }
            Self::Sphere => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "球",
                    category: "立体",
                    description: "緯度と経度で分割した閉じた球のメッシュを作ります。",
                    keywords: "sphere ball 球体 丸",
                    inputs: &[
                        n("radius", "半径", 25., 0.1, 1000., 0.5),
                        i("segments", "横の分割", 48., 8., 192.),
                        i("rings", "縦の分割", 24., 4., 96.),
                    ],
                    output: DataType::Mesh,
                };
                &SPEC
            }
            Self::Box => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "箱",
                    category: "立体",
                    description: "XY の中心を原点とし、底面 Z=0 の直方体を作ります。",
                    keywords: "box cube cuboid 立方体 直方体 箱",
                    inputs: &[
                        n("width", "幅", 40., 0.1, 2000., 1.),
                        n("depth", "奥行", 40., 0.1, 2000., 1.),
                        n("height", "高さ", 40., 0.1, 2000., 1.),
                    ],
                    output: DataType::Mesh,
                };
                &SPEC
            }
            Self::Cylinder => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "円柱",
                    category: "立体",
                    description: "底面 Z=0 から上へ伸びる、底と蓋のある閉じた円柱を作ります。",
                    keywords: "cylinder tube column pillar 円柱 円筒 柱 シリンダー",
                    inputs: &[
                        n("radius", "半径", 20., 0.1, 1000., 0.5),
                        n("height", "高さ", 40., 0.1, 2000., 1.),
                        i("segments", "周の分割", 48., 3., 256.),
                    ],
                    output: DataType::Mesh,
                };
                &SPEC
            }
            Self::Cone => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "円錐 / 角錐",
                    category: "立体",
                    description: "底面 Z=0、頂点が上の閉じた円錐を作ります。分割数 3 で三角錐、4 で四角錐になります。",
                    keywords: "cone pyramid tetrahedron 円錐 角錐 三角錐 四角錐 コーン ピラミッド",
                    inputs: &[
                        n("radius", "半径", 20., 0.1, 1000., 0.5),
                        n("height", "高さ", 40., 0.1, 2000., 1.),
                        i("segments", "周の分割 (3:三角錐 4:四角錐)", 48., 3., 256.),
                    ],
                    output: DataType::Mesh,
                };
                &SPEC
            }
            Self::Torus => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "トーラス",
                    category: "立体",
                    description: "Z 軸まわりの輪を断面の円で作る、閉じたドーナツ形を作ります。副半径は主半径より小さくしてください。",
                    keywords: "torus donut ring doughnut 輪 ドーナツ トーラス 環",
                    inputs: &[
                        n("major", "主半径", 30., 0.2, 1000., 0.5),
                        n("minor", "副半径", 8., 0.1, 500., 0.5),
                        i("segments", "輪の分割", 64., 3., 192.),
                        i("tube", "断面の分割", 24., 3., 96.),
                    ],
                    output: DataType::Mesh,
                };
                &SPEC
            }
            Self::Plane => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "平面",
                    category: "立体",
                    description: "XY の中心を原点とする、Z=0 の格子状の平面メッシュを作ります。閉じていない面なので、そのままでは書き出し検査で開いた辺が出ます。",
                    keywords: "plane grid sheet surface 平面 格子 板 グリッド 面",
                    inputs: &[
                        n("width", "幅", 100., 0.1, 2000., 1.),
                        n("depth", "奥行", 100., 0.1, 2000., 1.),
                        i("divisions", "分割数", 8., 1., 128.),
                    ],
                    output: DataType::Mesh,
                };
                &SPEC
            }
            Self::Move => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "移動",
                    category: "変形",
                    description: "点・曲線・メッシュを平行移動します。数列を接続すると複数配置。",
                    keywords: "move translate offset 動かす ずらす 平行移動",
                    inputs: &[
                        g("geometry", "形状", DataType::Geometry),
                        n("x", "X", 0., -1e5, 1e5, 1.),
                        n("y", "Y", 0., -1e5, 1e5, 1.),
                        n("z", "Z", 0., -1e5, 1e5, 1.),
                    ],
                    output: DataType::Geometry,
                };
                &SPEC
            }
            Self::Rotate => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "回転",
                    category: "変形",
                    description: "原点を通る指定軸の周りに回転します。軸: 0=X、1=Y、2=Z。",
                    keywords: "rotate rotation 回す 角度",
                    inputs: &[
                        g("geometry", "形状", DataType::Geometry),
                        n("angle", "角度", 45., -3600., 3600., 1.),
                        i("axis", "軸 (0:X 1:Y 2:Z)", 2., 0., 2.),
                    ],
                    output: DataType::Geometry,
                };
                &SPEC
            }
            Self::Scale => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "拡大縮小",
                    category: "変形",
                    description: "原点を基準に拡大縮小します。負倍率は反転。倍率の絶対値は 0.01〜100。",
                    keywords: "scale resize size サイズ 倍率",
                    inputs: &[
                        g("geometry", "形状", DataType::Geometry),
                        n("factor", "倍率", 1.2, -100., 100., 0.05),
                    ],
                    output: DataType::Geometry,
                };
                &SPEC
            }
            Self::ScaleXyz => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "非一様スケール",
                    category: "変形",
                    description: "原点を基準に X/Y/Z を別々に拡縮します。負倍率は反転。各倍率の絶対値は 0.01〜100。",
                    keywords: "scale non-uniform nonuniform stretch xyz 非一様 軸別 縦横 引き伸ばし 伸縮 倍率",
                    inputs: &[
                        g("geometry", "形状", DataType::Geometry),
                        n("sx", "X 倍率", 1., -100., 100., 0.05),
                        n("sy", "Y 倍率", 1., -100., 100., 0.05),
                        n("sz", "Z 倍率", 1., -100., 100., 0.05),
                    ],
                    output: DataType::Geometry,
                };
                &SPEC
            }
            Self::Mirror => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "ミラー",
                    category: "変形",
                    description: "原点を通り、指定した軸に垂直な平面で反転します。元も残すと元の形と反転した形を 1 つにまとめます（メッシュの場合）。軸: 0=X、1=Y、2=Z。",
                    keywords: "mirror reflect symmetry flip 鏡 反転 対称 左右 ミラー",
                    inputs: &[
                        g("geometry", "形状", DataType::Geometry),
                        i("axis", "軸 (0:X 1:Y 2:Z)", 0., 0., 2.),
                        i("keep", "元も残す", 1., 0., 1.),
                    ],
                    output: DataType::Geometry,
                };
                &SPEC
            }
            Self::Twist => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "ねじり",
                    category: "変形",
                    description: "形状の最下部から最上部まで Z 軸周りの回転を徐々に増やします。縦の分割が多いほど滑らかです。",
                    keywords: "twist torsion ねじる 捻る 螺旋",
                    inputs: &[
                        g("geometry", "形状", DataType::Geometry),
                        n("angle", "ねじり角", 90., -1080., 1080., 5.),
                    ],
                    output: DataType::Geometry,
                };
                &SPEC
            }
            Self::Wave => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "波打つ",
                    category: "変形",
                    description: "X 方向に沿う正弦波で Z 座標を変形します。細分割した形状に使用。",
                    keywords: "wave sine 波 ウェーブ 波形",
                    inputs: &[
                        g("geometry", "形状", DataType::Geometry),
                        n("amplitude", "振幅", 4., 0., 200., 0.5),
                        n("wavelength", "波長", 40., 0.1, 2000., 1.),
                        n("phase", "位相", 0., -3600., 3600., 5.),
                    ],
                    output: DataType::Geometry,
                };
                &SPEC
            }
            Self::LinearArray => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "直線配列",
                    category: "配列",
                    description: "指定した間隔で形状を複製。個数には元の形状を含みます。",
                    keywords: "linear array repeat duplicate 並べる 複製 反復",
                    inputs: &[
                        g("geometry", "形状", DataType::Geometry),
                        i("count", "個数", 5., 1., 128.),
                        n("x", "X 間隔", 50., -1e4, 1e4, 1.),
                        n("y", "Y 間隔", 0., -1e4, 1e4, 1.),
                        n("z", "Z 間隔", 0., -1e4, 1e4, 1.),
                    ],
                    output: DataType::Geometry,
                };
                &SPEC
            }
            Self::RadialArray => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "円形配列",
                    category: "配列",
                    description: "原点の Z 軸を中心に複製。先に移動すると円状に並びます。",
                    keywords: "radial polar circular array repeat 円周 回転配列 放射",
                    inputs: &[
                        g("geometry", "形状", DataType::Geometry),
                        i("count", "個数", 8., 1., 128.),
                        n("angle", "全体の角度", 360., 1., 360., 1.),
                    ],
                    output: DataType::Geometry,
                };
                &SPEC
            }
            Self::Merge => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "メッシュをまとめる",
                    category: "データ",
                    description: "同じブランチのメッシュを 1 つにまとめます。交差部分のブーリアン結合は行いません。",
                    keywords: "merge join combine 集合 結合 まとめる",
                    inputs: &[g("geometry", "メッシュ", DataType::Mesh)],
                    output: DataType::Mesh,
                };
                &SPEC
            }
            Self::Flatten => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "フラット化",
                    category: "データ",
                    description: "全ブランチのデータを順に 1 つのリストへまとめます。",
                    keywords: "flatten list tree フラット 階層 リスト",
                    inputs: &[g("geometry", "データ", DataType::Any)],
                    output: DataType::Any,
                };
                &SPEC
            }
            Self::Graft => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "枝を分ける",
                    category: "データ",
                    description: "各要素を個別のブランチへ分けます。空ブランチも保持します。",
                    keywords: "graft tree branch ツリー 枝 階層",
                    inputs: &[g("geometry", "データ", DataType::Any)],
                    output: DataType::Any,
                };
                &SPEC
            }
            Self::Weave => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "曲面編み",
                    category: "立体",
                    description: "帯を編み込んだ曲面を生成します。形: 1 花器、2 シェル、3 リング。",
                    keywords: "weave woven 曲面編み 編み 編み目",
                    inputs: &[
                        i("form", "形 (1:花器 2:シェル 3:リング)", 1., 1., 3.),
                        i("pairs", "帯の組数", 7., 4., 10.),
                        i("twist", "ねじり", 61., -140., 140.),
                        n("opening", "開口", 0.43, 0.22, 0.73, 0.01),
                        i("seed", "シード", 17., 1., 999.),
                        i("family", "帯の方向 (0:縦 1:横)", 0., 0., 1.),
                    ],
                    output: DataType::Mesh,
                };
                &SPEC
            }
            Self::Output => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "出力",
                    category: "出力",
                    description: "完成した形状を表示・書き出しの対象にします。",
                    keywords: "output preview export 出力 完成 表示 STL",
                    inputs: &[g("geometry", "形状", DataType::DisplayGeometry)],
                    output: DataType::DisplayGeometry,
                };
                &SPEC
            }
            Self::OrigamiMiura | Self::OrigamiMiuraCreases => crate::origami::spec(self),
            Self::Reroute => {
                static SPEC: NodeSpec = NodeSpec {
                    label: "リルート点",
                    category: "データ",
                    description: "接続線の途中に置く小さな点。入力をそのまま出力へ渡し、配線を整理したり曲げたりできます。",
                    keywords: "reroute dot relay wire anchor リルート 中継 配線 ドット 点",
                    inputs: &[g("value", "入力", DataType::Any)],
                    output: DataType::Any,
                };
                &SPEC
            }
            Self::DataRecorder => &crate::data_session::RECORDER_SPEC,
            Self::Script => &crate::script::SCRIPT_SPEC,
            Self::Cluster => &crate::cluster::CLUSTER_SPEC,
            Self::ClusterLoop => &crate::cluster::LOOP_SPEC,
            other if crate::curve_nodes::is_curve_kind(other) => crate::curve_nodes::spec(other),
            other if crate::surface_nodes::KINDS.contains(&other) => {
                crate::surface_nodes::spec(other)
            }
            other if crate::remote_nodes::is_kind(other) => crate::remote_nodes::spec(other),
            other if crate::nurbs_nodes::is_kind(other) => crate::nurbs_nodes::spec(other),
            other if crate::gcode_nodes::is_kind(other) => crate::gcode_nodes::spec(other),
            other if crate::text_nodes::is_kind(other) => crate::text_nodes::spec(other),
            other if crate::bio_patterns::is_kind(other) => crate::bio_patterns::spec(other),
            other if crate::field_nodes::is_kind(other) => crate::field_nodes::spec(other),
            other if crate::matter::is_kind(other) => crate::matter::spec(other),
            other if crate::physics_nodes::is_kind(other) => crate::physics_nodes::spec(other),
            other if crate::optimization_nodes::is_kind(other) => {
                crate::optimization_nodes::spec(other)
            }
            other if crate::genesis::is_kind(other) => crate::genesis::spec(other),
            Self::MeshArea
            | Self::MeshVolume
            | Self::MeshCenter
            | Self::MeshDimensions
            | Self::MeshMass
            | Self::MeshAudit
            | Self::MeshVertices
            | Self::MeshFaces
            | Self::MeshNormals
            | Self::MeshEdges
            | Self::MeshBoundary
            | Self::MeshClosest
            | Self::MeshFlip
            | Self::MeshWeldExact
            | Self::MeshUnweld
            | Self::MeshUnify
            | Self::MeshSmooth
            | Self::MeshTolerance
            | Self::MeshSubdivide
            | Self::MeshCatmullClark
            | Self::MeshOnBed
            | Self::MeshDeleteFace
            | Self::MeshConstruct
            | Self::MeshSelfContact
            | Self::MeshThicknessSample
            | Self::MeshBedFit
            | Self::MeshCompact
            | Self::MeshNonManifold
            | Self::MeshContactPairs
            | Self::MeshSplitPlane
            | Self::MeshOrthogonalUnion
            | Self::MeshOrthogonalDifference
            | Self::MeshOrthogonalIntersection
            | Self::MeshExactContactPairs
            | Self::MeshBoundaryLoops
            | Self::MeshIslands
            | Self::MeshTopologyStats
            | Self::MeshMinThickness => crate::mesh_fabrication::spec(self),
            Self::PrintPreflight | Self::PrintRiskFaces => crate::print_preflight::spec(self),
            other if crate::implicit_fields::is_kind(other) => crate::implicit_fields::spec(other),
            other if crate::implicit::is_kind(other) => crate::implicit::spec(other),
            Self::MeshVertexNeighbours
            | Self::MeshVertexFacets
            | Self::MeshEdgeFacets
            | Self::MeshFacetNeighbours
            | Self::MeshVertexValenceAt
            | Self::MeshFaceComponentIds
            | Self::MeshBoundaryLoopIndices => crate::mesh_topology_queries::spec(self),
            other if crate::mesh_generation::is_kind(other) => crate::mesh_generation::spec(other),
            other if crate::mesh_fields::is_kind(other) => crate::mesh_fields::spec(other),
            other if crate::mathematical_surfaces::is_kind(other) => {
                crate::mathematical_surfaces::spec(other)
            }
            other => crate::data_tree_nodes::spec(other)
                .or_else(|| crate::math_nodes::spec(other))
                .or_else(|| crate::mechanism_nodes::spec(other))
                .or_else(|| crate::biomorph::spec(other))
                .or_else(|| crate::gh_gaps::spec(other))
                .or_else(|| crate::gh_gaps2::spec(other))
                .or_else(|| crate::gh_sets::spec(other))
                .or_else(|| crate::gh_params_mesh::spec(other))
                .or_else(|| crate::gh_display::spec(other))
                .or_else(|| crate::gh_coordinates::spec(other))
                .or_else(|| crate::gh_display::spec(other))
                .or_else(|| crate::gh_curve_surface::spec(other))
                .or_else(|| crate::gh_flow::spec(other))
                .or_else(|| crate::gh_maths::spec(other))
                .or_else(|| crate::gh_vector::spec(other))
                .or_else(|| crate::point_cloud::spec(other))
                .or_else(|| crate::gh_extra::spec(other))
                .or_else(|| crate::scientific::spec(other))
                .or_else(|| crate::time_view_nodes::spec(other))
                .or_else(|| {
                    crate::generative::is_kind(other).then(|| crate::generative::spec(other))
                })
                .or_else(|| {
                    crate::nodes_shape::is_kind(other).then(|| crate::nodes_shape::spec(other))
                })
                .unwrap_or_else(|| crate::gh_nodes::spec(other)),
        }
    }
}

/// Reject duplicate serialized map keys instead of silently retaining the last value.
fn deserialize_unique_map<'de, D, V>(deserializer: D) -> Result<BTreeMap<String, V>, D::Error>
where
    D: serde::Deserializer<'de>,
    V: Deserialize<'de>,
{
    struct UniqueMap<V>(std::marker::PhantomData<V>);

    impl<'de, V: Deserialize<'de>> serde::de::Visitor<'de> for UniqueMap<V> {
        type Value = BTreeMap<String, V>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a map with unique keys")
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            let mut values = BTreeMap::new();
            while let Some((key, value)) = map.next_entry::<String, V>()? {
                match values.entry(key) {
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        entry.insert(value);
                    }
                    std::collections::btree_map::Entry::Occupied(entry) => {
                        return Err(serde::de::Error::custom(format_args!(
                            "duplicate node map key: {}",
                            entry.key()
                        )));
                    }
                }
            }
            Ok(values)
        }
    }

    deserializer.deserialize_map(UniqueMap(std::marker::PhantomData))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: NodeId,
    pub kind: NodeKind,
    pub name: String,
    pub position: [f32; 2],
    #[serde(deserialize_with = "deserialize_unique_map")]
    pub params: BTreeMap<String, f64>,
    #[serde(deserialize_with = "deserialize_unique_map")]
    pub inputs: BTreeMap<String, NodeId>,
    pub preview: bool,
    /// Script source of a `Script` node. Empty (and not saved) for other nodes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub script: String,
    /// Definition id (`Graph::clusters`) of a `Cluster` node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cluster: Option<u64>,
    /// Disabled (bypassed) node: outputs an empty tree. Not written when `false`.
    #[serde(default, skip_serializing_if = "crate::annotations::is_false")]
    pub off: bool,
    /// Value fixed into the work by 「値として固定」 (see `baked.rs`). Not written when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baked: Option<Baked>,
}
impl Node {
    /// Checks the mutable, non-wiring fields that topology validation must still
    /// inspect when an evaluator reuses a previously validated dependency order.
    pub(crate) fn validate_topology_fields(
        &self,
        next_id: NodeId,
        specs: &[InputSpec],
    ) -> Result<(), String> {
        if self.id >= next_id {
            return Err("次のノード ID が無効です。".into());
        }
        if !valid_position(self.position) || self.name.len() > 512 {
            return Err("ノードの位置または名前が無効です。".into());
        }
        for (key, value) in &self.params {
            if crate::data_tree_nodes::validate_parameter(self.kind, key, *value)? {
                continue;
            }
            if !value.is_finite() || !specs.iter().any(|s| s.key == key && s.default.is_some()) {
                return Err(format!("「{}」のパラメータが無効です。", self.name));
            }
        }
        Ok(())
    }
}
/// A fixed output. `inputs` are the wires cut at fixing time and restored on unfix; `data`
/// is the stored tree (JSON, see `baked.rs`). While present the node has no live inputs.
///
/// `data` is immutable once fixed and shared by reference count, so the many
/// whole-project copies kept by Undo/Redo and the edit tracker never deep-copy
/// a fixed tree (#1381). Serialization is unchanged (plain JSON value).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Baked {
    #[serde(default, deserialize_with = "deserialize_unique_map")]
    pub inputs: BTreeMap<String, NodeId>,
    pub data: std::sync::Arc<serde_json::Value>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub next_id: NodeId,
    /// Cluster definitions stored inside the work (empty in old files).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clusters: Vec<ClusterDef>,
    /// Coloured groups and free notes on the canvas (see `annotations.rs`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<crate::annotations::Group>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<crate::annotations::Note>,
}
impl Graph {
    pub fn add(&mut self, kind: NodeKind, position: [f32; 2]) -> Result<NodeId, String> {
        if self.nodes.len() >= MAX_NODES {
            return Err(format!("ノードは {MAX_NODES} 個までです。"));
        }
        if !valid_position(position) {
            return Err("ノードの位置が無効です。".into());
        }
        let id = self.next_id;
        if self.node(id).is_some() {
            return Err("ノード ID が重複しています。".into());
        }
        let next = id
            .checked_add(1)
            .ok_or("ノード ID をこれ以上追加できません。")?;
        self.nodes.push(Node {
            id,
            kind,
            name: kind.spec().label.into(),
            position,
            params: kind
                .spec()
                .inputs
                .iter()
                .filter_map(|s| s.default.map(|v| (s.key.into(), v)))
                .collect(),
            inputs: BTreeMap::new(),
            preview: kind != NodeKind::Reroute,
            script: if kind == NodeKind::Expression {
                crate::expr::DEFAULT_EXPRESSION.into()
            } else if kind == NodeKind::ImplicitFormula {
                crate::implicit::DEFAULT_FORMULA.into()
            } else if let Some(default) = crate::optimization_nodes::default_expression(kind) {
                default.into()
            } else if kind == NodeKind::SolidcraftCommand {
                crate::solidcraft_link::DEFAULT_COMMANDS.into()
            } else if kind == NodeKind::PathMapper {
                "{A;B}->{B;A}".into()
            } else if kind == NodeKind::SplitTree {
                "{0;*}".into()
            } else {
                String::new()
            },
            cluster: None,
            off: false,
            baked: None,
        });
        self.next_id = next;
        Ok(id)
    }
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }
    pub fn node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }
    pub fn remove(&mut self, id: NodeId) {
        self.nodes.retain(|n| n.id != id);
        for n in &mut self.nodes {
            n.inputs.retain(|_, source| *source != id);
            if let Some(baked) = &mut n.baked {
                baked.inputs.retain(|_, source| *source != id);
            }
        }
        self.remove_group_members(&BTreeSet::from([id]));
    }

    // Remove only memberships touched by this deletion. An unrelated empty
    // group in an older document is not part of the operation.
    fn remove_group_members(&mut self, ids: &BTreeSet<NodeId>) {
        self.groups.retain_mut(|group| {
            let before = group.nodes.len();
            group.nodes.retain(|id| !ids.contains(id));
            group.nodes.len() == before || !group.nodes.is_empty()
        });
    }

    /// Remove a canvas selection atomically. Deletion normally only removes
    /// edges, but removing a duplicate named sender can expose a hidden edge.
    pub fn remove_nodes_checked(&mut self, ids: &BTreeSet<NodeId>) -> Result<(), String> {
        if ids.is_empty() {
            return Ok(());
        }
        if !self
            .nodes
            .iter()
            .any(|node| node.kind == NodeKind::RemoteSend && ids.contains(&node.id))
        {
            self.nodes.retain(|node| !ids.contains(&node.id));
            for node in &mut self.nodes {
                node.inputs.retain(|_, source| !ids.contains(source));
                if let Some(baked) = &mut node.baked {
                    baked.inputs.retain(|_, source| !ids.contains(source));
                }
            }
            self.remove_group_members(ids);
            return Ok(());
        }

        fn take_links(
            links: &mut BTreeMap<String, NodeId>,
            ids: &BTreeSet<NodeId>,
        ) -> Vec<(String, NodeId)> {
            let mut removed = Vec::new();
            links.retain(|key, source| {
                if ids.contains(source) {
                    removed.push((key.clone(), *source));
                    false
                } else {
                    true
                }
            });
            removed
        }

        // Move removed nodes rather than cloning them (a baked node can be large).
        // Journal only links that are actually disconnected from surviving nodes.
        let mut removed = Vec::new();
        let mut links = Vec::new();
        let mut surviving = Vec::with_capacity(self.nodes.len());
        for (index, mut node) in std::mem::take(&mut self.nodes).into_iter().enumerate() {
            if ids.contains(&node.id) {
                removed.push((index, node));
                continue;
            }
            let normal = take_links(&mut node.inputs, ids);
            let baked = node
                .baked
                .as_mut()
                .map_or_else(Vec::new, |baked| take_links(&mut baked.inputs, ids));
            if !normal.is_empty() || !baked.is_empty() {
                links.push((surviving.len(), normal, baked));
            }
            surviving.push(node);
        }
        self.nodes = surviving;
        let Err(error) = self.validate_topology() else {
            self.remove_group_members(ids);
            return Ok(());
        };

        for (index, normal, baked) in links {
            let node = &mut self.nodes[index];
            node.inputs.extend(normal);
            if let Some(value) = &mut node.baked {
                value.inputs.extend(baked);
            }
        }
        let mut surviving = std::mem::take(&mut self.nodes).into_iter();
        let mut removed = removed.into_iter().peekable();
        let old_len = surviving.len() + removed.len();
        self.nodes.reserve(old_len);
        for index in 0..old_len {
            if removed
                .peek()
                .is_some_and(|(old_index, _)| *old_index == index)
            {
                if let Some((_, node)) = removed.next() {
                    self.nodes.push(node);
                }
            } else if let Some(node) = surviving.next() {
                self.nodes.push(node);
            }
        }
        Err(error)
    }

    pub fn connect(&mut self, from: NodeId, to: NodeId, input: &str) -> Result<(), String> {
        let source = self
            .node(from)
            .ok_or("接続元が見つかりません。")?
            .kind
            .spec()
            .output;
        let node = self.node(to).ok_or("接続先が見つかりません。")?;
        if node.baked.is_some() {
            return Err(
                "固定中のノードには接続できません。先に「固定を解除」してください。".into(),
            );
        }
        let input = node.kind.canonical_input_key(input);
        let target = node
            .kind
            .spec()
            .inputs
            .iter()
            .find(|s| s.key == input)
            .ok_or("入力が見つかりません。")?;
        if !target.kind.accepts(source) {
            return Err(format!(
                "{} には {} を接続できません。",
                target.kind.label(),
                source.label()
            ));
        }
        let old = self
            .node_mut(to)
            .ok_or("接続先が見つかりません。")?
            .inputs
            .insert(input.into(), from);
        if let Err(e) = self.validate_topology() {
            if let Some(n) = self.node_mut(to) {
                match old {
                    Some(v) => {
                        n.inputs.insert(input.into(), v);
                    }
                    None => {
                        n.inputs.remove(input);
                    }
                }
            }
            return Err(e);
        }
        Ok(())
    }
    pub fn disconnect(&mut self, to: NodeId, input: &str) {
        if let Some(n) = self.node_mut(to) {
            let input = n.kind.canonical_input_key(input);
            n.inputs.remove(input);
        }
    }
    /// Live nodes wired directly into a node in `ids` (one step upstream).
    /// `ids` itself is left out.
    pub fn direct_upstream(&self, ids: &BTreeSet<NodeId>) -> BTreeSet<NodeId> {
        if ids.is_empty() {
            return BTreeSet::new();
        }
        // Deduplicate candidates before checking existence. Walking the graph
        // once more avoids a linear node lookup for every selected input.
        let sources: BTreeSet<_> = self
            .nodes
            .iter()
            .filter(|n| ids.contains(&n.id))
            .flat_map(|n| n.inputs.values().copied())
            .filter(|id| !ids.contains(id))
            .collect();
        if sources.is_empty() {
            return sources;
        }
        self.nodes
            .iter()
            .map(|node| node.id)
            .filter(|id| sources.contains(id))
            .collect()
    }
    /// Live nodes that take a wire from a node in `ids` (one step downstream).
    /// `ids` itself is left out.
    pub fn direct_downstream(&self, ids: &BTreeSet<NodeId>) -> BTreeSet<NodeId> {
        if ids.is_empty() {
            return BTreeSet::new();
        }
        self.nodes
            .iter()
            .filter(|n| !ids.contains(&n.id) && n.inputs.values().any(|s| ids.contains(s)))
            .map(|n| n.id)
            .collect()
    }
    /// The numeric contract a Number node should use while the user edits it.
    ///
    /// Every wire leaving `number_id` must end at a static Number input with
    /// a scalar default. All those inputs must agree on `(min, max, step, integer)`.
    /// The agreed `(min, max, step, integer)` is copied onto the Number's own
    /// `value` spec, so callers keep reading and writing `params["value"]`.
    /// Definitions with instance-dependent ports, ambiguous fanout and
    /// unconnected Numbers keep the Number's generic range. This only
    /// constrains edits; loaded values are left untouched.
    pub fn number_control_spec(&self, number_id: NodeId) -> Option<InputSpec> {
        let number = self.node(number_id)?;
        if number.kind != NodeKind::Number {
            return None;
        }
        let own = number
            .kind
            .spec()
            .inputs
            .iter()
            .find(|spec| spec.key == "value")?;
        let mut agreed: Option<InputSpec> = None;
        for node in &self.nodes {
            for (key, source) in &node.inputs {
                if *source != number_id {
                    continue;
                }
                // Cluster ports and Script inputs depend on the instance
                // definition, not on `NodeKind::spec()`.
                if matches!(
                    node.kind,
                    NodeKind::Cluster | NodeKind::ClusterLoop | NodeKind::Script
                ) {
                    return None;
                }
                let key = node.kind.canonical_input_key(key);
                let spec = node.kind.spec().inputs.iter().find(|s| s.key == key)?;
                // Required connected lists have no scalar default: their
                // placeholder zero bounds are not an editable Number range.
                if spec.kind != DataType::Number || spec.default.is_none() {
                    return None;
                }
                match agreed {
                    Some(previous)
                        if previous.min != spec.min
                            || previous.max != spec.max
                            || previous.step != spec.step
                            || previous.integer != spec.integer =>
                    {
                        return None;
                    }
                    Some(_) => {}
                    None => agreed = Some(*spec),
                }
            }
        }
        agreed.map(|contract| InputSpec {
            min: contract.min,
            max: contract.max,
            step: contract.step,
            integer: contract.integer,
            ..*own
        })
    }
    pub fn validate(&self) -> Result<(), String> {
        self.validate_with_cancel(&|| false)
    }

    pub(crate) fn validate_with_cancel(&self, cancel: &dyn Fn() -> bool) -> Result<(), String> {
        self.validate_topology()?;
        crate::annotations::validate(self)?;
        crate::baked::validate(self, cancel)?;
        crate::cluster::validate_graph(self)
    }
    pub fn topological_order(&self) -> Result<Vec<NodeId>, String> {
        let (nodes, order) = self.topological_indices()?;
        Ok(order.into_iter().map(|index| nodes[index].id).collect())
    }

    fn validate_topology(&self) -> Result<(), String> {
        self.topological_indices().map(|_| ())
    }

    /// Validated topological order with direct node references. Evaluators must use this
    /// instead of repeatedly scanning `Graph::nodes` by id. The transient index does not
    /// alter the serialized graph or need invalidation after an edit.
    pub(crate) fn topological_nodes(&self) -> Result<Vec<&Node>, String> {
        let (nodes, order) = self.topological_indices()?;
        Ok(order.into_iter().map(|index| nodes[index]).collect())
    }

    // Keep validation, reference ordering and ID ordering on the same path.
    // Validation-only callers need no materialized second ordering.
    fn topological_indices(&self) -> Result<(Vec<&Node>, Vec<usize>), String> {
        if self.nodes.len() > MAX_NODES {
            return Err(format!("ノード数が上限 {MAX_NODES} を超えています。"));
        }
        let mut nodes: Vec<_> = self.nodes.iter().collect();
        nodes.sort_unstable_by_key(|node| node.id);
        if nodes.windows(2).any(|pair| pair[0].id == pair[1].id) {
            return Err("ノード ID が重複しています。".into());
        }
        // Dense new projects and sparse/reordered v1 files use the same compact
        // scratch storage. Never allocate up to a serialized node ID.
        let dense_ids = nodes
            .last()
            .is_some_and(|node| node.id == (nodes.len() - 1) as NodeId);
        let mut indegree = vec![0; nodes.len()];
        // Compact linked adjacency: two indices per distinct parent-child pair.
        // Append in child-ID order to preserve the existing deterministic Kahn queue.
        let mut first = vec![usize::MAX; nodes.len()];
        let mut last = vec![usize::MAX; nodes.len()];
        let mut edges: Vec<(usize, usize)> = Vec::new();
        // Receivers of remote parameters depend on the input of their sender (hidden wire).
        let remote = crate::remote_nodes::sources(self);
        let find_parent = |source: NodeId| -> Option<usize> {
            if dense_ids {
                usize::try_from(source).ok().filter(|&i| i < nodes.len())
            } else {
                nodes.binary_search_by_key(&source, |node| node.id).ok()
            }
        };
        for (index, &node) in nodes.iter().enumerate() {
            let specs = node.kind.spec().inputs;
            node.validate_topology_fields(self.next_id, specs)?;
            // Children arrive in sorted ID order, so a parent's last edge is
            // enough to identify another port from that parent to this child.
            // Validate every actual wire, but release each dependency only once.
            let mut append_parent = |parent: usize| {
                let previous = last[parent];
                if previous != usize::MAX && edges[previous].0 == index {
                    return;
                }
                let edge = edges.len();
                edges.push((index, usize::MAX));
                if previous == usize::MAX {
                    first[parent] = edge;
                } else {
                    edges[previous].1 = edge;
                }
                last[parent] = edge;
                indegree[index] += 1;
            };
            for (key, source) in &node.inputs {
                let spec = specs
                    .iter()
                    .find(|s| s.key == key)
                    .ok_or("不明な入力への接続があります。")?;
                let parent = find_parent(*source).ok_or("存在しないノードへの接続があります。")?;
                let other = nodes[parent];
                if !spec.kind.accepts(other.kind.spec().output) {
                    return Err(format!(
                        "「{}」の「{}」は接続の型が違います。",
                        node.name, spec.label
                    ));
                }
                append_parent(parent);
            }
            if let Some(&source) = remote.get(&node.id) {
                append_parent(find_parent(source).ok_or("存在しないノードへの接続があります。")?);
            }
        }

        let mut order = Vec::with_capacity(nodes.len());
        order.extend((0..nodes.len()).filter(|&i| indegree[i] == 0));
        let mut cursor = 0;
        while cursor < order.len() {
            let mut edge = first[order[cursor]];
            while edge != usize::MAX {
                let (child, next) = edges[edge];
                indegree[child] -= 1;
                if indegree[child] == 0 {
                    order.push(child);
                }
                edge = next;
            }
            cursor += 1;
        }
        if order.len() != self.nodes.len() {
            return Err(cycle_error(&nodes, &indegree, &first, &edges, &remote));
        }
        Ok((nodes, order))
    }
}

/// Kahn's residual includes both cyclic nodes and their downstream dependents.
/// Every residual node has a residual predecessor. Following one predecessor
/// per node must eventually repeat; only that repeated segment is a cycle.
/// This is iterative, reuses the validated adjacency (including hidden wires),
/// and allocates scratch space only on the invalid-graph path.
fn cycle_error(
    nodes: &[&Node],
    indegree: &[i32],
    first: &[usize],
    edges: &[(usize, usize)],
    remote: &BTreeMap<NodeId, NodeId>,
) -> String {
    const MESSAGE: &str = "この接続は循環します。途中のノードへ戻る線はつなげません。";
    const MAX_SHOWN: usize = 8;
    let Some(mut current) = indegree.iter().position(|&degree| degree != 0) else {
        return MESSAGE.into();
    };
    let mut predecessor = vec![usize::MAX; nodes.len()];
    for (parent, &degree) in indegree.iter().enumerate() {
        if degree == 0 {
            continue;
        }
        let mut edge = first[parent];
        while edge != usize::MAX {
            let (child, next) = edges[edge];
            if indegree[child] != 0 && predecessor[child] == usize::MAX {
                predecessor[child] = parent;
            }
            edge = next;
        }
    }

    let mut seen = vec![usize::MAX; nodes.len()];
    let mut path = Vec::new();
    while seen[current] == usize::MAX {
        seen[current] = path.len();
        path.push(current);
        current = predecessor[current];
        if current == usize::MAX {
            return MESSAGE.into();
        }
    }
    let cycle = &mut path[seen[current]..];
    cycle.reverse(); // Show the direction of evaluation, not the predecessor walk.
    let start = cycle
        .iter()
        .copied()
        .enumerate()
        .min_by_key(|&(_, index)| index)
        .map_or(0, |(position, _)| position);
    cycle.rotate_left(start);

    // The evaluator copies this message to each node, so never print an
    // unbounded path or arbitrary user-controlled labels.
    let mut route = format!("#{}", nodes[cycle[0]].id);
    let steps = if cycle.len() <= MAX_SHOWN {
        cycle.len()
    } else {
        MAX_SHOWN - 1
    };
    for (&from, &to) in cycle.iter().zip(cycle.iter().cycle().skip(1)).take(steps) {
        let from = nodes[from].id;
        let to = nodes[to].id;
        let arrow = if remote.get(&to) == Some(&from) {
            " →[無線] "
        } else {
            " → "
        };
        use std::fmt::Write as _;
        let _ = write!(route, "{arrow}#{to}");
    }
    if cycle.len() > MAX_SHOWN {
        route.push_str(" → …");
    }
    format!("{MESSAGE} 循環経路（{}ノード）: {route}", cycle.len())
}

pub(crate) fn valid_position(p: [f32; 2]) -> bool {
    p.into_iter()
        .all(|v| v.is_finite() && v.abs() <= 1_000_000.)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Curve {
    pub points: Vec<[f64; 3]>,
    pub closed: bool,
    /// Exact runtime geometry; points are a separate display/legacy meshing cache.
    pub geometry: Option<crate::curve_geometry::CurveGeometry>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(f64),
    Point([f64; 3]),
    Curve(Arc<Curve>),
    Mesh(Arc<Mesh>),
    Surface(Arc<crate::surface_kernel::SurfaceValue>),
    Solid(Arc<crate::surface_kernel::ClosedSolid>),
    /// Exact B-rep from the SolidCraft kernel.
    Brep(Arc<crate::kernel_bridge::BrepValue>),
    /// SubD / T-spline control cage.
    Cage(Arc<crate::subd::Cage>),
    Gcode(Arc<crate::gcode_job::GcodeJob>),
    /// Native plane: origin plus orthonormal X and Y axes (Z is X cross Y).
    Plane(Plane),
    /// A branch path (indices, 1 to 32 entries) carried as one data item.
    Path(Vec<u32>),
    /// An explicit null item. An empty branch is not a null.
    Null,
    /// A text string. Length is limited by `text_nodes::MAX_TEXT_BYTES`.
    Text(Arc<str>),
}
/// A plane stored as an origin and two axes. Missing fields in older saved data fall back
/// to the world XY plane, so the type can grow without breaking earlier files.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plane {
    pub origin: [f64; 3],
    pub x_axis: [f64; 3],
    pub y_axis: [f64; 3],
}
impl Default for Plane {
    fn default() -> Self {
        Self {
            origin: [0., 0., 0.],
            x_axis: [1., 0., 0.],
            y_axis: [0., 1., 0.],
        }
    }
}
impl Value {
    pub fn kind(&self) -> DataType {
        match self {
            Self::Number(_) => DataType::Number,
            Self::Point(_) => DataType::Point,
            Self::Curve(_) => DataType::Curve,
            Self::Mesh(_) => DataType::Mesh,
            Self::Surface(_) => DataType::Surface,
            Self::Solid(_) => DataType::Solid,
            Self::Brep(_) => DataType::Brep,
            Self::Cage(_) => DataType::Cage,
            Self::Gcode(_) => DataType::Gcode,
            Self::Plane(_) => DataType::Plane,
            Self::Path(_) => DataType::Path,
            Self::Null => DataType::Null,
            Self::Text(_) => DataType::Text,
        }
    }
    pub fn weight(&self) -> usize {
        match self {
            Self::Number(_) | Self::Point(_) | Self::Plane(_) | Self::Null => 1,
            Self::Path(p) => p.len().max(1),
            Self::Curve(c) => c
                .points
                .len()
                .max(1)
                .saturating_add(c.geometry.as_ref().map_or(0, |g| g.weight())),
            Self::Mesh(m) => m
                .vertices
                .len()
                .saturating_add(m.triangles.len().saturating_mul(3)),
            Self::Surface(s) => s.weight(),
            Self::Solid(s) => s.weight(),
            Self::Brep(b) => b.weight(),
            Self::Cage(c) => c.weight(),
            Self::Gcode(j) => j.weight(),
            Self::Text(t) => t.len().max(1),
        }
    }
    pub fn number(&self) -> Result<f64, String> {
        match self {
            Self::Number(v) if v.is_finite() => Ok(*v),
            _ => Err("数値を接続してください。".into()),
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tree {
    pub branches: BTreeMap<Vec<u32>, Vec<Value>>,
}
impl Tree {
    pub fn single(value: Value) -> Self {
        Self {
            branches: BTreeMap::from([(vec![0], vec![value])]),
        }
    }
    pub fn item_count(&self) -> usize {
        self.branches.values().map(Vec::len).sum()
    }
    pub fn weight(&self) -> usize {
        self.branches.iter().fold(0usize, |sum, (path, items)| {
            items
                .iter()
                .fold(sum.saturating_add(path.len()).saturating_add(1), |a, v| {
                    a.saturating_add(v.weight())
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direct_neighbours_follow_wires_one_step_each_way() {
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let b = graph.add(NodeKind::Add, [260., 0.]).unwrap();
        let c = graph.add(NodeKind::Add, [520., 0.]).unwrap();
        graph.connect(a, b, "a").unwrap();
        graph.connect(b, c, "a").unwrap();
        let mid = BTreeSet::from([b]);
        assert_eq!(graph.direct_upstream(&mid), BTreeSet::from([a]));
        assert_eq!(graph.direct_downstream(&mid), BTreeSet::from([c]));
        assert!(graph.direct_upstream(&BTreeSet::from([a])).is_empty());
        assert!(graph.direct_downstream(&BTreeSet::from([c])).is_empty());
    }
    #[test]
    fn sparse_reordered_nodes_with_repeated_parents_keep_stable_order() {
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let b = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let left = graph.add(NodeKind::Add, [0., 0.]).unwrap();
        let right = graph.add(NodeKind::Add, [0., 0.]).unwrap();
        let tip = graph.add(NodeKind::Add, [0., 0.]).unwrap();
        graph.connect(a, left, "a").unwrap();
        graph.connect(a, left, "b").unwrap();
        graph.connect(b, right, "b").unwrap();
        graph.connect(a, right, "a").unwrap();
        graph.connect(left, tip, "a").unwrap();
        graph.connect(right, tip, "b").unwrap();
        let big_id = NodeId::MAX - 1;
        graph.node_mut(tip).unwrap().id = big_id;
        graph.next_id = NodeId::MAX;
        graph.nodes.reverse();
        assert_eq!(
            graph.topological_order().unwrap(),
            [a, b, left, right, big_id]
        );
        graph
            .node_mut(right)
            .unwrap()
            .inputs
            .insert("b".into(), big_id);
        assert!(graph.topological_order().unwrap_err().contains("循環"));
    }

    #[test]
    fn failed_wire_keeps_previous_connection() {
        let mut g = Graph::default();
        let a = g.add(NodeKind::Number, [0., 0.]).unwrap();
        let b = g.add(NodeKind::Add, [1., 0.]).unwrap();
        let c = g.add(NodeKind::Add, [2., 0.]).unwrap();
        g.connect(a, b, "a").unwrap();
        g.connect(b, c, "a").unwrap();
        let before = g.clone();
        assert!(g.connect(c, b, "a").is_err());
        assert_eq!(g, before);
    }
    #[test]
    fn impossible_types_are_rejected() {
        let mut g = Graph::default();
        let a = g.add(NodeKind::Number, [0., 0.]).unwrap();
        let b = g.add(NodeKind::Extrude, [1., 0.]).unwrap();
        assert!(g.connect(a, b, "curve").is_err());
    }
    #[test]
    fn duplicate_ids_and_missing_sources_are_rejected() {
        let mut g = Graph::default();
        let a = g.add(NodeKind::Number, [0., 0.]).unwrap();
        g.nodes.push(g.nodes[0].clone());
        assert!(g.validate().is_err());
        g.nodes.pop();
        g.node_mut(a).unwrap().inputs.insert("value".into(), 999);
        assert!(g.validate().is_err());
    }
    #[test]
    fn merged_legacy_kinds_load_from_saved_names_but_leave_the_library() {
        let merged = [
            ("implicit_schwarz_p", NodeKind::TpmsLattice),
            ("implicit_schwarz_d", NodeKind::TpmsLattice),
            ("implicit_smooth_union", NodeKind::ImplicitBlend),
            ("opt_pareto_indices", NodeKind::ScientificParetoIndices),
        ];
        let library = NodeKind::library();
        for (saved, canonical) in merged {
            let kind: NodeKind = serde_json::from_str(&format!("\"{saved}\"")).unwrap();
            assert!(kind.is_library_alias(), "{saved}");
            assert!(!library.contains(&kind), "{saved}");
            assert!(library.contains(&canonical), "{saved}");
            assert_eq!(
                serde_json::to_string(&kind).unwrap(),
                format!("\"{saved}\"")
            );
        }
        assert_eq!(library.len() + merged.len(), NodeKind::all().len());
    }
    #[test]
    fn metadata_and_defaults_cover_every_node() {
        let mut g = Graph::default();
        for kind in NodeKind::all() {
            let id = g.add(*kind, [0., 0.]).unwrap();
            let node = g.node(id).unwrap();
            for spec in kind.spec().inputs {
                if let Some(default) = spec.default {
                    assert_eq!(node.params.get(spec.key), Some(&default));
                    assert!(default >= spec.min && default <= spec.max);
                }
            }
        }
        assert!(g.validate().is_ok());
    }
    #[test]
    fn number_control_spec_uses_one_unambiguous_numeric_consumer() {
        let mut g = Graph::default();
        let number = g.add(NodeKind::Number, [0., 0.]).unwrap();
        let shell = g.add(NodeKind::BioCoiledShell, [260., 0.]).unwrap();
        g.connect(number, shell, "wall").unwrap();
        let wall = NodeKind::BioCoiledShell
            .spec()
            .inputs
            .iter()
            .find(|spec| spec.key == "wall")
            .unwrap();
        let own = NodeKind::Number
            .spec()
            .inputs
            .iter()
            .find(|spec| spec.key == "value")
            .unwrap();
        let control = g.number_control_spec(number).unwrap();
        assert_eq!(control.key, "value");
        assert_eq!(control.label, own.label);
        assert_eq!(control.kind, own.kind);
        assert_eq!(control.default, own.default);
        assert_eq!(
            (control.min, control.max, control.step, control.integer),
            (wall.min, wall.max, wall.step, wall.integer)
        );
    }
    #[test]
    fn number_control_spec_accepts_identical_contracts_from_two_consumers() {
        let mut g = Graph::default();
        let number = g.add(NodeKind::Number, [0., 0.]).unwrap();
        let first = g.add(NodeKind::BioCoiledShell, [260., 0.]).unwrap();
        let second = g.add(NodeKind::BioCoiledShell, [520., 0.]).unwrap();
        g.connect(number, first, "wall").unwrap();
        g.connect(number, second, "wall").unwrap();
        assert_eq!(
            g.number_control_spec(number).map(|spec| spec.key),
            Some("value")
        );
    }
    #[test]
    fn number_control_spec_rejects_conflicting_numeric_contracts() {
        let mut g = Graph::default();
        let number = g.add(NodeKind::Number, [0., 0.]).unwrap();
        let shell = g.add(NodeKind::BioCoiledShell, [260., 0.]).unwrap();
        g.connect(number, shell, "wall").unwrap();
        g.connect(number, shell, "turns").unwrap();
        assert!(g.number_control_spec(number).is_none());
        // Integer and non-integer ports are a conflict even when ranges overlap.
        let other = g.add(NodeKind::BioCoiledShell, [520., 0.]).unwrap();
        g.connect(number, other, "ribs").unwrap();
        assert!(g.number_control_spec(number).is_none());
    }
    #[test]
    fn number_control_ignores_placeholder_bounds_of_required_number_lists() {
        let mut g = Graph::default();
        let number = g.add(NodeKind::Number, [0., 0.]).unwrap();
        let shell = g.add(NodeKind::ExactShellMulti, [240., 0.]).unwrap();
        let trim = g.add(NodeKind::ExactTrimRegions, [480., 0.]).unwrap();

        g.connect(number, trim, "face").unwrap();
        let trim_control = g.number_control_spec(number).unwrap();
        assert_eq!(trim_control.min, 0.);
        assert_eq!(trim_control.max, 100_000.);
        assert!(trim_control.integer);

        g.connect(number, shell, "faces").unwrap();
        assert!(g.number_control_spec(number).is_none());

        let list_number = g.add(NodeKind::Number, [0., 120.]).unwrap();
        g.connect(list_number, shell, "faces").unwrap();
        assert!(g.number_control_spec(list_number).is_none());
        assert_eq!(g.number_control_spec(number).unwrap().max, 100_000.);
    }

    #[test]
    fn number_control_spec_requires_a_consumer() {
        let mut g = Graph::default();
        let number = g.add(NodeKind::Number, [0., 0.]).unwrap();
        let unrelated = g.add(NodeKind::Sphere, [260., 0.]).unwrap();
        assert!(g.number_control_spec(number).is_none());
        assert!(g.number_control_spec(unrelated).is_none());
    }
    #[test]
    fn number_control_spec_rejects_dynamic_or_unknown_input_ports() {
        let mut g = Graph::default();
        let number = g.add(NodeKind::Number, [0., 0.]).unwrap();
        let cluster = g.add(NodeKind::Cluster, [260., 0.]).unwrap();
        g.connect(number, cluster, "in0").unwrap();
        assert!(g.number_control_spec(number).is_none());

        let script = g.add(NodeKind::Script, [520., 0.]).unwrap();
        g.connect(number, script, "a").unwrap();
        assert!(g.number_control_spec(number).is_none());

        let mut unknown = Graph::default();
        let number = unknown.add(NodeKind::Number, [0., 0.]).unwrap();
        let sphere = unknown.add(NodeKind::Sphere, [260., 0.]).unwrap();
        unknown
            .node_mut(sphere)
            .unwrap()
            .inputs
            .insert("missing".into(), number);
        assert!(unknown.number_control_spec(number).is_none());
    }
}

#[cfg(test)]
mod checked_delete_tests {
    use super::*;

    #[test]
    fn revealing_a_hidden_cycle_rolls_back_the_whole_deletion() -> Result<(), String> {
        let mut graph = Graph::default();
        let sender = graph.add(NodeKind::RemoteSend, [0., 0.])?;
        let duplicate = graph.add(NodeKind::RemoteSend, [200., 0.])?;
        let receiver = graph.add(NodeKind::RemoteReceive, [0., 100.])?;
        let add = graph.add(NodeKind::Add, [200., 100.])?;
        let source = graph.add(NodeKind::Number, [0., 200.])?;
        let baked = graph.add(NodeKind::Add, [200., 200.])?;
        for id in [sender, duplicate, receiver] {
            graph
                .node_mut(id)
                .ok_or("無線ノードが見つかりません。")?
                .script = "測定".into();
        }
        graph.connect(receiver, add, "a")?;
        graph.connect(add, sender, "value")?;
        graph.connect(source, add, "b")?;
        graph.connect(source, baked, "a")?;
        graph.bake_node(baked, &Tree::single(Value::Number(3.)))?;
        crate::annotations::add_group(&mut graph, &[source, duplicate], "removed")?;
        crate::annotations::add_group(&mut graph, &[source, baked], "mixed")?;
        graph.nodes.reverse();
        let before = graph.clone();
        let ids = BTreeSet::from([source, duplicate]);
        let rejected = graph.remove_nodes_checked(&ids);
        assert!(rejected.is_err_and(|error| error.contains("循環")));
        assert_eq!(
            graph, before,
            "removed nodes, order and normal/baked edges must be restored"
        );
        graph.validate()?;

        // Valid as one batch: deleting the receiver removes both the visible
        // feedback path and the hidden edge that would otherwise become active.
        graph.remove_nodes_checked(&BTreeSet::from([source, duplicate, receiver]))?;
        assert!(
            [source, duplicate, receiver]
                .iter()
                .all(|&id| graph.node(id).is_none())
        );
        let add = graph.node(add).ok_or("加算ノードが見つかりません。")?;
        assert!(add.inputs.is_empty());
        let baked = graph
            .node(baked)
            .and_then(|node| node.baked.as_ref())
            .ok_or("固定値が見つかりません。")?;
        assert!(baked.inputs.is_empty());
        assert_eq!(graph.groups.len(), 1);
        assert_eq!(graph.groups[0].name, "mixed");
        assert_eq!(graph.groups[0].nodes.len(), 1);
        assert!(graph.node(graph.groups[0].nodes[0]).is_some());
        graph.validate()
    }

    #[test]
    fn direct_and_checked_deletion_remove_only_touched_group_members() -> Result<(), String> {
        let mut graph = Graph::default();
        let keep = graph.add(NodeKind::Number, [0., 0.])?;
        let first = graph.add(NodeKind::Number, [100., 0.])?;
        let second = graph.add(NodeKind::Number, [200., 0.])?;
        crate::annotations::add_group(&mut graph, &[keep, first, second], "mixed")?;
        crate::annotations::add_group(&mut graph, &[first, second], "temporary")?;
        graph.groups.push(crate::annotations::Group {
            name: "legacy empty".into(),
            color: [0; 3],
            nodes: Vec::new(),
            description: String::new(),
            collapsed: false,
        });
        graph.remove(first);
        assert_eq!(graph.groups[0].nodes, [keep, second]);
        assert_eq!(graph.groups[1].nodes, [second]);
        graph.remove_nodes_checked(&BTreeSet::from([second]))?;
        assert_eq!(graph.groups.len(), 2);
        assert_eq!(graph.groups[0].nodes, [keep]);
        assert_eq!(graph.groups[1].name, "legacy empty");
        graph.validate()
    }

    #[test]
    fn ordinary_batch_removal_keeps_unrelated_nodes_and_edges_in_order() -> Result<(), String> {
        let mut graph = Graph::default();
        let first = graph.add(NodeKind::Number, [0., 0.])?;
        let deleted = graph.add(NodeKind::Number, [0., 100.])?;
        let last = graph.add(NodeKind::Add, [200., 0.])?;
        graph.connect(first, last, "a")?;
        graph.connect(deleted, last, "b")?;
        graph.remove_nodes_checked(&BTreeSet::from([deleted, graph.next_id]))?;
        assert_eq!(
            graph.nodes.iter().map(|node| node.id).collect::<Vec<_>>(),
            [first, last]
        );
        assert_eq!(
            graph
                .node(last)
                .ok_or("加算ノードが見つかりません。")?
                .inputs,
            BTreeMap::from([("a".into(), first)])
        );
        graph.validate()
    }
}
