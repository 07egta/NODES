//! Rhino 9 archive-90 container and trim-ISO compatibility checks.
//!
//! The archive-90 tables 0x10000027/28/29 are known only as empty tables. These
//! tests pin that acceptance, the named refusals for nonempty, unknown,
//! wrong-order and archive-80 uses, and the unchanged archive 70/80 path. They
//! also check the exact ISO value serialized into a written Brep trim array.

use cadmpeg_codec_rhino::{RhinoArchiveVersion, RhinoCodec};
use cadmpeg_core::decode::{DecodeDepth, DecodeMode, DecodePolicy as CoreDecodePolicy};
use cadmpeg_ir::codec::write::target::TargetRequest;
use cadmpeg_ir::codec::write::{EncodeInput, Encoder};
use cadmpeg_ir::codec::{Codec, DecodeOptions};
use std::io::Cursor;

const MAGIC: &[u8] = b"3D Geometry File Format ";
const PROPERTIES: u32 = 0x1000_0014;
const SETTINGS: u32 = 0x1000_0015;
const OBJECTS: u32 = 0x1000_0013;
const SECTION_STYLE: u32 = 0x1000_0027;
const MARKUP: u32 = 0x1000_0028;
const PAGEVIEW_GROUP: u32 = 0x1000_0029;
const UNKNOWN: u32 = 0x1000_002b;

fn header(version: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(format!("{version:>8}").as_bytes());
    bytes
}

fn end_marker() -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&0xffff_ffffu32.to_le_bytes());
    bytes.extend_from_slice(&0i64.to_le_bytes());
    bytes
}

fn table(typecode: u32, body: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&typecode.to_le_bytes());
    bytes.extend_from_slice(
        &i64::try_from(body.len())
            .expect("body length")
            .to_le_bytes(),
    );
    bytes.extend_from_slice(body);
    bytes
}

fn empty_table(typecode: u32) -> Vec<u8> {
    table(typecode, &end_marker())
}

fn nonempty_table(typecode: u32) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&0x2000_807cu32.to_le_bytes());
    body.extend_from_slice(&4i64.to_le_bytes());
    body.extend_from_slice(&[0u8; 4]);
    body.extend_from_slice(&end_marker());
    table(typecode, &body)
}

fn archive(version: u64, tables: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = header(version);
    for table in tables {
        bytes.extend_from_slice(table);
    }
    // Archive 60 and later use eight-byte chunk lengths and a u64 end-of-file
    // position. The position includes the end-of-file chunk itself. The
    // end-of-file typecode is distinct from the short 0xffffffff table marker.
    let eof_len = 4 + 8 + 8;
    let total = bytes.len() + eof_len;
    bytes.extend_from_slice(&0x0000_7fffu32.to_le_bytes());
    bytes.extend_from_slice(&8i64.to_le_bytes());
    bytes.extend_from_slice(
        &u64::try_from(total)
            .expect("archive size fits u64")
            .to_le_bytes(),
    );
    bytes
}

fn strict_container_options() -> DecodeOptions {
    DecodeOptions {
        depth: DecodeDepth::Container,
        policy: CoreDecodePolicy {
            mode: DecodeMode::Strict,
            ..CoreDecodePolicy::default()
        },
    }
}

fn decode_error(bytes: &[u8]) -> String {
    RhinoCodec
        .decode(&mut Cursor::new(bytes), &DecodeOptions::default())
        .expect_err("the archive is rejected")
        .to_string()
}

#[test]
fn archive90_known_empty_v9_tables_decode_in_strict_mode() {
    let bytes = archive(
        90,
        &[
            empty_table(PROPERTIES),
            empty_table(SETTINGS),
            empty_table(SECTION_STYLE),
            empty_table(MARKUP),
            empty_table(PAGEVIEW_GROUP),
            empty_table(OBJECTS),
        ],
    );
    let decoded = RhinoCodec
        .decode(&mut Cursor::new(&bytes), &strict_container_options())
        .expect("empty V9 tables are accepted");
    assert!(decoded.ir().model.bodies.is_empty());
}

