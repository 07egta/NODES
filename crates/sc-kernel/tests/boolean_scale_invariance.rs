//! A boolean is the same boolean at any size. The kernel's intersection works with fixed
//! tolerances (mm), so operands far larger than those were made for are intersected at a
//! working size and placed back (`ops::working_frame`): a 100 m box minus a 40 m sphere used to
//! take seconds of retries and fail, while the same shapes a thousand times smaller succeeded.
//! Operands under a millimetre are intersected on copies scaled up by a power of two: a torus
//! and a box 0.04 mm across had no result, while the same pair at 1 and 1e-2 had.
//!
//! Each pair below is built at scales from parts 0.01 mm across, up to well past the largest a
//! node takes (1e5 mm each way), and every result must be a closed solid whose volume and area,
//! divided by the scale's cube and square, and whose face, edge and shell counts, match the
//! result at scale 1 (40 mm parts). The boundary of the up-scaling, a pair a thousandfold apart
//! with neither side in a frame, and a body with a feature two hundredths of its size are held
//! to the same rule by their own tests.
use std::time::{Duration, Instant};

use solidcraft_geom::Vec3;
use solidcraft_kernel::boolean_checked::has_closed_native_shells;
use solidcraft_kernel::{Body, BoolOp, boolean, box_solid, cylinder, measure_mass, sphere, torus};

/// Scales of the 40 mm parts at scale 1: parts 0.4 mm across, 0.04 mm and 0.01 mm, and parts
/// 40 m and 4 km across.
const SCALES: [f64; 6] = [2.5e-4, 1e-3, 1e-2, 1.0, 1e3, 1e5];
/// Relative agreement of volume and area with the scale-1 result, at every scale. The measure
/// meshes every result at the same fraction of its size (a part under 1 mm on a copy scaled up,
/// see `measure::small_mass`: its meshes' floors in mm once put scale 1e-2 5e-4 off), and every
/// result's intersection curves are evaluated to the same share of their operands' size (see
/// `IntersectionCurve::evaluation_tolerance`), except where that share would ask for a distance
/// below 1e-9 mm, the floor its evaluation tolerance holds (a part 0.01 mm across is then held to
/// 1e-7 of itself).
const MATCH: f64 = 1e-6;
/// Per boolean, in a debug build (each takes 0.1 to 2.5 s here).
const BUDGET: Duration = Duration::from_secs(60);

/// Volume and area per the scale's cube and square, and the face, edge and shell counts.
type Measured = (f64, f64, (usize, usize, usize));
type Pair = (&'static str, BoolOp, fn(f64) -> (Body, Body));

fn v(x: f64, y: f64, z: f64, s: f64) -> Vec3 {
    Vec3::new(x, y, z) * s
}

fn measure_at_scale(name: &str, body: &Body, s: f64) -> Measured {
    assert!(has_closed_native_shells(body), "{name} at scale {s:e}: shells not closed");
    assert!(body.validity().is_empty(), "{name} at scale {s:e}: {:?}", body.validity());
    let m = measure_mass(body).unwrap();
    (m.volume / s.powi(3), m.area / s.powi(2), (body.face_count(), body.edge_count(), body.shell_count()))
}

/// `got` against `want` (the reference result) for one scale: volume and area to [`MATCH`], and
/// exactly the same faces, edges and shells.
fn assert_matches(name: &str, s: f64, got: Measured, want: Measured) {
    let (volume, area, topology) = got;
    assert!((volume / want.0 - 1.).abs() < MATCH, "{name} at scale {s:e}: volume {volume} against {}", want.0);
    assert!((area / want.1 - 1.).abs() < MATCH, "{name} at scale {s:e}: area {area} against {}", want.1);
    assert_eq!(topology, want.2, "{name} at scale {s:e}: faces, edges and shells against the reference");
}

/// The boolean at `s`, and its result measured per the scale.
fn boolean_at_scale(name: &str, op: BoolOp, make: fn(f64) -> (Body, Body), s: f64) -> Measured {
    let (a, b) = make(s);
    let started = Instant::now();
    let result = boolean(&a, &b, op).unwrap_or_else(|e| panic!("{name} at scale {s:e}: {e}"));
    let took = started.elapsed();
    let body = result.unwrap_or_else(|| panic!("{name} at scale {s:e}: empty"));
    assert!(took < BUDGET, "{name} at scale {s:e} took {took:?}");
    let measured = measure_at_scale(name, &body, s);
    eprintln!("{name} at scale {s:e}: {took:.2?}, volume {:.6}, area {:.6}, {} faces", measured.0, measured.1, measured.2.0);
    measured
}

// Scale 1 is a node's default box (40 mm); scale 1e3 is a 40 m box and scale 1e5 a 4 km one (the
// largest box a node makes is 1e5 mm each way); scale 1e-2 is a box 0.4 mm wide, scale 1e-3 one
// 0.04 mm wide and scale 2.5e-4 one 0.01 mm wide.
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
        let mut reference: Option<Measured> = None;
        // Scale 1 first: it is what the others are held to.
        for s in std::iter::once(1.0).chain(SCALES.into_iter().filter(|&s| s != 1.0)) {
            let measured = boolean_at_scale(name, op, make, s);
            match reference {
                None => reference = Some(measured),
                Some(want) => assert_matches(name, s, measured, want),
            }
        }
    }
}

