//! Native Rhino carrier checks for the planar B-rep `.3dm` export.
//!
//! Rhino rejects a B-rep whose trim curve leaves its surface parameter domain. These tests decode
//! the exported archive with the pinned Rhino codec and prove, without NODES' own planar reader,
//! that every coedge pcurve stays inside its face's degree-1 affine NURBS plane and still maps
//! exactly onto the shared 3D edge.

use cadmpeg_codec_rhino::RhinoCodec;
use cadmpeg_ir::codec::{Codec, DecodeOptions};
use cadmpeg_ir::eval::admission::EvaluationAdmission;
use cadmpeg_ir::eval::decode::{curve_point, nurbs_surface_point, pcurve_uv};
use cadmpeg_ir::geometry::{SolvedSurfaceGeometry, SurfaceGeometry};
use cadmpeg_ir::topology::Sense;
use nodes::export_3dm::encode_scene;
use nodes::kernel_bridge::BrepValue;
use solidcraft_geom::{Plane, Seg2, Vec2, Vec3};
use std::io::Cursor;
use std::sync::Arc;

fn box_brep() -> Arc<BrepValue> {
    let body = solidcraft_kernel::box_solid(Vec3::ZERO, Vec3::new(10.0, 20.0, 30.0)).expect("box");
    Arc::new(BrepValue::new(body, &|| false).expect("B-rep"))
}

fn sheet_brep() -> Arc<BrepValue> {
    let corners = [
        Vec2::new(0.0, 0.0),
        Vec2::new(20.0, 0.0),
        Vec2::new(20.0, 15.0),
        Vec2::new(0.0, 15.0),
    ];
    let chain = (0..4)
        .map(|index| Seg2::Line {
            a: corners[index],
            b: corners[(index + 1) % 4],
        })
        .collect::<Vec<_>>();
    let body =
        solidcraft_kernel::extrude_sheet(&Plane::XY, &[chain], 0.0, 10.0).expect("extruded sheet");
    Arc::new(BrepValue::new(body, &|| false).expect("B-rep"))
}

