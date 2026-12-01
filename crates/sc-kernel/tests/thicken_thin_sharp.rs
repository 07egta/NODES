//! Thin Thicken must not weld the two distinct offsets of a sharp edge.
use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};
use solidcraft_kernel::{Body, box_solid, measure, patch_region, remove_faces, stitch, thicken};

fn corner(length: f64) -> Body {
    let b = box_solid(Vec3::ZERO, Vec3::new(10.0, length, 10.0)).unwrap();
    let remove: Vec<_> = (0..b.face_count()).filter(|&i| b.planar_face(i).is_some_and(|p| p.normal().x < 0.99 && p.normal().z < 0.99)).collect();
    let sheet = remove_faces(&b, &remove).unwrap();
    assert!(sheet.is_surface());
    assert_eq!(sheet.face_count(), 2);
    sheet
}

#[test]
fn thin_outward_corner_keeps_its_two_slabs_and_wedge() {
    let t: f64 = 0.01;
    for length in [100.0, 1_000.0, 10_000.0] {
        let solid = thicken(&corner(length), t, false).unwrap();
        assert!(!solid.is_surface());
        assert_eq!(solid.face_count(), 13, "missing sharp-edge walls at length {length}");
        let expected = 2.0 * 10.0 * length * t + 0.5 * t * t * length;
        let volume = measure(&solid).unwrap().volume;
        assert!((volume - expected).abs() < 1e-7, "{volume}, expected {expected}");
    }
}

#[test]
fn thin_inside_corner_is_still_refused() {
    let sheet = corner(1_000.0);
    for (thickness, symmetric) in [(-0.01, false), (0.02, true)] {
        match thicken(&sheet, thickness, symmetric) {
            Err(e) => assert!(e.to_string().contains("inside corner"), "{e}"),
            Ok(b) => panic!("accepted an inside corner with {} faces", b.face_count()),
        }
    }
}

#[test]
fn thin_coplanar_seam_still_stays_shared() {
    fn panel(left: f64, right: f64) -> Body {
        let outer = Loop2::polygon(&[Vec2::new(left, 0.0), Vec2::new(right, 0.0), Vec2::new(right, 1_000.0), Vec2::new(left, 1_000.0)]);
        patch_region(&Plane::XY, &Region2 { outer, holes: vec![] }).unwrap()
    }
    let b = stitch(&[&panel(0.0, 10.0), &panel(10.0, 20.0)], 1e-6).unwrap();
    let out = thicken(&b, 0.01, true).unwrap();
    assert_eq!(out.face_count(), 10, "no wall along the smooth seam");
    assert!((measure(&out).unwrap().volume - 200.0).abs() < 1e-7);
}
