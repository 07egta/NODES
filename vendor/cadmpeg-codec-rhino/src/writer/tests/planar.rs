// Modified by NODES on 2026-12-06 for temporary Rhino 9 compatibility:
// test native trim ISO classification on equal and unequal surface spans.
// SPDX-License-Identifier: Apache-2.0

use super::add_polygon_hole;
use super::adjacent_quad_sheet;
use super::assert_planar_sheet_round_trip;
use super::make_planar_nurbs_trimmed_face;
use super::planar_tetrahedron;
use super::polygon_sheet;
use cadmpeg_ir::codec::write::target::TargetRequest;
use cadmpeg_ir::codec::write::EncodeInput;
use std::io::Cursor;

use cadmpeg_ir::codec::write::Encoder;
use cadmpeg_ir::codec::{Codec, DecodeOptions};

use cadmpeg_ir::ids::PointId;
use cadmpeg_ir::math::Point3;
use cadmpeg_ir::topology::Point;

use crate::{RhinoArchiveVersion, RhinoCodec};

#[test]
fn planar_triangle_sheet_round_trips_connected_topology() {
    let ir = polygon_sheet(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(2.0, 0.0, 0.0),
        Point3::new(0.0, 2.0, 0.0),
    ]);
    assert_planar_sheet_round_trip(&ir, 1, 3);
}

#[test]
fn planar_quad_sheet_round_trips_connected_topology() {
    let ir = polygon_sheet(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(3.0, 0.0, 0.0),
        Point3::new(3.0, 2.0, 0.0),
        Point3::new(0.0, 2.0, 0.0),
    ]);
    assert_planar_sheet_round_trip(&ir, 1, 4);
}

#[test]
fn planar_sheet_round_trips_object_attributes() {
    let mut ir = polygon_sheet(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(2.0, 0.0, 0.0),
        Point3::new(0.0, 2.0, 0.0),
    ]);
    ir.model.bodies[0].name = Some("named sheet".into());
    ir.model.bodies[0].color = Some(
        cadmpeg_ir::topology::Color::new(64.0 / 255.0, 128.0 / 255.0, 1.0, 192.0 / 255.0)
            .expect("valid color"),
    );
    ir.model.bodies[0].visible = Some(false);
    for version in [
        RhinoArchiveVersion::V5,
        RhinoArchiveVersion::V6,
        RhinoArchiveVersion::V7,
        RhinoArchiveVersion::V8,
    ] {
        let mut bytes = Vec::new();
        RhinoCodec
            .plan(
                EncodeInput::new(&ir, None),
                TargetRequest::Explicit(version.descriptor().id.as_str()),
            )
            .and_then(|plan| plan.write_to(&mut bytes))
            .expect("required invariant");
        let decoded = RhinoCodec
            .decode(&mut Cursor::new(bytes), &DecodeOptions::default())
            .expect("required invariant");
        let body = &decoded.ir().model.bodies[0];
        assert_eq!(body.name.as_deref(), Some("named sheet"), "{version:?}");
        assert_eq!(body.color, ir.model.bodies[0].color, "{version:?}");
        assert_eq!(body.visible, Some(false), "{version:?}");
    }
}

#[test]
fn planar_sheet_with_hole_round_trips_connected_topology() {
    let mut ir = polygon_sheet(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(4.0, 0.0, 0.0),
        Point3::new(4.0, 3.0, 0.0),
        Point3::new(0.0, 3.0, 0.0),
    ]);
    add_polygon_hole(
        &mut ir,
        &[
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(1.0, 2.0, 0.0),
            Point3::new(3.0, 2.0, 0.0),
            Point3::new(3.0, 1.0, 0.0),
        ],
    );
    assert_planar_sheet_round_trip(&ir, 2, 8);
}