/// The boundary of the up-scaling is a millimetre across, the diagonal of the operands' own
/// vertex boxes (`ops::working_frame`, `WORKING_SIZE_MIN`), not the side of a cube: a box with a
/// notch cut out of it, a ten-thousandth of that either side of the boundary, is the same
/// boolean as the 40 mm one, whether its operands are scaled up or taken as they lie.
///
/// The pair is all planes, so its volume, area and topology are exact at any size and the frame
/// decision is all that changes. A curved pair cannot be held to [`MATCH`] there: what its
/// measure reports depends on its mesh's chord tolerance, and the measure's floors in mm make
/// that share 1e-4 on a millimetre part and 5e-5 at 40 mm, so the measurements would differ, not
/// the boolean.
#[test]
fn the_boundary_of_the_up_scaling_is_the_same_boolean() {
    // 40 mm × √3: the scale at which the block is a millimetre across (the wedge is smaller).
    let boundary = 1.0 / 69.28203230275509;
    let notch = |s: f64| {
        let block = box_solid(v(-20., -20., 0., s), v(20., 20., 40., s)).unwrap();
        let wedge = box_solid(v(10., -10., 30., s), v(30., 10., 55., s)).unwrap();
        (block, wedge)
    };
    let (name, op) = ("notched box", BoolOp::Cut);
    let reference = boolean_at_scale(name, op, notch, 1.0);
    // The notch is cut: a tenth of the block's volume, and its walls are faces of their own.
    assert!((reference.0 / 62_000. - 1.).abs() < MATCH, "volume {} against 62000", reference.0);
    assert!(reference.2.0 > 6, "the notch adds walls to the block's six faces: {} faces", reference.2.0);
    for s in [boundary * (1.0 - 1e-4), boundary, boundary * (1.0 + 1e-4)] {
        assert_matches(name, s, boolean_at_scale(name, op, notch, s), reference);
    }
}

/// A thousandfold apart with neither side in the frame: parts 2 mm across and parts 2 m across,
/// both between the sizes the up-scaling and the working frame are for, so only the tolerances'
/// share of the operands' size carries the scale between them.
#[test]
fn parts_two_millimetres_and_two_metres_across_are_the_same_boolean() {
    let (name, op, make) = PAIRS[0];
    let small = boolean_at_scale(name, op, make, 0.05);
    let large = boolean_at_scale(name, op, make, 50.0);
    assert_matches(name, 50.0, large, small);
}

/// A feature two hundredths of its body's size: a Ø0.1 mm bore through a 20 mm cube, and the
/// same bore a thousand times larger through a cube a thousand times larger (20 m), which the
/// frame brings back to the working size. A body this uneven is why the retries scale their
/// tolerance to where the tool meets it: the bore must be a wall of its own at either size, and
/// take out the same share of the body.
#[test]
fn a_bore_two_hundredths_of_its_body_is_the_same_bore_a_thousand_times_larger() {
    let bore = |s: f64| {
        let block = box_solid(v(-10., -10., 0., s), v(10., 10., 20., s)).unwrap();
        // Proud of both faces, so it is a bore and not a blind hole.
        let drill = cylinder(v(3., -4., -1., s), Vec3::Z, 0.05 * s, 22. * s).unwrap();
        let started = Instant::now();
        let body = boolean(&block, &drill, BoolOp::Cut).unwrap_or_else(|e| panic!("scale {s:e}: {e}")).expect("the block is left");
        let took = started.elapsed();
        assert!(took < BUDGET, "scale {s:e} took {took:?}");
        measure_at_scale("bore", &body, s)
    };
    let small = bore(1.0);
    let large = bore(1e3);
    assert_matches("bore", 1e3, large, small);
    // The bore is there: a wall of its own, and the volume it takes out of the block (2e-5 of
    // the cube). A result without it, or with it cut down to a triangle by the boolean's coarse
    // tolerance, is far outside that.
    assert!(small.2.0 > 6, "the bore adds a wall to the block's six faces: {} faces", small.2.0);
    let removed = std::f64::consts::PI * 0.05f64.powi(2) * 20.;
    assert!((8.0e3 - removed - small.0).abs() < 0.05 * removed, "volume {} against {}", small.0, 8.0e3 - removed);
}

/// The case that was reported: the largest box a node makes (1e5 mm each way) minus a sphere of
/// radius 4e4 mm sunk into its top, against the same shapes a thousand times smaller.
#[test]
fn largest_node_box_minus_sphere_matches_its_small_copy() {
    let make = |s: f64| {
        let block = box_solid(v(-50., -50., 0., s), v(50., 50., 100., s)).unwrap();
        let ball = sphere(v(0., 0., 100., s), 40. * s).unwrap();
        (block, ball)
    };
    let (name, op) = ("box - sphere", BoolOp::Cut);
    let small = boolean_at_scale(name, op, make, 1.0);
    let large = boolean_at_scale(name, op, make, 1e3);
    assert_matches(name, 1e3, large, small);
    // A box 100 wide less the half of the sphere below its top face.
    let cap = std::f64::consts::PI * 40f64.powi(2) * (3. * 40. - 40.) / 3.;
    assert!((small.0 - (1e6 - cap)).abs() < 1e-3 * 1e6, "volume {} against {}", small.0, 1e6 - cap);
}