#[test]
fn nonempty_v9_tables_are_rejected() {
    for (name, typecode) in [
        ("section_style", SECTION_STYLE),
        ("markup", MARKUP),
        ("pageview_group", PAGEVIEW_GROUP),
    ] {
        let bytes = archive(
            90,
            &[
                empty_table(SETTINGS),
                nonempty_table(typecode),
                empty_table(OBJECTS),
            ],
        );
        let error = decode_error(&bytes);
        assert!(error.contains("must be empty"), "{name}: {error}");
        assert!(error.contains(&format!("{typecode:#x}")), "{name}: {error}");
    }
}

#[test]
fn v9_tables_require_an_end_of_table_marker() {
    for (name, typecode) in [
        ("section_style", SECTION_STYLE),
        ("markup", MARKUP),
        ("pageview_group", PAGEVIEW_GROUP),
    ] {
        let bytes = archive(
            90,
            &[
                empty_table(SETTINGS),
                table(typecode, &[]),
                empty_table(OBJECTS),
            ],
        );
        let error = decode_error(&bytes);
        assert!(
            error.contains("must end with an end-of-table marker"),
            "{name}: {error}"
        );
    }
}

#[test]
fn archive80_rejects_a_v9_table() {
    let bytes = archive(
        80,
        &[
            empty_table(SETTINGS),
            empty_table(SECTION_STYLE),
            empty_table(OBJECTS),
        ],
    );
    let error = decode_error(&bytes);
    assert!(error.contains("not valid in archive 80"), "{error}");
}

#[test]
fn archive100_rejects_a_v9_table() {
    let bytes = archive(
        100,
        &[
            empty_table(PROPERTIES),
            empty_table(SETTINGS),
            empty_table(SECTION_STYLE),
            empty_table(OBJECTS),
        ],
    );
    let error = decode_error(&bytes);
    assert!(error.contains("not valid in archive 100"), "{error}");
}

#[test]
fn unknown_table_and_wrong_order_are_rejected() {
    let unknown = archive(
        90,
        &[
            empty_table(SETTINGS),
            empty_table(UNKNOWN),
            empty_table(OBJECTS),
        ],
    );
    let error = decode_error(&unknown);
    assert!(error.contains("expected table or EOF"), "{error}");

    let wrong_order = archive(
        90,
        &[
            empty_table(SETTINGS),
            empty_table(OBJECTS),
            empty_table(SECTION_STYLE),
        ],
    );
    let error = decode_error(&wrong_order);
    assert!(error.contains("out of order or duplicated"), "{error}");

    let duplicate = archive(
        90,
        &[
            empty_table(SETTINGS),
            empty_table(SECTION_STYLE),
            empty_table(SECTION_STYLE),
            empty_table(OBJECTS),
        ],
    );
    let error = decode_error(&duplicate);
    assert!(error.contains("out of order or duplicated"), "{error}");
}

#[test]
fn ordinary_archive70_and_archive80_are_unchanged() {
    for version in [70, 80] {
        let bytes = archive(
            version,
            &[
                empty_table(PROPERTIES),
                empty_table(SETTINGS),
                empty_table(OBJECTS),
            ],
        );
        let decoded = RhinoCodec
            .decode(&mut Cursor::new(&bytes), &strict_container_options())
            .unwrap_or_else(|error| panic!("archive {version}: {error}"));
        assert!(decoded.ir().model.bodies.is_empty());
    }
}

#[test]
fn written_trim_array_carries_native_iso_values() {
    let isos = encode_trim_isos(&planar_nurbs_hole_fixture());
    assert_eq!(isos, vec![4, 5, 6, 3, 1, 2, 1, 2]);
}

#[test]
fn unequal_span_surface_exact_east_boundary_is_east() {
    let isos = encode_trim_isos(&unequal_span_planar_nurbs_hole_fixture());
    assert_eq!(isos[1], 5, "U=1 outer edge must be East; got {isos:?}");
}

#[test]
fn unequal_span_surface_interior_u_line_is_x() {
    let isos = encode_trim_isos(&unequal_span_planar_nurbs_hole_fixture());
    assert_eq!(isos[4], 1, "U=0.5 hole edge must be X; got {isos:?}");
    assert_eq!(isos[6], 1, "U=0.75 hole edge must be X; got {isos:?}");
}

