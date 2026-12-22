//! Display-only GH1-inspired crosswalk. Neither identifiers nor NodeSpec change.
use super::LibraryPurpose;
use nodes::model::NodeKind;
use nodes::model::NodeKind as K;

// Representative browsing families, not component GUID or behavioral matches.
// Explicit entries precede broader hints from the existing Japanese categories.
const GH_REFERENCE: &[(NodeKind, &str)] = &[
    (K::Number, "Params"),
    (K::GraphProfile, "Params"),
    (K::ParamInteger, "Params"),
    (K::ParamToggle, "Params"),
    (K::ParamRangeSlider, "Params"),
    (K::ParamMdSlider, "Params"),
    (K::ParamBoolean, "Params"),
    (K::ParamMesh, "Params"),
    (K::ParamCurve, "Params"),
    (K::ParamPoint, "Params"),
    (K::ParamNumberPanel, "Params"),
    (K::Add, "Maths"),
    (K::Subtract, "Maths"),
    (K::Multiply, "Maths"),
    (K::Divide, "Maths"),
    (K::Power, "Maths"),
    (K::Abs, "Maths"),
    (K::Modulo, "Maths"),
    (K::Min, "Maths"),
    (K::Max, "Maths"),
    (K::Sine, "Maths"),
    (K::Floor, "Maths"),
    (K::Round, "Maths"),
    (K::MathBounds, "Maths"),
    (K::MathTruncate, "Maths"),
    (K::Flatten, "Sets"),
    (K::Graft, "Sets"),
    (K::ConcatList, "Sets"),
    (K::ListItem, "Sets"),
    (K::ListLength, "Sets"),
    (K::ReverseList, "Sets"),
    (K::SortList, "Sets"),
    (K::ShiftList, "Sets"),
    (K::CullPattern, "Sets"),
    (K::SubList, "Sets"),
    (K::Series, "Sets"),
    (K::Range, "Sets"),
    (K::Random, "Sets"),
    (K::Point, "Vector"),
    (K::PointComponent, "Vector"),
    (K::ConstructVector, "Vector"),
    (K::VectorComponent, "Vector"),
    (K::VectorLength, "Vector"),
    (K::VectorAngle, "Vector"),
    (K::VectorAddition, "Vector"),
    (K::VectorSubtraction, "Vector"),
    (K::VectorProjection, "Vector"),
    (K::VectorBetweenPoints, "Vector"),
    (K::RotateVector, "Vector"),
    (K::ReverseVector, "Vector"),
    (K::VectorMultiply, "Vector"),
    (K::VectorDivide, "Vector"),
    (K::VectorAmplitude, "Vector"),
    (K::PlaneFromNormal, "Vector"),
    (K::PlaneDeconstruct, "Vector"),
    (K::PointPolar, "Vector"),
    (K::PointCylindrical, "Vector"),
    (K::PlaneFit, "Vector"),
    (K::ClosestPoint, "Vector"),
    (K::Circle, "Curve"),
    (K::Polygon, "Curve"),
    (K::Rectangle, "Curve"),
    (K::CurveLine, "Curve"),
    (K::CurveLineSdl, "Curve"),
    (K::CurvePolyline, "Curve"),
    (K::CurveCircleCnr, "Curve"),
    (K::CurveCircleThree, "Curve"),
    (K::CurveArc, "Curve"),
    (K::CurveArcThree, "Curve"),
    (K::CurveEllipse, "Curve"),
    (K::CurveNurbs, "Curve"),
    (K::CurveBezier, "Curve"),
    (K::CurveLength, "Curve"),
    (K::CurveDivide, "Curve"),
    (K::ExactRebuildCurve, "Curve"),
    (K::ExactBlendCurve, "Curve"),
    (K::CurveFormBlend, "Curve"),
    (K::CurveFormDeviation, "Curve"),
    (K::ExactMatchCurve, "Curve"),
    (K::ExactOffsetCurve, "Curve"),
    (K::Loft, "Surface"),
    (K::Extrude, "Surface"),
    (K::Revolve, "Surface"),
    (K::PlaneSurface, "Surface"),
    (K::SurfaceFormMove, "Surface"),
    (K::SurfaceFormMatch, "Surface"),
    (K::SurfaceArea, "Surface"),
    (K::SurfaceIsoCurve, "Surface"),
    (K::SurfaceExtrude, "Surface"),
    (K::ExactBox, "Surface"),
    (K::ExactCylinder, "Surface"),
    (K::ExactSphere, "Surface"),
    (K::ExactLoft, "Surface"),
    (K::ExactLoftSurface, "Surface"),
    (K::ExactSweep1, "Surface"),
    (K::ExactSweep2, "Surface"),
    (K::ExactExtrude, "Surface"),
    (K::ExactRevolve, "Surface"),
    (K::Plane, "Mesh"),
    (K::Box, "Mesh"),
    (K::Sphere, "Mesh"),
    (K::Merge, "Mesh"),
    (K::MeshConstruct, "Mesh"),
    (K::MeshArea, "Mesh"),
    (K::MeshVolume, "Mesh"),
    (K::MeshFaces, "Mesh"),
    (K::MeshVertices, "Mesh"),
    (K::MeshNormals, "Mesh"),
    (K::MeshEdges, "Mesh"),
    (K::MeshBoundary, "Mesh"),
    (K::MeshWeldExact, "Mesh"),
    (K::MeshUnweld, "Mesh"),
    (K::MeshFlip, "Mesh"),
    (K::MeshUnify, "Mesh"),
    (K::MeshSmooth, "Mesh"),
    (K::MeshSubdivide, "Mesh"),
    (K::MeshRemesh, "Mesh"),
    (K::MeshFillHoles, "Mesh"),
    (K::CurveLineLine, "Intersect"),
    (K::CurveLinePlane, "Intersect"),
    (K::CurvePlaneIntersect, "Intersect"),
    (K::CurveSelfIntersection, "Intersect"),
    (K::ExactCurveCurve, "Intersect"),
    (K::ExactCurveBrep, "Intersect"),
    (K::ExactBrepBrep, "Intersect"),
    (K::ExactUnion, "Intersect"),
    (K::ExactDifference, "Intersect"),
    (K::ExactIntersection, "Intersect"),
    (K::BrepIntersection, "Intersect"),
    (K::BrepUnion, "Intersect"),
    (K::BrepDifference, "Intersect"),
    (K::MeshRayHits, "Intersect"),
    (K::MeshPlaneSection, "Intersect"),
    (K::Move, "Transform"),
    (K::Rotate, "Transform"),
    (K::Mirror, "Transform"),
    (K::Scale, "Transform"),
    (K::ScaleXyz, "Transform"),
    (K::Twist, "Transform"),
    (K::LinearArray, "Transform"),
    (K::RadialArray, "Transform"),
    (K::ExactMove, "Transform"),
    (K::ExactMirror, "Transform"),
    (K::ExactLinearArray, "Transform"),
    (K::ExactPolarArray, "Transform"),
    (K::BrepMove, "Transform"),
    (K::DisplayArrow, "Display"),
    (K::DisplayBoundingBox, "Display"),
    (K::DisplayAxes, "Display"),
    (K::DisplayDots, "Display"),
    (K::DisplayPlaneFrame, "Display"),
    (K::DisplayLinearDimension, "Display"),
    (K::DisplayAngleArc, "Display"),
    (K::DisplayMeshNormals, "Display"),
    (K::DisplayGrid, "Display"),
    (K::DisplaySwitch, "Display"),
];