#[test]
fn planar_nurbs_hole_trims_get_native_iso_status() {
    use cadmpeg_ir::geometry::nurbs::{NurbsSurface, NurbsSurfaceAxis, NurbsSurfaceLanes};
    use cadmpeg_ir::geometry::{SolvedSurfaceGeometry, SurfaceGeometry};

    let mut ir = polygon_sheet(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(20.0, 0.0, 0.0),
        Point3::new(20.0, 20.0, 0.0),
        Point3::new(0.0, 20.0, 0.0),
    ]);
    add_polygon_hole(
        &mut ir,
        &[
            Point3::new(5.0, 5.0, 0.0),
            Point3::new(5.0, 15.0, 0.0),
            Point3::new(15.0, 15.0, 0.0),
            Point3::new(15.0, 5.0, 0.0),
        ],
    );
    make_planar_nurbs_trimmed_face(&mut ir);
    ir.model.surfaces[0].geometry = SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(
        NurbsSurface::from_lanes(
            NurbsSurfaceAxis::new(1, vec![0.0, 0.0, 20.0, 20.0], false),
            NurbsSurfaceAxis::new(1, vec![0.0, 0.0, 20.0, 20.0], false),
            NurbsSurfaceLanes::new(
                vec![
                    vec![Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 20.0, 0.0)],
                    vec![Point3::new(20.0, 0.0, 0.0), Point3::new(20.0, 20.0, 0.0)],
                ],
                None,
            ),
            false,
        )
        .expect("planar 20 x 20 patch"),
    ));
    ir.finalize();

    let model = crate::writer::model::WritableModel::try_new(&ir).expect("writable sheet");
    let isos = model
        .coedges
        .iter()
        .map(|coedge| coedge.iso)
        .collect::<Vec<_>>();
    assert_eq!(isos, vec![4, 5, 6, 3, 1, 2, 1, 2]);

    let payload = super::super::brep_payload(
        &cadmpeg_test_support::service_decode_context(),
        &model,
        RhinoArchiveVersion::V7,
    )
    .expect("brep payload");
    assert_eq!(serialized_trim_isos(&payload.body), isos);

    // A near-iso pcurve must stay unclassified. Nudge one constant-U direction just off axis;
    // the trim still maps within tolerance, but it is no longer an exact iso line.
    let cadmpeg_ir::geometry::pcurve::PcurveGeometry::Line(line) =
        &mut ir.model.pcurves[4].geometry
    else {
        panic!("the fixture uses line pcurves");
    };
    let origin = *line.origin().as_raw();
    let direction = *line.direction().as_raw();
    *line = cadmpeg_ir::geometry::pcurve::LinePcurve::try_new(
        origin,
        cadmpeg_ir::math::Point2::new(direction.u + 1.0e-12, direction.v),
    )
    .expect("near-iso line pcurve");
    let nearly_iso = crate::writer::model::WritableModel::try_new(&ir)
        .expect("near-iso trim still maps within tolerance");
    assert_eq!(nearly_iso.coedges[4].iso, 0);
}

/// Reads the ISO field of each trim from the writer's own Brep payload.
fn serialized_trim_isos(payload: &[u8]) -> Vec<i32> {
    let mut offset = 1;
    for _ in 0..5 {
        next_brep_chunk(payload, &mut offset);
    }
    let trims = next_brep_chunk(payload, &mut offset);
    assert_eq!(trims[0], 0x10, "trim array version");
    let count = usize::try_from(i32::from_le_bytes(
        trims[1..5].try_into().expect("trim count"),
    ))
    .expect("non-negative trim count");
    (0..count)
        .map(|index| {
            let base = 5 + index * 132;
            i32::from_le_bytes(
                trims[base + 44..base + 48]
                    .try_into()
                    .expect("trim iso field"),
            )
        })
        .collect()
}