#[test]
fn tiny_span_surface_classifies_east_west_and_interior() {
    let isos = encode_trim_isos(&tiny_span_planar_nurbs_hole_fixture());
    assert_eq!(isos[1], 5, "U=1e-9 outer edge must be East; got {isos:?}");
    assert_eq!(isos[3], 3, "U=0 outer edge must be West; got {isos:?}");
    assert_eq!(isos[4], 1, "U=5e-10 hole edge must be X; got {isos:?}");
    assert_eq!(isos[6], 1, "U=7.5e-10 hole edge must be X; got {isos:?}");
    assert_eq!(isos, vec![4, 5, 6, 3, 1, 2, 1, 2]);
}

#[test]
fn multi_span_min_boundary_uses_first_knot_span() {
    let isos = encode_trim_isos(&multi_span_min_boundary_fixture());
    assert_eq!(
        isos,
        vec![4, 1, 6, 3],
        "U=1e-8 must be X on the first span, not West; got {isos:?}"
    );
}

#[test]
fn multi_span_max_boundary_uses_last_knot_span() {
    let isos = encode_trim_isos(&multi_span_max_boundary_fixture());
    assert_eq!(
        isos,
        vec![4, 1, 6, 3],
        "U=1-1e-8 must be X on the last span, not East; got {isos:?}"
    );
}

#[test]
fn unclamped_multi_span_boundary_uses_active_domain() {
    let isos = encode_trim_isos(&unclamped_multi_span_boundary_fixture());
    assert_eq!(
        isos,
        vec![4, 1, 6, 3],
        "U=1e-8 must be X in the active domain, not West from an exterior span; got {isos:?}"
    );
}

#[test]
fn clamped_multi_span_boundary_keeps_active_span() {
    let isos = encode_trim_isos(&clamped_multi_span_boundary_fixture());
    assert_eq!(
        isos,
        vec![4, 1, 6, 3],
        "clamped U=1e-8 must stay X; got {isos:?}"
    );
}

fn encode_trim_isos(ir: &cadmpeg_ir::document::CadIr) -> Vec<i32> {
    let mut bytes = Vec::new();
    RhinoCodec
        .plan(
            EncodeInput::new(ir, None),
            TargetRequest::Explicit(RhinoArchiveVersion::V7.descriptor().id.as_str()),
        )
        .and_then(|plan| plan.write_to(&mut bytes))
        .expect("the planar NURBS sheet encodes");
    written_trim_isos(&bytes).expect("the Brep trim array is present")
}

/// Reads the ISO field of every trim from the first complete Brep payload in a
/// written archive. A Brep body starts with its layout byte (0x33 for the
/// extended layout) and then six anonymous chunks; the sixth is the trim array.
fn written_trim_isos(bytes: &[u8]) -> Option<Vec<i32>> {
    for (start, byte) in bytes.iter().enumerate() {
        if *byte != 0x33 {
            continue;
        }
        let mut offset = start + 1;
        let mut chunks = Vec::new();
        let mut complete = true;
        for _ in 0..6 {
            if offset + 12 > bytes.len() {
                complete = false;
                break;
            }
            let typecode = u32::from_le_bytes(bytes[offset..offset + 4].try_into().ok()?);
            if typecode != 0x4000_8000 {
                complete = false;
                break;
            }
            let length = usize::try_from(i64::from_le_bytes(
                bytes[offset + 4..offset + 12].try_into().ok()?,
            ))
            .ok()?;
            if length < 4 {
                complete = false;
                break;
            }
            let body_start = offset + 12;
            let chunk_end = body_start.checked_add(length)?;
            if chunk_end > bytes.len() {
                complete = false;
                break;
            }
            // The last four bytes of an anonymous Brep chunk are its CRC.
            chunks.push(&bytes[body_start..chunk_end - 4]);
            offset = chunk_end;
        }
        if !complete {
            continue;
        }
        let trims = chunks[5];
        if trims.len() < 5 || trims[0] != 0x10 {
            continue;
        }
        let count = usize::try_from(i32::from_le_bytes(trims[1..5].try_into().ok()?)).ok()?;
        if trims.len() != 5 + count * 132 {
            continue;
        }
        let mut isos = Vec::with_capacity(count);
        for trim in trims[5..].chunks(132) {
            let trim: &[u8; 132] = trim.try_into().ok()?;
            isos.push(i32::from_le_bytes(trim[44..48].try_into().ok()?));
        }
        return Some(isos);
    }
    None
}