#[test]
fn every_native_trim_stays_inside_its_face_parameter_domain() {
    let (bytes, summary) = encode_scene(&[], &[box_brep()]).expect("box B-rep encodes");
    assert_eq!(summary.breps_written, 1);
    let decoded = RhinoCodec
        .decode(&mut Cursor::new(&bytes), &DecodeOptions::default())
        .expect("archive decodes");
    let model = &decoded.ir().model;
    assert_eq!(model.faces.len(), 6);
    assert_eq!(model.edges.len(), 12);
    assert_eq!(model.coedges.len(), 24);
    assert_eq!(model.pcurves.len(), model.coedges.len());

    let mut checked = 0;
    for face in &model.faces {
        let surface = model
            .surfaces
            .iter()
            .find(|surface| surface.id == face.surface)
            .expect("face surface");
        let SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(nurbs)) = &surface.geometry else {
            panic!("the exporter writes a native degree-1 NURBS plane");
        };
        assert_eq!(nurbs.u_degree(), 1);
        assert_eq!(nurbs.v_degree(), 1);
        assert_eq!(nurbs.u_count(), 2);
        assert_eq!(nurbs.v_count(), 2);
        assert!(!nurbs.u_periodic());
        assert!(!nurbs.v_periodic());
        let u_domain = [nurbs.u_knots()[1], nurbs.u_knots()[nurbs.u_count()]];
        let v_domain = [nurbs.v_knots()[1], nurbs.v_knots()[nurbs.v_count()]];
        assert!(u_domain[0].is_finite() && u_domain[1] > u_domain[0]);
        assert!(v_domain[0].is_finite() && v_domain[1] > v_domain[0]);
        assert!(
            !(u_domain == [-1.0, 1.0] && v_domain == [-1.0, 1.0]),
            "a hard-coded [-1, 1]^2 plane domain cannot hold a modelled face"
        );

        for loop_id in face.loops.iter() {
            let loop_ = model
                .loops
                .iter()
                .find(|loop_| loop_.id == *loop_id)
                .expect("face loop");
            for coedge_id in loop_.coedges() {
                let coedge = model
                    .coedges
                    .iter()
                    .find(|coedge| coedge.id == *coedge_id)
                    .expect("loop coedge");
                let [pcurve_use] = coedge.pcurves.as_slice() else {
                    panic!("every coedge carries exactly one UV pcurve");
                };
                let pcurve = model
                    .pcurves
                    .iter()
                    .find(|pcurve| pcurve.id == pcurve_use.pcurve)
                    .expect("pcurve carrier");
                let edge = model
                    .edges
                    .iter()
                    .find(|edge| edge.id == coedge.edge)
                    .expect("coedge edge");
                let curve_id = edge.carrier.curve().expect("edge curve");
                let curve = model
                    .curves
                    .iter()
                    .find(|curve| curve.id == *curve_id)
                    .expect("curve carrier");
                let [start, end] = edge
                    .carrier
                    .param_range()
                    .expect("bounded edge")
                    .finite_components();
                let start = start.get();
                let end = end.get();
                for parameter in [start, (start + end) / 2.0, end] {
                    let uv = pcurve_uv(EvaluationAdmission::Standard, &pcurve.geometry, parameter)
                        .expect("pcurve evaluates")
                        .get();
                    assert!(
                        in_domain(uv.u, u_domain) && in_domain(uv.v, v_domain),
                        "trim ({}, {}) leaves [{u_domain:?}] x [{v_domain:?}]",
                        uv.u,
                        uv.v
                    );
                    let mapped =
                        nurbs_surface_point(EvaluationAdmission::Standard, nurbs, uv.u, uv.v)
                            .expect("surface evaluates")
                            .get();
                    let curve_parameter = if coedge.sense == Sense::Forward {
                        parameter
                    } else {
                        cadmpeg_ir::math::reflect_parameter(
                            cadmpeg_ir::scalar::FiniteReal::new(parameter).expect("finite"),
                            cadmpeg_ir::scalar::FiniteReal::new(start).expect("finite"),
                            cadmpeg_ir::scalar::FiniteReal::new(end).expect("finite"),
                        )
                        .expect("reversed edge parameter")
                        .get()
                    };
                    let on_edge = curve_point(
                        EvaluationAdmission::Standard,
                        &curve.geometry,
                        curve_parameter,
                    )
                    .expect("edge curve evaluates")
                    .get();
                    let distance = cadmpeg_ir::math::Point3::distance(mapped, on_edge);
                    assert!(distance <= 1.0e-9, "pcurve misses its edge by {distance}");
                }
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 24);
}

#[test]
fn an_open_sheet_gets_one_native_carrier_and_pcurve_per_face_edge_use() {
    let (bytes, _) = encode_scene(&[], &[sheet_brep()]).expect("sheet B-rep encodes");
    let decoded = RhinoCodec
        .decode(&mut Cursor::new(&bytes), &DecodeOptions::default())
        .expect("archive decodes");
    let model = &decoded.ir().model;
    assert_eq!(model.faces.len(), 4);
    assert_eq!(model.coedges.len(), 16);
    assert_eq!(model.pcurves.len(), 16);
    assert!(model.surfaces.iter().all(|surface| matches!(
        &surface.geometry,
        SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(nurbs))
            if nurbs.u_degree() == 1 && nurbs.v_degree() == 1
    )));
    for face in &model.faces {
        let surface = model
            .surfaces
            .iter()
            .find(|surface| surface.id == face.surface)
            .expect("face surface");
        let SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(nurbs)) = &surface.geometry else {
            panic!("a NURBS plane");
        };
        let u_domain = [nurbs.u_knots()[1], nurbs.u_knots()[nurbs.u_count()]];
        let v_domain = [nurbs.v_knots()[1], nurbs.v_knots()[nurbs.v_count()]];
        assert!(u_domain[1] > u_domain[0] && v_domain[1] > v_domain[0]);
    }
}

fn in_domain(value: f64, domain: [f64; 2]) -> bool {
    value >= domain[0] - 1.0e-10 && value <= domain[1] + 1.0e-10
}