fn next_brep_chunk<'a>(payload: &'a [u8], offset: &mut usize) -> &'a [u8] {
    let typecode = u32::from_le_bytes(
        payload[*offset..*offset + 4]
            .try_into()
            .expect("chunk type"),
    );
    assert_eq!(typecode, 0x4000_8000, "anonymous chunk");
    *offset += 4;
    let length = usize::try_from(i64::from_le_bytes(
        payload[*offset..*offset + 8]
            .try_into()
            .expect("chunk length"),
    ))
    .expect("non-negative chunk length");
    *offset += 8;
    let body_length = length - 4;
    let body = &payload[*offset..*offset + body_length];
    *offset += length;
    body
}

#[test]
fn adjacent_planar_faces_round_trip_shared_edge_and_domains() {
    let ir = adjacent_quad_sheet();
    for version in [
        RhinoArchiveVersion::V5,
        RhinoArchiveVersion::V6,
        RhinoArchiveVersion::V7,
        RhinoArchiveVersion::V8,
    ] {
        let mut bytes = Vec::new();
        RhinoCodec
            .plan(
                EncodeInput::new(&ir, None),
                TargetRequest::Explicit(version.descriptor().id.as_str()),
            )
            .and_then(|plan| plan.write_to(&mut bytes))
            .expect("required invariant");
        let decoded = RhinoCodec
            .decode(&mut Cursor::new(bytes), &DecodeOptions::default())
            .expect("required invariant");
        assert_eq!(decoded.ir().model.bodies.len(), 1, "{version:?}");
        assert_eq!(
            decoded.ir().model.bodies[0].kind,
            cadmpeg_ir::topology::BodyKind::Sheet,
            "{version:?}"
        );
        assert_eq!(decoded.ir().model.shells.len(), 1, "{version:?}");
        assert_eq!(decoded.ir().model.faces.len(), 2, "{version:?}");
        assert_eq!(decoded.ir().model.loops.len(), 2, "{version:?}");
        assert_eq!(decoded.ir().model.coedges.len(), 8, "{version:?}");
        assert_eq!(decoded.ir().model.edges.len(), 7, "{version:?}");
        assert_eq!(decoded.ir().model.vertices.len(), 6, "{version:?}");
        assert!(decoded.ir().model.edges.iter().all(|edge| edge
            .param_range()
            .map(cadmpeg_ir::units::FiniteVector::get)
            == Some([2.0, 3.0])));
        let shared = decoded
            .ir()
            .model
            .edges
            .iter()
            .find(|edge| {
                decoded
                    .ir()
                    .model
                    .coedges
                    .iter()
                    .filter(|coedge| coedge.edge == edge.id)
                    .count()
                    == 2
            })
            .expect("one shared edge");
        let uses = decoded
            .ir()
            .model
            .coedges
            .iter()
            .filter(|coedge| coedge.edge == shared.id)
            .collect::<Vec<_>>();
        assert_ne!(uses[0].sense, uses[1].sense);
        assert_eq!(uses[0].radial_next, uses[1].id);
        assert_eq!(uses[1].radial_next, uses[0].id);
        assert!(cadmpeg_ir::validate_neutral(decoded.ir(), Vec::new())
            .expect("validate the neutral model")
            .is_ok());
    }
}