fn gh_family(kind: NodeKind) -> Option<&'static str> {
    for &(candidate, family) in GH_REFERENCE {
        if candidate == kind {
            return Some(family);
        }
    }
    // Mixed and extension categories without a rule remain visibly unclassified.
    match kind.spec().category {
        "曲線" => Some("Curve"),
        "メッシュ" => Some("Mesh"),
        "変形" => Some("Transform"),
        _ => None,
    }
}

/// Existing library tooltip only; never fed into search or persistence.
pub(crate) fn category_hint(kind: NodeKind) -> String {
    format!(
        "初心者向け: {}\nGH系統の目安: {}",
        LibraryPurpose::of(kind).label(),
        gh_family(kind).unwrap_or("未照合（対応未確認）")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{node_shelf, ui_polish};
    use std::collections::BTreeSet;

    #[test]
    fn representative_gh_families_fixture() {
        // Independent expectations for representative nodes, not GH execution results.
        let cases = [
            (K::Number, Some("Params")),
            (K::ParamPoint, Some("Params")),
            (K::GraphProfile, Some("Params")),
            (K::Add, Some("Maths")),
            (K::MathBounds, Some("Maths")),
            (K::Graft, Some("Sets")),
            (K::ListItem, Some("Sets")),
            (K::Point, Some("Vector")),
            (K::VectorLength, Some("Vector")),
            (K::Circle, Some("Curve")),
            (K::CurveNurbs, Some("Curve")),
            (K::ExactLoftSurface, Some("Surface")),
            (K::SurfaceArea, Some("Surface")),
            (K::MeshWeldExact, Some("Mesh")),
            (K::Box, Some("Mesh")),
            (K::ExactBox, Some("Surface")),
            (K::ExactCurveCurve, Some("Intersect")),
            (K::CurveLinePlane, Some("Intersect")),
            (K::Move, Some("Transform")),
            (K::LinearArray, Some("Transform")),
            (K::DisplayLinearDimension, Some("Display")),
            (K::DisplayGrid, Some("Display")),
            (K::ExactStepExport, None),
            (K::CloudVoxelCentroids, None),
            (K::TimeFromHms, None),
        ];
        let library = K::library();
        for (kind, expected) in cases {
            assert!(library.contains(&kind), "{kind:?} is not offered");
            assert_eq!(gh_family(kind), expected, "{kind:?}");
            assert!(category_hint(kind).contains(expected.unwrap_or("未照合")));
        }
        let mut explicit = BTreeSet::new();
        for &(kind, _) in GH_REFERENCE {
            assert!(library.contains(&kind), "{kind:?} is not offered");
            assert!(explicit.insert(kind), "duplicate rule for {kind:?}");
        }
    }

    #[test]
    fn actual_shelf_categories_partition_library_without_aliases() {
        let library = K::library();
        let expected: BTreeSet<_> = K::all()
            .iter()
            .copied()
            .filter(|kind| !kind.is_library_alias())
            .collect();
        assert_eq!(library.iter().copied().collect::<BTreeSet<_>>(), expected);
        assert_eq!(library.len(), expected.len(), "duplicate registered kind");
        let mut seen = BTreeSet::new();
        for category in node_shelf::categories() {
            let group = node_shelf::kinds_in(category);
            assert!(!group.is_empty(), "{category}");
            let in_order: Vec<_> = library
                .iter()
                .copied()
                .filter(|kind| kind.spec().category == category)
                .collect();
            assert_eq!(group, in_order, "{category}");
            for kind in group {
                assert!(seen.insert(kind), "duplicate {kind:?}");
                assert!(!kind.is_library_alias());
            }
        }
        assert_eq!(seen, expected, "category lost a library node");
        for kind in [
            K::ImplicitSchwarzP,
            K::ImplicitSchwarzD,
            K::ImplicitSmoothUnion,
            K::OptParetoIndices,
        ] {
            assert!(K::all().contains(&kind));
            assert!(!seen.contains(&kind));
        }
    }

    #[test]
    fn purpose_filters_and_gh_metadata_cover_every_visible_kind() {
        use LibraryPurpose as P;
        let library = K::library();
        let mut seen = BTreeSet::new();
        for purpose in P::ALL {
            let mut count = 0;
            for &kind in &library {
                if P::of(kind) == purpose {
                    assert!(seen.insert(kind), "{kind:?}");
                    assert!(!category_hint(kind).is_empty());
                    count += 1;
                }
            }
            assert!(count > 0, "{purpose:?}");
        }
        assert_eq!(seen.len(), library.len());
        let known = [
            "Params",
            "Maths",
            "Sets",
            "Vector",
            "Curve",
            "Surface",
            "Mesh",
            "Intersect",
            "Transform",
            "Display",
        ];
        let mut families = BTreeSet::new();
        let mut unmatched = 0;
        for &kind in &library {
            if let Some(family) = gh_family(kind) {
                assert!(known.contains(&family));
                families.insert(family);
            } else {
                unmatched += 1;
                assert!(category_hint(kind).contains("未照合"));
            }
        }
        assert_eq!(families, known.into_iter().collect());
        assert!(unmatched > 0);
        for (kind, expected) in [
            (K::Point, P::Shape),
            (K::ParamPoint, P::Data),
            (K::TimeFromHms, P::Data),
            (K::ExactVolume, P::Measure),
            (K::DisplayAngleArc, P::Measure),
            (K::CloudDeviationRms, P::Measure),
            (K::CloudVoxelCentroids, P::Transform),
            (K::ExactFillet, P::Transform),
            (K::ExactLinearArray, P::Pattern),
            (K::MeshGeodesicRipple, P::Pattern),
            (K::ExactStepExport, P::Files),
        ] {
            assert_eq!(P::of(kind), expected, "{kind:?}");
        }
    }

    #[test]
    fn frequent_and_favorite_access_uses_the_existing_visible_catalog() {
        let library = K::library();
        let mut recent = ui_polish::Recent::default();
        assert!(ui_polish::rank_frequent(&library, "", &recent).is_empty());
        for kind in [
            K::Circle,
            K::Number,
            K::Circle,
            K::Move,
            K::Number,
            K::Circle,
        ] {
            recent.record(kind);
        }
        recent.record(K::ImplicitSchwarzP);
        assert_eq!(
            ui_polish::rank_frequent(&library, "", &recent),
            vec![K::Circle, K::Number, K::Move]
        );
        let mut favorites = Vec::new();
        node_shelf::toggle_favorite(&mut favorites, K::Number);
        node_shelf::toggle_favorite(&mut favorites, K::Circle);
        assert!(favorites.iter().all(|kind| library.contains(kind)));
        assert_eq!(
            node_shelf::parse_kinds(&node_shelf::format_kinds(&favorites)),
            favorites
        );
        node_shelf::toggle_favorite(&mut favorites, K::Number);
        assert_eq!(favorites, vec![K::Circle]);
    }
}
