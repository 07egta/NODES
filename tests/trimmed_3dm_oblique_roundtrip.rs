//! Exercises the native 3DM trim mapping on an oblique planar sheet with two holes.

use cadmpeg_codec_rhino::RhinoCodec;
use cadmpeg_ir::codec::{Codec, DecodeOptions};
use cadmpeg_ir::eval::admission::EvaluationAdmission;
use cadmpeg_ir::eval::decode::{curve_point, nurbs_surface_point, pcurve_uv};
use cadmpeg_ir::geometry::{SolvedSurfaceGeometry, SurfaceGeometry};
use cadmpeg_ir::topology::{BodyKind, Sense};
use nodes::export_3dm::encode_scene;
use nodes::import::parse_3dm_brep_scene;
use nodes::kernel_bridge::BrepValue;
use nodes::kernel_ops::exact_area;
use solidcraft_geom::Vec3;
use solidcraft_kernel::{PlanarBodyCoedge, PlanarBodyEdge, PlanarBodyFace, PlanarBodyInput};
use std::io::Cursor;
use std::sync::Arc;

fn oblique_sheet() -> Arc<BrepValue> {
    let origin = Vec3::new(65_536.0, -32_768.0, 16_384.0);
    let u = Vec3::new(0.6, 0.0, 0.8);
    let v = Vec3::Y;
    let rings = [
        [[0.0, 0.0], [30.0, 0.0], [30.0, 20.0], [0.0, 20.0]],
        [[3.0, 3.0], [8.0, 3.0], [8.0, 7.0], [3.0, 7.0]],
        [[16.0, 12.0], [26.0, 12.0], [26.0, 15.0], [16.0, 15.0]],
    ];
    let vertices = rings
        .into_iter()
        .flatten()
        .map(|[s, t]| origin + u * s + v * t)
        .collect();
    let edges = (0..12)
        .map(|i| PlanarBodyEdge {
            start: i,
            end: i / 4 * 4 + (i + 1) % 4,
        })
        .collect();
    let make_loop = |ids: Vec<usize>, forward| {
        ids.into_iter()
            .map(|edge| PlanarBodyCoedge { edge, forward })
            .collect()
    };
    let body = PlanarBodyInput {
        vertices,
        edges,
        faces: vec![PlanarBodyFace {
            origin,
            normal: u.cross(v),
            loops: vec![
                make_loop((0..4).collect(), true),
                make_loop((4..8).rev().collect(), false),
                make_loop((8..12).rev().collect(), false),
            ],
        }],
        closed: false,
    }
    .into_body()
    .expect("oblique sheet with two holes");
    Arc::new(BrepValue::new(body, &|| false).unwrap())
}

#[test]
fn translated_oblique_sheet_round_trips_with_two_native_holes() {
    const TOL: f64 = 5.0e-8;
    let (bytes, summary) =
        encode_scene(&[], &[oblique_sheet()]).expect("one native 3DM sheet encodes");
    assert_eq!(summary.breps_written, 1);
    assert_eq!(summary.meshes_written, 0);
    assert!(summary.warnings.is_empty());
    let decoded = RhinoCodec
        .decode(&mut Cursor::new(&bytes), &DecodeOptions::default())
        .expect("decode native 3DM");
    let model = &decoded.ir().model;
    assert_eq!(model.bodies.len(), 1);
    assert_eq!(model.bodies[0].kind, BodyKind::Sheet);
    assert_eq!(model.edges.len(), 12);
    assert_eq!(model.pcurves.len(), 12);
    assert!(model.tessellations.is_empty());
    let [face] = model.faces.as_slice() else {
        panic!("one native face");
    };
    assert_eq!(face.loops.iter().count(), 3);
    let carrier = model
        .surfaces
        .iter()
        .find(|item| item.id == face.surface)
        .expect("surface carrier");
    let SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(surface)) = &carrier.geometry else {
        panic!("native clamped NURBS plane");
    };
    assert_eq!((surface.u_degree(), surface.v_degree()), (1, 1));
    let ud = [surface.u_knots()[1], surface.u_knots()[surface.u_count()]];
    let vd = [surface.v_knots()[1], surface.v_knots()[surface.v_count()]];
    let contains = |t: f64, [a, b]: [f64; 2]| t >= a - TOL && t <= b + TOL;
    let mut signed_areas = Vec::new();
    for id in face.loops.iter() {
        let ring = model.loops.iter().find(|r| r.id == *id).unwrap();
        assert_eq!(ring.coedges().len(), 4);
        let mut uv_loop = Vec::new();
        for id in ring.coedges() {
            let coedge = model.coedges.iter().find(|e| e.id == *id).unwrap();
            let [usage] = coedge.pcurves.as_slice() else {
                panic!("one pcurve per coedge");
            };
            let uv_curve = model.pcurves.iter().find(|p| p.id == usage.pcurve).unwrap();
            let edge = model.edges.iter().find(|e| e.id == coedge.edge).unwrap();
            let id = edge.carrier.curve().unwrap();
            let xyz_curve = model.curves.iter().find(|c| c.id == *id).unwrap();
            let [start, end] = edge.carrier.param_range().unwrap().finite_components();
            for (i, fraction) in [0.0, 0.5, 1.0].into_iter().enumerate() {
                let a = start.get();
                let width = end.get() - a;
                let t = a + width * fraction;
                let uv = pcurve_uv(EvaluationAdmission::Standard, &uv_curve.geometry, t)
                    .unwrap()
                    .get();
                assert!(contains(uv.u, ud) && contains(uv.v, vd));
                if i == 0 {
                    uv_loop.push([uv.u, uv.v]);
                }
                let on_surface = nurbs_surface_point(
                    EvaluationAdmission::Standard,
                    surface,
                    uv.u.clamp(ud[0], ud[1]),
                    uv.v.clamp(vd[0], vd[1]),
                )
                .unwrap()
                .get();
                let edge_t = if coedge.sense == Sense::Forward {
                    t
                } else {
                    a + width * (1.0 - fraction)
                };
                let on_edge =
                    curve_point(EvaluationAdmission::Standard, &xyz_curve.geometry, edge_t)
                        .unwrap()
                        .get();
                assert!(cadmpeg_ir::math::Point3::distance(on_surface, on_edge) < TOL);
            }
        }
        let twice_area: f64 = (0..4)
            .map(|i| {
                let [u0, v0] = uv_loop[i];
                let [u1, v1] = uv_loop[(i + 1) % 4];
                u0 * v1 - u1 * v0
            })
            .sum();
        signed_areas.push(twice_area * 0.5);
    }
    let [outer, a, b] = signed_areas.as_slice() else {
        panic!("outer perimeter followed by two holes");
    };
    assert!(outer * a < 0.0 && outer * b < 0.0);
    assert!((outer.abs() - 600.0).abs() < TOL);
    let mut holes = [a.abs(), b.abs()];
    holes.sort_by(f64::total_cmp);
    assert!((holes[0] - 20.0).abs() < TOL && (holes[1] - 30.0).abs() < TOL);

    let imported = parse_3dm_brep_scene(&bytes, &|| false).expect("read the same open sheet");
    assert!(imported.warnings.is_empty());
    let [sheet] = imported.breps.as_slice() else {
        panic!("one reimported body");
    };
    assert_eq!(sheet.face_count(), 1);
    assert_eq!(sheet.edge_count(), 12);
    assert!(!sheet.native_is_closed());
    assert!(sheet.volume().is_none());
    assert!((exact_area(sheet, &|| false).unwrap() - 550.0).abs() < TOL);
}
