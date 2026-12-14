//! Exact bodies as large as their nodes allow mesh within the triangle budget, quickly, and
//! stop when cancelled; bodies up to 2.5 m keep the meshes they always had.
use nodes::kernel_bridge::{self as kb, Bool, BrepValue, limits, tol};
use nodes::model::{Mesh, NodeKind as K, Value};
use nodes::nurbs_nodes;
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn go() -> bool {
    false
}

/// The work a huge body's mesh may take is bounded by its triangle count ([`FEW`]); the clock
/// only catches a hang. It is generous because a debug build on a loaded machine runs several
/// times slower than alone (the meshes themselves take well under a second; a sphere of radius
/// 1e5 used to take about 9 s and then fail on the triangle budget).
const QUICK: Duration = Duration::from_secs(60);

/// Far fewer triangles than [`limits::MAX_TRIANGLES`]: with at most 10 000 chords across its
/// diagonal ([`tol::CHORD_LARGE_FRACTION`]), the densest primitive (a torus) makes about
/// 90 000, whatever its size.
const FEW: usize = 150_000;

fn node(kind: K, args: &[f64], stop: &dyn Fn() -> bool) -> Result<Arc<BrepValue>, String> {
    let values: Vec<Value> = args.iter().map(|&x| Value::Number(x)).collect();
    let refs: Vec<&Value> = values.iter().collect();
    match nurbs_nodes::run(kind, &refs, stop)?.into_iter().next() {
        Some(Value::Brep(b)) => Ok(b),
        other => Err(format!("not a B-rep: {other:?}")),
    }
}

fn check_budget(name: &str, b: &BrepValue, took: Duration) {
    let m = b.preview();
    eprintln!("{name}: {} triangles in {took:?}", m.triangles.len());
    assert!(
        !m.triangles.is_empty() && m.triangles.len() <= FEW.min(limits::MAX_TRIANGLES),
        "{name}: {} triangles",
        m.triangles.len()
    );
    assert!(b.is_closed(), "{name}: preview not closed");
    assert!(took < QUICK, "{name}: took {took:?}");
}

#[test]
fn exact_sphere_meshes_at_its_largest_radii() {
    for radius in [1e4, 1e5] {
        let started = Instant::now();
        let b =
            node(K::ExactSphere, &[radius], &go).unwrap_or_else(|e| panic!("sphere {radius}: {e}"));
        check_budget(&format!("sphere {radius}"), &b, started.elapsed());
        // Still a faithful sphere: every vertex on it, the facets within the chord tolerance.
        let chord = tol::chord(b.body().size());
        let m = b.preview();
        for p in &m.vertices {
            let r = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
            assert!(
                (r - radius).abs() <= 1e-6 * radius,
                "{radius}: vertex at {r}"
            );
        }
        for t in &m.triangles {
            let c = t.map(|i| m.vertices[i as usize]);
            let mid = [0, 1, 2].map(|k| (c[0][k] + c[1][k] + c[2][k]) / 3.);
            let r = (mid[0] * mid[0] + mid[1] * mid[1] + mid[2] * mid[2]).sqrt();
            assert!(radius - r <= chord * 1.5, "{radius}: sag {}", radius - r);
        }
        let exact = 4. / 3. * std::f64::consts::PI * radius.powi(3);
        let volume = b.volume().unwrap();
        assert!((volume - exact).abs() / exact < 1e-3, "{radius}: {volume}");
        // `BrepValue::volume` is the kernel's exact volume; check the preview itself too.
        let mesh_volume = kb::mesh_volume(m.as_ref());
        let error = (mesh_volume - exact).abs() / exact;
        assert!(
            error < 1e-3,
            "{radius}: preview mesh volume {mesh_volume} vs {exact} (error {error})"
        );
    }
}

#[test]
fn other_exact_primitives_mesh_at_their_largest_sizes() {
    let cases: [(&str, K, &[f64]); 5] = [
        ("box", K::ExactBox, &[1e5, 1e5, 1e5]),
        ("cylinder", K::ExactCylinder, &[1e5, 1e5]),
        ("thin tall cylinder", K::ExactCylinder, &[0.01, 1e5]),
        ("torus", K::ExactTorus, &[1e5, 5e4]),
        ("thin torus", K::ExactTorus, &[1e5, 100.]),
    ];
    for (name, kind, args) in cases {
        let started = Instant::now();
        let b = node(kind, args, &go).unwrap_or_else(|e| panic!("{name}: {e}"));
        check_budget(name, &b, started.elapsed());
    }
}