fn planar_nurbs_hole_fixture() -> cadmpeg_ir::document::CadIr {
    use cadmpeg_ir::math::Point3;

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
    set_planar_nurbs_surface(&mut ir, [0.0, 20.0], [0.0, 20.0]);
    ir.finalize();
    ir
}

fn unequal_span_planar_nurbs_hole_fixture() -> cadmpeg_ir::document::CadIr {
    use cadmpeg_ir::math::Point3;

    let mut ir = polygon_sheet(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(1.0, 1.0e9, 0.0),
        Point3::new(0.0, 1.0e9, 0.0),
    ]);
    add_polygon_hole(
        &mut ir,
        &[
            Point3::new(0.5, 2.0e8, 0.0),
            Point3::new(0.5, 8.0e8, 0.0),
            Point3::new(0.75, 8.0e8, 0.0),
            Point3::new(0.75, 2.0e8, 0.0),
        ],
    );
    make_planar_nurbs_trimmed_face(&mut ir);
    set_planar_nurbs_surface(&mut ir, [0.0, 1.0], [0.0, 1.0e9]);
    ir.finalize();
    ir
}

fn tiny_span_planar_nurbs_hole_fixture() -> cadmpeg_ir::document::CadIr {
    use cadmpeg_ir::math::Point3;

    let mut ir = polygon_sheet(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0e-9, 0.0, 0.0),
        Point3::new(1.0e-9, 1.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ]);
    add_polygon_hole(
        &mut ir,
        &[
            Point3::new(5.0e-10, 0.25, 0.0),
            Point3::new(5.0e-10, 0.75, 0.0),
            Point3::new(7.5e-10, 0.75, 0.0),
            Point3::new(7.5e-10, 0.25, 0.0),
        ],
    );
    make_planar_nurbs_trimmed_face(&mut ir);
    set_planar_nurbs_surface(&mut ir, [0.0, 1.0e-9], [0.0, 1.0]);
    ir.finalize();
    ir
}

fn multi_span_min_boundary_fixture() -> cadmpeg_ir::document::CadIr {
    use cadmpeg_ir::math::Point3;

    let mut ir = polygon_sheet(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0e-8, 0.0, 0.0),
        Point3::new(1.0e-8, 1.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ]);
    make_planar_nurbs_trimmed_face(&mut ir);
    set_planar_nurbs_surface_with_u_knots(
        &mut ir,
        1,
        vec![0.0, 0.0, 0.001, 1.0, 1.0],
        vec![0.0, 0.001, 1.0],
        [0.0, 1.0],
    );
    ir.finalize();
    ir
}

fn multi_span_max_boundary_fixture() -> cadmpeg_ir::document::CadIr {
    use cadmpeg_ir::math::Point3;

    let mut ir = polygon_sheet(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0 - 1.0e-8, 0.0, 0.0),
        Point3::new(1.0 - 1.0e-8, 1.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ]);
    make_planar_nurbs_trimmed_face(&mut ir);
    set_planar_nurbs_surface_with_u_knots(
        &mut ir,
        1,
        vec![0.0, 0.0, 0.999, 1.0, 1.0],
        vec![0.0, 0.999, 1.0],
        [0.0, 1.0],
    );
    ir.finalize();
    ir
}

fn unclamped_multi_span_boundary_fixture() -> cadmpeg_ir::document::CadIr {
    use cadmpeg_ir::math::Point3;

    let mut ir = polygon_sheet(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0e-8, 0.0, 0.0),
        Point3::new(1.0e-8, 1.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ]);
    make_planar_nurbs_trimmed_face(&mut ir);
    set_planar_nurbs_surface_with_u_knots(
        &mut ir,
        2,
        vec![-1.0, -1.0, 0.0, 0.001, 1.0, 1.0, 1.0],
        vec![-0.5, 0.0005, 0.5005, 1.0],
        [0.0, 1.0],
    );
    ir.finalize();
    ir
}