#[test]
fn planar_tetrahedron_round_trips_as_closed_solid() {
    let ir = planar_tetrahedron();
    for version in [
        RhinoArchiveVersion::V5,
        RhinoArchiveVersion::V6,
        RhinoArchiveVersion::V7,
        RhinoArchiveVersion::V8,
    ] {
        let mut bytes = Vec::new();
        RhinoCodec
            .plan(
                EncodeInput::new(&ir, None),
                TargetRequest::Explicit(version.descriptor().id.as_str()),
            )
            .and_then(|plan| plan.write_to(&mut bytes))
            .expect("required invariant");
        let decoded = RhinoCodec
            .decode(&mut Cursor::new(bytes), &DecodeOptions::default())
            .expect("required invariant");
        assert_eq!(decoded.ir().model.bodies.len(), 1, "{version:?}");
        assert_eq!(
            decoded.ir().model.bodies[0].kind,
            cadmpeg_ir::topology::BodyKind::Solid,
            "{version:?}"
        );
        assert_eq!(decoded.ir().model.shells.len(), 1, "{version:?}");
        assert_eq!(decoded.ir().model.faces.len(), 4, "{version:?}");
        assert_eq!(decoded.ir().model.loops.len(), 4, "{version:?}");
        assert_eq!(decoded.ir().model.coedges.len(), 12, "{version:?}");
        assert_eq!(decoded.ir().model.edges.len(), 6, "{version:?}");
        assert_eq!(decoded.ir().model.vertices.len(), 4, "{version:?}");
        for (actual, expected) in decoded.ir().model.edges.iter().zip(&ir.model.edges) {
            assert_eq!(actual.param_range(), expected.param_range(), "{version:?}");
            assert_eq!(
                decoded
                    .ir()
                    .model
                    .coedges
                    .iter()
                    .filter(|coedge| coedge.edge == actual.id)
                    .count(),
                2,
                "{version:?}"
            );
        }
        assert!(decoded
            .ir()
            .model
            .coedges
            .iter()
            .all(|coedge| coedge.radial_next != coedge.id));
        assert!(cadmpeg_ir::validate_neutral(decoded.ir(), Vec::new())
            .expect("validate the neutral model")
            .is_ok());
    }
}

#[test]
fn multiple_brep_objects_round_trip_in_one_archive() {
    let mut ir = polygon_sheet(&[
        Point3::new(-2.0, 0.0, 0.0),
        Point3::new(-1.0, 0.0, 0.0),
        Point3::new(-1.5, 1.0, 0.0),
    ]);
    let mut adjacent = adjacent_quad_sheet();
    ir.model.bodies.append(&mut adjacent.model.bodies);
    ir.model.regions.append(&mut adjacent.model.regions);
    ir.model.shells.append(&mut adjacent.model.shells);
    ir.model.faces.append(&mut adjacent.model.faces);
    ir.model.loops.append(&mut adjacent.model.loops);
    ir.model.coedges.append(&mut adjacent.model.coedges);
    ir.model.edges.append(&mut adjacent.model.edges);
    ir.model.vertices.append(&mut adjacent.model.vertices);
    ir.model.points.append(&mut adjacent.model.points);
    ir.model.surfaces.append(&mut adjacent.model.surfaces);
    ir.model.curves.append(&mut adjacent.model.curves);
    ir.model.pcurves.append(&mut adjacent.model.pcurves);
    ir.finalize();
    for version in [
        RhinoArchiveVersion::V5,
        RhinoArchiveVersion::V6,
        RhinoArchiveVersion::V7,
        RhinoArchiveVersion::V8,
    ] {
        let mut bytes = Vec::new();
        RhinoCodec
            .plan(
                EncodeInput::new(&ir, None),
                TargetRequest::Explicit(version.descriptor().id.as_str()),
            )
            .and_then(|plan| plan.write_to(&mut bytes))
            .expect("required invariant");
        let decoded = RhinoCodec
            .decode(&mut Cursor::new(bytes), &DecodeOptions::default())
            .expect("required invariant");
        assert!(
            decoded
                .report()
                .losses
                .iter()
                .all(|loss| !loss.message.contains("CRC mismatch")),
            "{version:?}: {:?}",
            decoded.report().losses
        );
        assert_eq!(decoded.ir().model.bodies.len(), 2, "{version:?}");
        assert_eq!(decoded.ir().model.faces.len(), 3, "{version:?}");
        assert_eq!(decoded.ir().model.edges.len(), 10, "{version:?}");
        assert!(cadmpeg_ir::validate_neutral(decoded.ir(), Vec::new())
            .expect("validate the neutral model")
            .is_ok());
    }
}

