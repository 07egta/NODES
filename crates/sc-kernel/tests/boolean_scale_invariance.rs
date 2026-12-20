//! A boolean is the same boolean at any size. The kernel's intersection works with fixed
//! tolerances (mm), so operands far larger than those were made for are intersected at a
//! working size and placed back (`ops::working_frame`): a 100 m box minus a 40 m sphere used to
//! take seconds of retries and fail, while the same shapes a thousand times smaller succeeded.
//! Operands under a millimetre are intersected on copies scaled up by a power of two: a torus
//! and a box 0.04 mm across had no result, while the same pair at 1 and 1e-2 had.
//!
//! Each pair below is built at scales from parts 0.04 mm across up to well past the largest a
//! node takes (1e5 mm), and every result must be a closed solid whose volume and area, divided
//! by the scale's cube and square, match the result at scale 1 (40 mm parts).
use std::time::{Duration, Instant};

use solidcraft_geom::Vec3;
use solidcraft_kernel::boolean_checked::has_closed_native_shells;
use solidcraft_kernel::{Body, BoolOp, boolean, box_solid, cylinder, measure_mass, sphere, torus};

const SCALES: [f64; 5] = [1e-3, 1e-2, 1.0, 1e3, 1e5];
/// Relative agreement of volume and area with the scale-1 result, at every scale. The measure
/// meshes every result at the same fraction of its size (a part under 1 mm on a copy scaled up,
/// see `measure::small_mass`: its meshes' floors in mm once put scale 1e-2 5e-4 off). The
/// results agree to 1e-9, except the torus cut at scale 1e-3, whose area is 2.8e-7 off (volume
/// 1.6e-8): its intersection curve evaluates at that size, where truck's fixed `TOLERANCE` (1e-6
/// mm) is 1.7e-4 of the torus's minor radius.
const MATCH: f64 = 1e-6;
/// Per boolean, in a debug build (each takes 0.1 to 2.5 s here).
const BUDGET: Duration = Duration::from_secs(60);

type Pair = (&'static str, BoolOp, fn(f64) -> (Body, Body));

fn v(x: f64, y: f64, z: f64, s: f64) -> Vec3 {
    Vec3::new(x, y, z) * s
}

// Scale 1 is a node's default box (40 mm); scale 1e5 is near the kernel's largest box (1e7 mm
// across), scale 1e-2 a box 0.4 mm wide and scale 1e-3 one 0.04 mm wide.
const PAIRS: [Pair; 3] = [
    ("box - sphere", BoolOp::Cut, |s| (box_solid(v(-20., -20., 0., s), v(20., 20., 40., s)).unwrap(), sphere(v(0., 0., 40., s), 16. * s).unwrap())),
    ("cylinder + box", BoolOp::Union, |s| {
        (cylinder(v(0., 0., -8., s), Vec3::Z, 12. * s, 40. * s).unwrap(), box_solid(v(4., -8., 0., s), v(28., 8., 20., s)).unwrap())
    }),
    ("torus & box", BoolOp::Intersect, |s| {
        (torus(Vec3::ZERO, 16. * s, 6. * s).unwrap(), box_solid(v(0., -40., -40., s), v(40., 40., 2., s)).unwrap())
    }),
];

#[test]
fn booleans_are_the_same_at_every_scale() {
    for (name, op, make) in PAIRS {
        let mut reference: Option<(f64, f64)> = None;
        // Scale 1 first: it is what the others are held to.
        for s in std::iter::once(1.0).chain(SCALES.into_iter().filter(|&s| s != 1.0)) {
            let (a, b) = make(s);
            let started = Instant::now();
            let result = boolean(&a, &b, op).unwrap_or_else(|e| panic!("{name} at scale {s:e}: {e}"));
            let took = started.elapsed();
            let body = result.unwrap_or_else(|| panic!("{name} at scale {s:e}: empty"));
            assert!(took < BUDGET, "{name} at scale {s:e} took {took:?}");
            assert!(has_closed_native_shells(&body), "{name} at scale {s:e}: shells not closed");
            assert!(body.validity().is_empty(), "{name} at scale {s:e}: {:?}", body.validity());
            let m = measure_mass(&body).unwrap();
            let (volume, area) = (m.volume / s.powi(3), m.area / s.powi(2));
            eprintln!("{name} at scale {s:e}: {took:.2?}, volume {volume:.6}, area {area:.6}, {} faces", body.face_count());
            match reference {
                None => reference = Some((volume, area)),
                Some((v1, a1)) => {
                    assert!((volume / v1 - 1.).abs() < MATCH, "{name} at scale {s:e}: volume {volume} against {v1} at scale 1");
                    assert!((area / a1 - 1.).abs() < MATCH, "{name} at scale {s:e}: area {area} against {a1} at scale 1");
                }
            }
        }
    }
}

/// The case that was reported: the largest box a node makes (1e5 mm each way) minus a sphere of
/// radius 4e4 mm sunk into its top, against the same shapes a thousand times smaller.
#[test]
fn largest_node_box_minus_sphere_matches_its_small_copy() {
    let cut = |s: f64| {
        let block = box_solid(v(-50., -50., 0., s), v(50., 50., 100., s)).unwrap();
        let ball = sphere(v(0., 0., 100., s), 40. * s).unwrap();
        let started = Instant::now();
        let body = boolean(&block, &ball, BoolOp::Cut).unwrap_or_else(|e| panic!("scale {s:e}: {e}")).expect("material is left");
        let took = started.elapsed();
        assert!(took < BUDGET, "scale {s:e} took {took:?}");
        assert!(has_closed_native_shells(&body), "scale {s:e}: shells not closed");
        let m = measure_mass(&body).unwrap();
        (m.volume / s.powi(3), m.area / s.powi(2))
    };
    let (small, large) = (cut(1.0), cut(1e3));
    assert!((large.0 / small.0 - 1.).abs() < MATCH, "volume {} against {}", large.0, small.0);
    assert!((large.1 / small.1 - 1.).abs() < MATCH, "area {} against {}", large.1, small.1);
    // A box 100 wide less the half of the sphere below its top face.
    let cap = std::f64::consts::PI * 40f64.powi(2) * (3. * 40. - 40.) / 3.;
    assert!((small.0 - (1e6 - cap)).abs() < 1e-3 * 1e6, "volume {} against {}", small.0, 1e6 - cap);
}