#[test]
fn booleans_of_the_largest_bodies_mesh_within_the_budget() {
    let block = kb::box_solid(1e5, 1e5, 1e5, &go).unwrap();
    let bore = kb::cylinder([0., 0., 5e4], [0., 0., 1.], 3e4, 1e5, &go).unwrap();
    for op in [Bool::Difference, Bool::Union] {
        let started = Instant::now();
        let b = kb::boolean(&block, &bore, op, &go).unwrap_or_else(|e| panic!("{op:?}: {e}"));
        check_budget(&format!("{op:?}"), &b, started.elapsed());
    }
}

/// Cancelling at any of the node's checks stops it, and the checks come often enough while a
/// huge body is meshed.
#[test]
fn cancelling_a_huge_sphere_stops_promptly() {
    // Count the checks of a full run, and the longest stretch between two of them.
    let polls = Cell::new(0usize);
    let last = RefCell::new(Instant::now());
    let longest = Cell::new(Duration::ZERO);
    let watch = || {
        polls.set(polls.get() + 1);
        let now = Instant::now();
        longest.set(longest.get().max(now - *last.borrow()));
        *last.borrow_mut() = now;
        false
    };
    node(K::ExactSphere, &[1e5], &watch).unwrap();
    let total = polls.get();
    assert!(total >= 4, "only {total} cancel checks");
    assert!(
        longest.get() < QUICK,
        "{:?} without a cancel check",
        longest.get()
    );
    // The first checks, some along the way, and the last.
    let mut at_checks: Vec<usize> = (1..=4).chain((1..8).map(|k| k * total / 8)).collect();
    at_checks.push(total);
    for at in at_checks {
        let seen = Cell::new(0usize);
        let stop = || {
            seen.set(seen.get() + 1);
            seen.get() >= at
        };
        let started = Instant::now();
        let result = node(K::ExactSphere, &[1e5], &stop);
        assert_eq!(
            result.err().as_deref(),
            Some(kb::STOPPED),
            "cancel at check {at}"
        );
        assert!(started.elapsed() < QUICK, "cancel at check {at}");
    }
}

/// Mirrors the private `CANCEL_STRIDE` in `src/kernel_bridge.rs`; the exact check count
/// assertion below makes a drift in production visible here.
const CANCEL_STRIDE: usize = 65_536;

#[test]
fn cancelling_a_huge_torus_stops_in_the_triangle_loop() {
    let b = kb::torus(1e5, 5e4, &go).unwrap();
    let size = b.body().size();
    let raw = b.body().tessellate(tol::chord(size)).unwrap();
    let triangles = raw.triangles.len();
    let points = raw.positions.len();
    // `Body::tessellate` expands to per-corner vertices, so the weld loop sees three points
    // per triangle.
    assert_eq!(points, triangles * 3, "per-corner expansion");
    assert!(
        triangles > CANCEL_STRIDE,
        "torus has {triangles} triangles; the triangle loop is only checked above {CANCEL_STRIDE}"
    );
    let weld_polls = (points - 1) / CANCEL_STRIDE;
    let triangle_polls = (triangles - 1) / CANCEL_STRIDE;
    // Two checks around `kernel`, one per weld chunk, one per triangle chunk, and the final
    // check after the triangle loop.
    let expected_polls = 2 + weld_polls + triangle_polls + 1;

    let polls = Cell::new(0usize);
    let watch = || {
        polls.set(polls.get() + 1);
        false
    };
    kb::display_mesh(b.body(), &watch).unwrap();
    assert_eq!(
        polls.get(),
        expected_polls,
        "cancel check count changed; update the stride/phase assumptions"
    );

    // Stop at the first check in the triangle loop: after the two kernel checks and all
    // point-weld checks.
    let stop_at = 2 + weld_polls + 1;
    let seen = Cell::new(0usize);
    let stop = || {
        seen.set(seen.get() + 1);
        seen.get() >= stop_at
    };
    assert_eq!(
        kb::display_mesh(b.body(), &stop).err().as_deref(),
        Some(kb::STOPPED),
        "cancel at the first triangle-loop check"
    );
}