#[test]
fn brep_and_free_geometry_round_trip_in_one_archive() {
    use cadmpeg_ir::geometry::{
        Curve, CurveGeometry, SolvedCurveGeometry, SolvedSurfaceGeometry, Surface, SurfaceGeometry,
    };
    use cadmpeg_ir::ids::{CurveId, SurfaceId};
    use cadmpeg_ir::math::Vector3;

    let mut ir = polygon_sheet(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(2.0, 0.0, 0.0),
        Point3::new(0.0, 2.0, 0.0),
    ]);
    ir.model.points.push(Point::new(
        PointId::mint("cadir:model:point#free").expect("identity grammar"),
        cadmpeg_ir::features::FinitePoint3::new(Point3::new(5.0, 6.0, 7.0))
            .expect("a finite position is a point"),
        None,
    ));
    ir.model.curves.push(Curve {
        parameter_range: None,
        id: CurveId::mint("cadir:model:curve#free").expect("identity grammar"),
        geometry: CurveGeometry::Solved(SolvedCurveGeometry::Circle(
            cadmpeg_ir::geometry::analytic::CircleCurve::try_new(
                Point3::new(5.0, 0.0, 0.0),
                Vector3::new(0.0, 0.0, 1.0),
                Vector3::new(1.0, 0.0, 0.0),
                2.0,
            )
            .unwrap(),
        )),
        source_object: None,
    });
    ir.model.surfaces.push(Surface {
        id: SurfaceId::mint("cadir:model:surface#free").expect("identity grammar"),
        geometry: SurfaceGeometry::Solved(SolvedSurfaceGeometry::Plane(
            cadmpeg_ir::geometry::analytic::PlaneSurface::try_new(
                Point3::new(0.0, 0.0, 3.0),
                Vector3::new(0.0, 0.0, 1.0),
                Vector3::new(1.0, 0.0, 0.0),
            )
            .unwrap(),
        )),
        source_object: None,
    });
    ir.finalize();
    for version in [
        RhinoArchiveVersion::V5,
        RhinoArchiveVersion::V6,
        RhinoArchiveVersion::V7,
        RhinoArchiveVersion::V8,
    ] {
        let mut bytes = Vec::new();
        RhinoCodec
            .plan(
                EncodeInput::new(&ir, None),
                TargetRequest::Explicit(version.descriptor().id.as_str()),
            )
            .and_then(|plan| plan.write_to(&mut bytes))
            .expect("required invariant");
        let decoded = RhinoCodec
            .decode(&mut Cursor::new(bytes), &DecodeOptions::default())
            .expect("required invariant");
        assert_eq!(decoded.ir().model.bodies.len(), 2, "{version:?}");
        assert!(decoded
            .ir()
            .model
            .points
            .iter()
            .any(|point| point.position().get() == Point3::new(5.0, 6.0, 7.0)));
        assert!(decoded
            .ir()
            .model
            .curves
            .iter()
            .any(|curve| matches!(curve.geometry, CurveGeometry::Solved(SolvedCurveGeometry::Circle(circle_curve)) if { circle_curve.radius().get() == 2.0 })));
        assert!(decoded.ir().model.surfaces.iter().any(
            |surface| matches!(surface.geometry, SurfaceGeometry::Solved(SolvedSurfaceGeometry::Plane(plane_surface))
            if {
                let origin = plane_surface.origin();
                origin.z == 3.0
            })
        ));
        assert!(cadmpeg_ir::validate_neutral(decoded.ir(), Vec::new())
            .expect("validate the neutral model")
            .is_ok());
    }
}