fn clamped_multi_span_boundary_fixture() -> cadmpeg_ir::document::CadIr {
    use cadmpeg_ir::math::Point3;

    let mut ir = polygon_sheet(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0e-8, 0.0, 0.0),
        Point3::new(1.0e-8, 1.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ]);
    make_planar_nurbs_trimmed_face(&mut ir);
    set_planar_nurbs_surface_with_u_knots(
        &mut ir,
        2,
        vec![0.0, 0.0, 0.0, 0.001, 1.0, 1.0, 1.0],
        vec![0.0, 0.0005, 0.5005, 1.0],
        [0.0, 1.0],
    );
    ir.finalize();
    ir
}

fn set_planar_nurbs_surface_with_u_knots(
    ir: &mut cadmpeg_ir::document::CadIr,
    u_degree: u32,
    u_knots: Vec<f64>,
    u_positions: Vec<f64>,
    [v_min, v_max]: [f64; 2],
) {
    use cadmpeg_ir::geometry::nurbs::{NurbsSurface, NurbsSurfaceAxis, NurbsSurfaceLanes};
    use cadmpeg_ir::geometry::{SolvedSurfaceGeometry, SurfaceGeometry};
    use cadmpeg_ir::math::Point3;

    let lanes = u_positions
        .into_iter()
        .map(|u| vec![Point3::new(u, v_min, 0.0), Point3::new(u, v_max, 0.0)])
        .collect();
    ir.model.surfaces[0].geometry = SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(
        NurbsSurface::from_lanes(
            NurbsSurfaceAxis::new(u_degree, u_knots, false),
            NurbsSurfaceAxis::new(1, vec![v_min, v_min, v_max, v_max], false),
            NurbsSurfaceLanes::new(lanes, None),
            false,
        )
        .expect("multi-span planar patch"),
    ));
}

fn set_planar_nurbs_surface(
    ir: &mut cadmpeg_ir::document::CadIr,
    [u_min, u_max]: [f64; 2],
    [v_min, v_max]: [f64; 2],
) {
    use cadmpeg_ir::geometry::nurbs::{NurbsSurface, NurbsSurfaceAxis, NurbsSurfaceLanes};
    use cadmpeg_ir::geometry::{SolvedSurfaceGeometry, SurfaceGeometry};
    use cadmpeg_ir::math::Point3;

    ir.model.surfaces[0].geometry = SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(
        NurbsSurface::from_lanes(
            NurbsSurfaceAxis::new(1, vec![u_min, u_min, u_max, u_max], false),
            NurbsSurfaceAxis::new(1, vec![v_min, v_min, v_max, v_max], false),
            NurbsSurfaceLanes::new(
                vec![
                    vec![
                        Point3::new(u_min, v_min, 0.0),
                        Point3::new(u_min, v_max, 0.0),
                    ],
                    vec![
                        Point3::new(u_max, v_min, 0.0),
                        Point3::new(u_max, v_max, 0.0),
                    ],
                ],
                None,
            ),
            false,
        )
        .expect("planar patch"),
    ));
}