#[test]
fn welding_a_large_mesh_looks_at_the_cancel_flag() {
    let b = kb::sphere([0.; 3], 1e5, &go).unwrap();
    let polls = Cell::new(0usize);
    let watch = || {
        polls.set(polls.get() + 1);
        false
    };
    let quiet = kb::display_mesh(b.body(), &watch).unwrap();
    // A few checks around the kernel call, and more while the triangles are welded.
    assert!(polls.get() > 4, "{} checks", polls.get());
    assert_eq!(&quiet, &**b.preview());
    let after_kernel = Cell::new(0usize);
    let stop = || {
        after_kernel.set(after_kernel.get() + 1);
        after_kernel.get() > 2
    };
    assert_eq!(
        kb::display_mesh(b.body(), &stop).err().as_deref(),
        Some(kb::STOPPED)
    );
}

/// The display tolerance for bodies up to 2.5 m is the one it always was, so their meshes
/// (a pure function of the tolerance) are bit for bit the same.
#[test]
fn bodies_up_to_two_and_a_half_metres_keep_their_meshes() {
    let before = |size: f64| (size * tol::CHORD_FRACTION).clamp(tol::CHORD_MIN, tol::CHORD_MAX);
    let mut size = 1e-3;
    while size <= 2500. {
        assert_eq!(tol::chord(size).to_bits(), before(size).to_bits(), "{size}");
        size *= 1.001;
    }
    assert_eq!(tol::chord(2500.).to_bits(), before(2500.).to_bits());
    for (name, kind, args) in [
        ("sphere", K::ExactSphere, &[20.][..]),
        ("large sphere", K::ExactSphere, &[1000.][..]),
        ("box", K::ExactBox, &[40., 40., 30.][..]),
        ("cylinder", K::ExactCylinder, &[15., 40.][..]),
        ("torus", K::ExactTorus, &[30., 8.][..]),
    ] {
        let b = node(kind, args, &go).unwrap();
        let size = b.body().size();
        assert!(size <= 2500., "{name}: {size}");
        // The mesh at the old tolerance, welded as the preview is.
        let old = b.body().tessellate(before(size)).unwrap();
        let points: Vec<[f64; 3]> = old.positions.iter().map(|p| [p.x, p.y, p.z]).collect();
        let (vertices, map) = kb::weld(&points, tol::weld(size));
        let triangles: Vec<[u32; 3]> = old
            .triangles
            .iter()
            .map(|t| t.map(|i| map[i as usize]))
            .filter(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2])
            .collect();
        let expected = Mesh {
            vertices,
            triangles,
        };
        assert_eq!(**b.preview(), expected, "{name}");
    }
}

/// The chord follows the size of a body's largest piece, not the gap between its pieces: two
/// 10 mm cylinders 131 m apart mesh as finely as one of them alone, and their union keeps a
/// closed preview of the right volume.
#[test]
fn far_apart_small_pieces_keep_their_own_chord() {
    let at = |x: f64| kb::cylinder([x, 0., 0.], [0., 0., 1.], 5., 10., &go).unwrap();
    let (left, right) = (at(-65536.), at(65536.));
    let alone = tol::body_chord(left.body());
    assert_eq!(alone, tol::chord(left.body().size()));
    let both = kb::boolean(&left, &right, Bool::Union, &go).unwrap();
    assert_eq!(both.body().shell_count(), 2);
    assert!(both.body().size() > 1e5, "{}", both.body().size());
    assert!(
        both.body().piece_size() < 20.,
        "{}",
        both.body().piece_size()
    );
    // The gap would have made it 13 m, wider than the cylinders.
    assert!(tol::chord(both.body().size()) > 10.);
    assert_eq!(tol::body_chord(both.body()), tol::CHORD_MAX);
    assert!(both.is_closed());
    let exact = 2. * 250. * std::f64::consts::PI;
    let volume = both.volume().unwrap();
    assert!((volume - exact).abs() < exact * 1e-6, "{volume}");
    // A piece size that means nothing falls back to the whole size.
    for piece in [f64::NAN, 0., -1., 1e9] {
        assert_eq!(tol::chord_in_pieces(1e6, piece), tol::chord(1e6), "{piece}");
    }
    assert_eq!(
        tol::chord_in_pieces(1e6, 1e5),
        1e5 * tol::CHORD_LARGE_FRACTION
    );
}