#[test]
fn open_planar_solid_is_rejected_before_output() {
    let mut ir = adjacent_quad_sheet();
    ir.model.bodies[0].kind = cadmpeg_ir::topology::BodyKind::Solid;
    let mut output = vec![0xaa];
    let error = RhinoCodec
        .plan(
            EncodeInput::new(&ir, None),
            TargetRequest::Explicit(RhinoArchiveVersion::V8.descriptor().id.as_str()),
        )
        .and_then(|plan| plan.write_to(&mut output))
        .expect_err("expected error");
    assert!(error.to_string().contains("incidence"));
    assert_eq!(output, [0xaa]);
}

/// A stated tolerance finer than the Rhino Brep write route resolves.
const EPS_BELOW_WRITE_BOUND: f64 = 1.0e-12;

/// Decimal rendering of `EPS_BELOW_WRITE_BOUND` in a refusal message.
const EPS_BELOW_WRITE_BOUND_TEXT: &str = "0.000000000001";

#[test]
fn sub_resolution_edge_tolerance_is_refused_before_output() {
    let mut ir = polygon_sheet(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(2.0, 0.0, 0.0),
        Point3::new(0.0, 2.0, 0.0),
    ]);
    ir.model.edges[0].tolerance = Some(
        cadmpeg_ir::scalar::PositiveReal::new(EPS_BELOW_WRITE_BOUND)
            .expect("positive finite tolerance"),
    );
    let mut output = vec![0xaa];
    let error = RhinoCodec
        .plan(
            EncodeInput::new(&ir, None),
            TargetRequest::Explicit(RhinoArchiveVersion::V8.descriptor().id.as_str()),
        )
        .and_then(|plan| plan.write_to(&mut output))
        .expect_err("a stated tolerance below the write bound must not be widened");
    assert!(matches!(&error, cadmpeg_core::CodecError::InvalidInput(_)));
    let message = error.to_string();
    assert!(message.contains(EPS_BELOW_WRITE_BOUND_TEXT), "{message}");
    assert!(message.contains("edge#polygon.0"), "{message}");
    assert_eq!(output, [0xaa]);
}

#[test]
fn sub_resolution_face_tolerance_is_refused_before_output() {
    let mut ir = polygon_sheet(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(2.0, 0.0, 0.0),
        Point3::new(0.0, 2.0, 0.0),
    ]);
    ir.model.faces[0].tolerance = Some(
        cadmpeg_ir::scalar::PositiveReal::new(EPS_BELOW_WRITE_BOUND)
            .expect("positive finite tolerance"),
    );
    let mut output = vec![0xaa];
    let error = RhinoCodec
        .plan(
            EncodeInput::new(&ir, None),
            TargetRequest::Explicit(RhinoArchiveVersion::V8.descriptor().id.as_str()),
        )
        .and_then(|plan| plan.write_to(&mut output))
        .expect_err("a stated tolerance below the write bound must not be widened");
    assert!(matches!(&error, cadmpeg_core::CodecError::InvalidInput(_)));
    let message = error.to_string();
    assert!(message.contains(EPS_BELOW_WRITE_BOUND_TEXT), "{message}");
    assert!(message.contains("face#polygon"), "{message}");
    assert_eq!(output, [0xaa]);
}

#[test]
fn planar_solid_orientation_is_translation_and_scale_invariant() {
    use crate::writer::{model::WritableModel, planar_solid_orientation};
    let ir = planar_tetrahedron();
    for (scale, translation) in [(1.0, 0.0), (1.0, 1e8), (1e200, 0.0), (1e-200, 0.0)] {
        let mut model = WritableModel::try_new(&ir).unwrap();
        // The sign owner consumes the oriented vertex rings; other writer fields
        // do not enter this calculation.
        for vertex in &mut model.vertices {
            vertex.point = Point3::new(
                2.0 * scale * vertex.point.x + translation,
                scale * vertex.point.y + translation,
                scale * vertex.point.z + translation,
            );
        }
        assert_eq!(planar_solid_orientation(&model), 1);
        for loop_ in &mut model.loops {
            loop_.coedges.reverse();
        }
        assert_eq!(planar_solid_orientation(&model), 2);
    }
}