fn polygon_sheet(points: &[cadmpeg_ir::math::Point3]) -> cadmpeg_ir::document::CadIr {
    use cadmpeg_ir::geometry::{
        Curve, CurveGeometry, SolvedCurveGeometry, SolvedSurfaceGeometry, Surface, SurfaceGeometry,
    };
    use cadmpeg_ir::ids::{
        BodyId, CoedgeId, CurveId, EdgeId, FaceId, LoopId, PointId, RegionId, ShellId, SurfaceId,
        VertexId,
    };
    use cadmpeg_ir::math::Vector3;
    use cadmpeg_ir::topology::{
        Body, BodyKind, Coedge, Edge, Face, Loop, Point, Region, Sense, Shell, Vertex,
    };

    let mut ir = cadmpeg_ir::document::CadIr::empty();
    let body: BodyId = "cadir:model:body#polygon"
        .try_into()
        .expect("valid identity");
    let region: RegionId = "cadir:model:region#polygon"
        .try_into()
        .expect("valid identity");
    let shell: ShellId = "cadir:model:shell#polygon"
        .try_into()
        .expect("valid identity");
    let face: FaceId = "cadir:model:face#polygon"
        .try_into()
        .expect("valid identity");
    let loop_id: LoopId = "cadir:model:loop#polygon"
        .try_into()
        .expect("valid identity");
    let surface: SurfaceId = "cadir:model:surface#polygon"
        .try_into()
        .expect("valid identity");
    let point_ids = (0..points.len())
        .map(|index| {
            PointId::mint(format!("cadir:model:point#polygon.{index}")).expect("identity grammar")
        })
        .collect::<Vec<_>>();
    let vertex_ids = (0..points.len())
        .map(|index| {
            VertexId::mint(format!("cadir:model:vertex#polygon.{index}")).expect("identity grammar")
        })
        .collect::<Vec<_>>();
    let edge_ids = (0..points.len())
        .map(|index| {
            EdgeId::mint(format!("cadir:model:edge#polygon.{index}")).expect("identity grammar")
        })
        .collect::<Vec<_>>();
    let curve_ids = (0..points.len())
        .map(|index| {
            CurveId::mint(format!("cadir:model:curve#polygon.{index}")).expect("identity grammar")
        })
        .collect::<Vec<_>>();
    let coedge_ids = (0..points.len())
        .map(|index| {
            CoedgeId::mint(format!("cadir:model:coedge#polygon.{index}")).expect("identity grammar")
        })
        .collect::<Vec<_>>();
    ir.model.bodies.push(Body {
        id: body.clone(),
        kind: BodyKind::Sheet,
        regions: vec![region.clone()],
        transform: None,
        name: None,
        color: None,
        visible: None,
    });
    ir.model.regions.push(Region {
        id: region.clone(),
        body,
        shells: vec![shell.clone()],
    });
    ir.model
        .shells
        .push(Shell::with_face(shell.clone(), region, face.clone()));
    ir.model.faces.push(Face {
        id: face.clone(),
        shell,
        surface: surface.clone(),
        sense: Sense::Forward,
        loops: cadmpeg_ir::topology::FaceLoops::unspecified(vec![loop_id.clone()]),
        name: None,
        color: None,
        tolerance: None,
    });
    ir.model.loops.push(Loop {
        id: loop_id.clone(),
        face,
        boundary: cadmpeg_ir::topology::LoopBoundary::Ring(
            cadmpeg_ir::topology::LoopRing::new(coedge_ids.clone(), Vec::new())
                .expect("valid loop ring"),
        ),
    });
    ir.model.surfaces.push(Surface {
        id: surface,
        geometry: SurfaceGeometry::Solved(SolvedSurfaceGeometry::Plane(
            cadmpeg_ir::geometry::analytic::PlaneSurface::try_new(
                points[0],
                Vector3::new(0.0, 0.0, 1.0),
                Vector3::new(1.0, 0.0, 0.0),
            )
            .expect("valid plane"),
        )),
        source_object: None,
    });
    for index in 0..points.len() {
        let next = points[(index + 1) % points.len()];
        let delta = Vector3::new(
            next.x - points[index].x,
            next.y - points[index].y,
            next.z - points[index].z,
        );
        let length = delta.norm();
        let direction = Vector3::new(delta.x / length, delta.y / length, delta.z / length);
        ir.model.points.push(Point::new(
            point_ids[index].clone(),
            cadmpeg_ir::features::FinitePoint3::new(points[index])
                .expect("a finite position is a point"),
            None,
        ));
        ir.model.vertices.push(Vertex {
            id: vertex_ids[index].clone(),
            point: point_ids[index].clone(),
            tolerance: None,
        });
        ir.model.curves.push(Curve {
            parameter_range: None,
            id: curve_ids[index].clone(),
            geometry: CurveGeometry::Solved(SolvedCurveGeometry::Line(
                cadmpeg_ir::geometry::analytic::LineCurve::try_new(points[index], direction)
                    .expect("valid line"),
            )),
            source_object: None,
        });
        ir.model.edges.push(Edge {
            id: edge_ids[index].clone(),
            carrier: cadmpeg_ir::topology::EdgeCarrier::new(
                Some(curve_ids[index].clone()),
                Some([0.0, length]),
            )
            .expect("valid edge carrier"),
            start: vertex_ids[index].clone(),
            end: vertex_ids[(index + 1) % points.len()].clone(),
            tolerance: None,
        });
        ir.model.coedges.push(Coedge {
            id: coedge_ids[index].clone(),
            owner_loop: loop_id.clone(),
            edge: edge_ids[index].clone(),
            radial_next: coedge_ids[index].clone(),
            sense: Sense::Forward,
            pcurves: Vec::new(),
            use_curve: None,
        });
    }
    ir.finalize();
    ir
}

