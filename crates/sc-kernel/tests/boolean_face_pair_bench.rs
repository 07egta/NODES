//! Independent full-operation fixture. Copy only this file onto the base commit
//! and run the same release command there and on the candidate branch.
use std::time::Instant;
use truck_meshalgo::prelude::*;
use truck_modeling::{Point3, Solid, Vector3, builder};

fn cuboid(origin: Point3, size: Vector3) -> Solid {
    let v = builder::vertex(origin);
    let e = builder::tsweep(&v, Vector3::new(size.x, 0.0, 0.0));
    let f = builder::tsweep(&e, Vector3::new(0.0, size.y, 0.0));
    builder::tsweep(&f, Vector3::new(0.0, 0.0, size.z))
}

#[test]
#[ignore = "release-mode complete B-rep Boolean benchmark"]
fn repeated_through_holes() {
    for n in [8, 16, 32] {
        let width = n as f64 * 4.0;
        let mut part = cuboid(Point3::new(0.0, 0.0, 0.0), Vector3::new(width, 3.0, 1.0));
        let start = Instant::now();
        for i in 0..n {
            let mut tool = cuboid(
                Point3::new(i as f64 * 4.0 + 1.0, 1.0, -1.0),
                Vector3::new(1.0, 1.0, 3.0),
            );
            tool.not();
            part = truck_shapeops::and(&part, &tool, 0.05)
                .unwrap_or_else(|| panic!("cut {i}/{n} failed"));
        }
        let elapsed = start.elapsed();
        let mesh = part.triangulation(0.05).to_polygon();
        let expected = width * 3.0 - n as f64;
        assert!((mesh.volume().abs() - expected).abs() < expected * 1e-5);
        println!("holes={n} faces={} full_boolean={elapsed:?} volume={expected}", part.face_iter().count());
    }
}
