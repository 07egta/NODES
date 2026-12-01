//! A solid face offset must not move an intact thin sheet through its opposite wall.
use solidcraft_geom::Vec3;
use solidcraft_kernel::{Body, box_solid, measure, offset_solid_faces};

fn plate(x: f64, y: f64, thickness: f64) -> (Body, usize) {
    let plate = box_solid(Vec3::ZERO, Vec3::new(x, y, thickness)).unwrap();
    let top = (0..plate.face_count()).find(|i| plate.face_plane(*i).is_some_and(|p| p.normal().z > 0.99 && p.origin.z > 0.99 * thickness)).unwrap();
    (plate, top)
}

#[test]
fn a_thin_planar_wall_cannot_be_offset_through_its_opposite_face() {
    for (x, y, t) in [(10.0, 10.0, 10.0), (10.0, 10_000.0, 0.005)] {
        let (b, face) = plate(x, y, t);
        match offset_solid_faces(&b, Some(&[face]), -2.0 * t) {
            Ok(b) => panic!("accepted an inside-out solid: volume {:?}", measure(&b).ok().map(|m| m.volume)),
            Err(e) => assert!(e.to_string().contains("faces would cross"), "{e}"),
        }
        assert!(offset_solid_faces(&b, Some(&[face]), -t).is_err(), "exactly collapsed wall");
    }
}

#[test]
fn a_thin_planar_wall_accepts_valid_moves_on_both_sides() {
    let (b, top) = plate(10.0, 10_000.0, 0.005);
    for (d, expected) in [(-0.0025, 250.0), (0.0025, 750.0)] {
        let out = offset_solid_faces(&b, Some(&[top]), d).unwrap();
        let measured = measure(&out).unwrap().volume;
        assert!((measured - expected).abs() < 1e-8, "got {measured} instead of {expected}");
    }
}