fn add_polygon_hole(ir: &mut cadmpeg_ir::document::CadIr, points: &[cadmpeg_ir::math::Point3]) {
    use cadmpeg_ir::geometry::{Curve, CurveGeometry, SolvedCurveGeometry};
    use cadmpeg_ir::ids::{CoedgeId, CurveId, EdgeId, LoopId, PointId, VertexId};
    use cadmpeg_ir::math::Vector3;
    use cadmpeg_ir::topology::{Coedge, Edge, Loop, Point, Sense, Vertex};

    let base = ir.model.edges.len();
    let face = ir.model.faces[0].id.clone();
    let loop_id = LoopId::mint(format!("cadir:model:loop#polygon.{}", ir.model.loops.len()))
        .expect("identity grammar");
    let point_ids = (0..points.len())
        .map(|index| {
            PointId::mint(format!("cadir:model:point#polygon.{}", base + index))
                .expect("identity grammar")
        })
        .collect::<Vec<_>>();
    let vertex_ids = (0..points.len())
        .map(|index| {
            VertexId::mint(format!("cadir:model:vertex#polygon.{}", base + index))
                .expect("identity grammar")
        })
        .collect::<Vec<_>>();
    let edge_ids = (0..points.len())
        .map(|index| {
            EdgeId::mint(format!("cadir:model:edge#polygon.{}", base + index))
                .expect("identity grammar")
        })
        .collect::<Vec<_>>();
    let curve_ids = (0..points.len())
        .map(|index| {
            CurveId::mint(format!("cadir:model:curve#polygon.{}", base + index))
                .expect("identity grammar")
        })
        .collect::<Vec<_>>();
    let coedge_ids = (0..points.len())
        .map(|index| {
            CoedgeId::mint(format!("cadir:model:coedge#polygon.{}", base + index))
                .expect("identity grammar")
        })
        .collect::<Vec<_>>();
    let face_loops = ir.model.faces[0]
        .loops
        .iter()
        .cloned()
        .chain(std::iter::once(loop_id.clone()))
        .collect();
    ir.model.faces[0].loops = cadmpeg_ir::topology::FaceLoops::unspecified(face_loops);
    ir.model.loops.push(Loop {
        id: loop_id.clone(),
        face,
        boundary: cadmpeg_ir::topology::LoopBoundary::Ring(
            cadmpeg_ir::topology::LoopRing::new(coedge_ids.clone(), Vec::new())
                .expect("valid loop ring"),
        ),
    });
    for index in 0..points.len() {
        let next_index = (index + 1) % points.len();
        let next = points[next_index];
        let delta = Vector3::new(
            next.x - points[index].x,
            next.y - points[index].y,
            next.z - points[index].z,
        );
        let length = delta.norm();
        ir.model.points.push(Point::new(
            point_ids[index].clone(),
            cadmpeg_ir::features::FinitePoint3::new(points[index])
                .expect("a finite position is a point"),
            None,
        ));
        ir.model.vertices.push(Vertex {
            id: vertex_ids[index].clone(),
            point: point_ids[index].clone(),
            tolerance: None,
        });
        ir.model.curves.push(Curve {
            parameter_range: None,
            id: curve_ids[index].clone(),
            geometry: CurveGeometry::Solved(SolvedCurveGeometry::Line(
                cadmpeg_ir::geometry::analytic::LineCurve::try_new(
                    points[index],
                    Vector3::new(delta.x / length, delta.y / length, delta.z / length),
                )
                .expect("valid line"),
            )),
            source_object: None,
        });
        ir.model.edges.push(Edge {
            id: edge_ids[index].clone(),
            carrier: cadmpeg_ir::topology::EdgeCarrier::new(
                Some(curve_ids[index].clone()),
                Some([0.0, length]),
            )
            .expect("valid edge carrier"),
            start: vertex_ids[index].clone(),
            end: vertex_ids[next_index].clone(),
            tolerance: None,
        });
        ir.model.coedges.push(Coedge {
            id: coedge_ids[index].clone(),
            owner_loop: loop_id.clone(),
            edge: edge_ids[index].clone(),
            radial_next: coedge_ids[index].clone(),
            sense: Sense::Forward,
            pcurves: Vec::new(),
            use_curve: None,
        });
    }
    ir.finalize();
}

