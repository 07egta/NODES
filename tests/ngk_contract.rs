use nodes::ngk::{
    Backend, Boolean, Curve, ErrorKind, Geometry, Kernel, Mesh, ShapeStore, Solid, Surface,
    Tolerance,
};
use std::sync::Arc;

#[test]
fn native_curve_and_surface_evaluation_preserve_geometry() {
    let k = Kernel::new(Backend::Native).unwrap();
    let circle = Curve::circle([0.; 3], [0., 0., 1.], 2.).unwrap();
    let p = k.curve_point(&circle, 0.25, &|| false).unwrap();
    assert!((p[0].hypot(p[1]) - 2.).abs() < 1e-12);
    let plane = Surface::plane(4., 6.).unwrap();
    assert_eq!(
        k.surface_point(&plane, 0.4, 0.7, &|| false).unwrap(),
        plane.evaluate(0.4, 0.7).unwrap().point
    );
    assert_eq!(
        k.curve_point(&circle, f64::NAN, &|| false)
            .unwrap_err()
            .kind,
        ErrorKind::InvalidInput
    );
    assert_eq!(
        Geometry::Curve(Arc::new(circle)).encode().unwrap_err().kind,
        ErrorKind::Unsupported
    );
    assert_eq!(
        Geometry::Surface(Arc::new(plane))
            .encode()
            .unwrap_err()
            .kind,
        ErrorKind::Unsupported
    );
    assert_eq!(k.tolerance(), Tolerance::default());
}

#[test]
fn shape_cache_does_not_reuse_deleted_ids_or_ignore_cancel() {
    let mut store = ShapeStore::default();
    let g = Geometry::Curve(Arc::new(Curve::circle([0.; 3], [0., 0., 1.], 2.).unwrap()));
    let id = store.insert(g.clone()).unwrap();
    let p = store.sample(id, 0.5, None, &|| false).unwrap();
    assert_eq!(p, store.sample(id, 0.5, None, &|| false).unwrap());
    assert_eq!(
        store.sample(id, 0.5, None, &|| true).unwrap_err().kind,
        ErrorKind::Cancelled
    );
    store.remove(id);
    let next = store.insert(g).unwrap();
    assert_ne!(id, next);
    assert_eq!(
        store.sample(id, 0.5, None, &|| false).unwrap_err().kind,
        ErrorKind::UnknownShape
    );
}

#[test]
fn point_mesh_and_box_snapshots_round_trip() {
    let p = [-0.0, 0.1, f64::MIN_POSITIVE];
    match Geometry::decode_trusted(&Geometry::Point(p).encode().unwrap()).unwrap() {
        Geometry::Point(q) => assert_eq!(p.map(f64::to_bits), q.map(f64::to_bits)),
        _ => panic!("representation changed"),
    }
    let mesh = Arc::new(Mesh {
        vertices: vec![[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]],
        triangles: vec![[0, 1, 2]],
    });
    match Geometry::decode_trusted(&Geometry::Mesh(mesh.clone()).encode().unwrap()).unwrap() {
        Geometry::Mesh(m) => assert_eq!(m, mesh),
        _ => panic!("representation changed"),
    }
    let solid = Arc::new(Solid::box_bounds([1., 2., 3.], [4., 6., 8.]).unwrap());
    match Geometry::decode_trusted(&Geometry::Solid(solid.clone()).encode().unwrap()).unwrap() {
        Geometry::Solid(s) => assert_eq!(s, solid),
        _ => panic!("representation changed"),
    }
    for invalid in [b"NGK02".as_slice(), b"NGK01", b"NGK01\x07", b"NGK01\x01bad"] {
        assert!(Geometry::decode_trusted(invalid).is_err());
    }
}

#[test]
fn explicit_box_transfer_keeps_native_brep_and_topology() {
    let k = Kernel::new(Backend::SolidCraft).unwrap();
    let g = Geometry::Solid(Arc::new(
        Solid::box_bounds([1., 2., 3.], [4., 6., 8.]).unwrap(),
    ));
    let converted = k.convert(&g, &|| false).unwrap();
    let Geometry::Brep(b) = converted else {
        panic!("expected B-rep");
    };
    assert!(!b.body().is_mesh());
    assert_eq!(b.body().face_count(), 6);
    assert_eq!(b.body().edge_count(), 12);
    assert_eq!(b.body().vertex_count(), 8);
    let encoded = Geometry::Brep(b.clone()).encode().unwrap();
    let Geometry::Brep(restored) = Geometry::decode_trusted(&encoded).unwrap() else {
        panic!("expected B-rep");
    };
    assert!(!restored.body().is_mesh());
    assert_eq!(restored.body().face_count(), 6);
    let v = solidcraft_kernel::measure_mass(restored.body())
        .unwrap()
        .volume;
    assert!((v.abs() - 60.).abs() < 1e-6);
    assert_eq!(
        Kernel::new(Backend::Native)
            .unwrap()
            .convert(&Geometry::Brep(restored), &|| false)
            .unwrap_err()
            .kind,
        ErrorKind::Unsupported
    );
    assert_eq!(
        k.boolean_candidate(&b, &b, Boolean::Union, &|| true)
            .unwrap_err()
            .kind,
        ErrorKind::Cancelled
    );
}

#[test]
fn backend_selection_is_explicit() {
    for b in [
        Backend::Monstertruck,
        Backend::Solidcore,
        Backend::SmlibReference,
    ] {
        assert_eq!(
            Kernel::new(b).unwrap_err().kind,
            ErrorKind::BackendUnavailable
        );
    }
}