fn make_planar_nurbs_trimmed_face(ir: &mut cadmpeg_ir::document::CadIr) {
    use cadmpeg_ir::geometry::{
        SolvedSurfaceGeometry, SurfaceGeometry,
        nurbs::NurbsSurface,
        pcurve::{Pcurve, PcurveGeometry},
    };

    ir.model.surfaces[0].geometry = SurfaceGeometry::Solved(SolvedSurfaceGeometry::Nurbs(
        NurbsSurface::from_lanes(
            cadmpeg_ir::geometry::nurbs::NurbsSurfaceAxis::new(1, vec![0.0, 0.0, 4.0, 4.0], false),
            cadmpeg_ir::geometry::nurbs::NurbsSurfaceAxis::new(1, vec![0.0, 0.0, 4.0, 4.0], false),
            cadmpeg_ir::geometry::nurbs::NurbsSurfaceLanes::new(
                vec![
                    vec![
                        cadmpeg_ir::math::Point3::new(0.0, 0.0, 0.0),
                        cadmpeg_ir::math::Point3::new(0.0, 4.0, 0.0),
                    ],
                    vec![
                        cadmpeg_ir::math::Point3::new(4.0, 0.0, 0.0),
                        cadmpeg_ir::math::Point3::new(4.0, 4.0, 0.0),
                    ],
                ],
                None,
            ),
            false,
        )
        .expect("valid planar patch"),
    ));
    for index in 0..ir.model.coedges.len() {
        let coedge = &ir.model.coedges[index];
        let edge = ir
            .model
            .edges
            .iter()
            .find(|edge| edge.id == coedge.edge)
            .expect("fixture edge");
        let domain = edge.param_range().expect("fixture edge domain");
        let (start, end) = if coedge.sense == cadmpeg_ir::topology::Sense::Forward {
            (&edge.start, &edge.end)
        } else {
            (&edge.end, &edge.start)
        };
        let vertex_point = |id: &cadmpeg_ir::ids::VertexId| {
            let vertex = ir.model.vertices.iter().find(|vertex| vertex.id == *id)?;
            ir.model
                .points
                .iter()
                .find(|point| point.id == vertex.point)
                .map(|point| point.position().get())
        };
        let start = vertex_point(start).expect("fixture start");
        let end = vertex_point(end).expect("fixture end");
        let scale = domain[1] - domain[0];
        let direction =
            cadmpeg_ir::math::Point2::new((end.x - start.x) / scale, (end.y - start.y) / scale);
        let origin = cadmpeg_ir::math::Point2::new(
            start.x - direction.u * domain[0],
            start.y - direction.v * domain[0],
        );
        let id: cadmpeg_ir::ids::PcurveId = format!("cadir:model:pcurve#general.{index}")
            .try_into()
            .expect("valid identity");
        ir.model.pcurves.push(Pcurve {
            id: id.clone(),
            geometry: PcurveGeometry::Line(
                cadmpeg_ir::geometry::pcurve::LinePcurve::try_new(origin, direction)
                    .expect("valid line pcurve"),
            ),
            metadata: cadmpeg_ir::geometry::pcurve::PcurveMetadata::general(
                None,
                Some(domain),
                Some(
                    cadmpeg_ir::geometry::FitTolerance::try_new(0.0001)
                        .expect("finite non-negative fixture tolerance"),
                ),
            ),
        });
        ir.model.coedges[index].pcurves = vec![cadmpeg_ir::topology::PcurveUse {
            pcurve: id,
            isoparametric: None,
            parameter_range: None,
        }];
    }
    ir.finalize();
}
