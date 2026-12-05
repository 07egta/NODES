//! The analytic planar area path must decline malformed or imported face topology instead of
//! borrowing the first wire as the outer loop and subtracting every other loop as a hole.
#![allow(clippy::expect_used)]

use super::{Body, certified_loop_area};
use solidcraft_geom::{Loop2, Vec2, Vec3};
use std::cell::Cell;
use truck_modeling as mt;

fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<[f64; 2]> {
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

fn reversed(points: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    points.into_iter().rev().collect()
}

fn wire(points: &[[f64; 2]]) -> mt::Wire {
    let vertices: Vec<mt::Vertex> = points.iter().map(|p| mt::builder::vertex(mt::Point3::new(p[0], p[1], 0.0))).collect();
    let edges: Vec<mt::Edge> = (0..vertices.len()).map(|i| mt::builder::line(&vertices[i], &vertices[(i + 1) % vertices.len()])).collect();
    mt::Wire::from(edges)
}

fn body(loops: &[Vec<[f64; 2]>]) -> Body {
    let wires: Vec<mt::Wire> = loops.iter().map(|l| wire(l)).collect();
    let face = mt::builder::try_attach_plane(&wires).expect("planar face");
    crate::surfaces::surface_body(vec![face])
}

#[test]
fn a_square_with_a_hole_is_certified() {
    let b = body(&[square(0., 0., 100., 100.), reversed(square(30., 30., 70., 70.))]);
    let area = b.certified_planar_area(&|| false).expect("valid region");
    assert!((area - 8_400.0).abs() < 1e-9, "{area}");
}

#[test]
fn disconnected_outlines_are_not_certified() {
    let b = body(&[square(0., 0., 20., 20.), square(30., 0., 40., 10.)]);
    assert_eq!(b.certified_planar_area(&|| false), None);
}

#[test]
fn an_island_inside_a_hole_is_not_certified() {
    let b = body(&[square(0., 0., 100., 100.), reversed(square(20., 20., 80., 80.)), square(40., 40., 60., 60.)]);
    assert_eq!(b.certified_planar_area(&|| false), None);
}

#[test]
fn a_same_winding_hole_is_not_certified() {
    let b = body(&[square(0., 0., 100., 100.), square(20., 20., 80., 80.)]);
    assert_eq!(b.certified_planar_area(&|| false), None);
}

#[test]
fn a_self_intersecting_outline_is_not_certified() {
    let star = vec![[0.0, 10.0], [-5.878, -8.090], [9.510, 3.090], [-9.510, 3.090], [5.878, -8.090]];
    let b = body(&[star]);
    assert_eq!(b.certified_planar_area(&|| false), None);
}

#[test]
fn a_hole_crossing_the_outer_boundary_is_not_certified() {
    let b = body(&[square(0., 0., 100., 100.), reversed(square(90., 40., 110., 60.))]);
    assert_eq!(b.certified_planar_area(&|| false), None);
}

#[test]
fn a_hole_outside_the_outer_boundary_is_not_certified() {
    let b = body(&[square(0., 0., 100., 100.), reversed(square(120., 0., 130., 10.))]);
    assert_eq!(b.certified_planar_area(&|| false), None);
}

#[test]
fn nested_holes_are_not_certified() {
    let b = body(&[square(0., 0., 100., 100.), reversed(square(10., 10., 90., 90.)), reversed(square(20., 20., 40., 40.))]);
    assert_eq!(b.certified_planar_area(&|| false), None);
}

#[test]
fn a_closed_box_is_certified() {
    let b = crate::build::box_solid(Vec3::ZERO, Vec3::new(10., 20., 30.)).expect("box");
    let area = b.certified_planar_area(&|| false).expect("closed box");
    assert!((area - 2_200.0).abs() < 1e-9, "{area}");
}

#[test]
fn arc_heavy_validation_declines_before_allocating() {
    use std::f64::consts::TAU;

    let radius = 100.0;
    let mut segs = Vec::new();
    for _ in 0..200 {
        segs.push(solidcraft_geom::Seg2::Arc { center: Vec2::ZERO, radius, start: 0.0, sweep: TAU });
    }
    let loop_ = Loop2 { segs };
    let areas = [loop_.signed_area()];
    let mut work = super::PLANAR_AREA_WORK;
    assert_eq!(certified_loop_area(&[loop_], &areas, 1e-4, &mut work, &|| false), None);
}

fn square_loop(x0: f64, y0: f64, x1: f64, y1: f64) -> Loop2 {
    Loop2::polygon(&[Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)])
}

fn separated_hole_loops(count: usize) -> Vec<Loop2> {
    let mut loops = vec![square_loop(0., 0., 100_000., 1_000.)];
    for col in 0..count {
        let x = 20.0 + col as f64 * 100.0;
        loops.push(square_loop(x, 20.0, x + 10.0, 30.0).reversed());
    }
    loops
}

#[test]
fn separated_hole_pair_checks_are_charged_before_bounds_checks() {
    let loops = separated_hole_loops(300);
    let areas: Vec<f64> = loops.iter().map(Loop2::signed_area).collect();
    // The x-sweep is cheap here (the holes are separated in x), but the outer pair pass still
    // has 45,150 pairs. The old pair pass compared all of them without charging; this budget
    // must be exhausted before the pass completes.
    let mut work = 30_000;
    assert_eq!(certified_loop_area(&loops, &areas, 1e-3, &mut work, &|| false), None);
}

#[test]
fn separated_hole_pairs_stay_certified_with_the_full_budget() {
    let loops = separated_hole_loops(300);
    let areas: Vec<f64> = loops.iter().map(Loop2::signed_area).collect();
    let mut work = super::PLANAR_AREA_WORK;
    let area = certified_loop_area(&loops, &areas, 1e-3, &mut work, &|| false).expect("valid separated holes");
    assert!((area - 99_970_000.0).abs() < 1e-9, "{area}");
}

#[test]
fn cancellation_during_bounded_sampling_declines() {
    let outer = Loop2::circle(Vec2::ZERO, 10.0);
    let loops = [outer];
    let areas = [loops[0].signed_area()];
    let mut work = super::PLANAR_AREA_WORK;
    let calls = Cell::new(0usize);
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() > 2
    };
    assert_eq!(certified_loop_area(&loops, &areas, 1e-4, &mut work, &stop), None);
    assert!(calls.get() > 2, "validity should have checked cancellation");
}

#[test]
fn circular_cap_with_eight_mm_chord_stays_analytic_below_one_radius_extent() {
    use solidcraft_geom::Seg2;

    let radius: f64 = 16.0;
    let half: f64 = 4.0;
    let angle = (half / radius).asin();
    let x = (radius * radius - half * half).sqrt();
    let arc = Seg2::Arc {
        center: Vec2::ZERO,
        radius,
        start: -angle,
        sweep: 2.0 * angle,
    };
    let chord = Seg2::Line {
        a: arc.point_at(1.0),
        b: arc.point_at(0.0),
    };
    let loop_ = Loop2 { segs: vec![arc, chord] };
    let expected = radius * radius * (angle - angle.sin() * angle.cos());
    let size = (radius - x).hypot(2.0 * half);
    assert!(size < radius);
    let tolerance = (size * 1e-7).max(1e-9) * 10.0;
    let signed = loop_.signed_area();
    let mut work = super::PLANAR_AREA_WORK;
    let area = certified_loop_area(&[loop_], &[signed], tolerance, &mut work, &|| false)
        .expect("a simple native circular cap should be measured analytically");
    assert!((area - expected).abs() < 1e-10, "area = {area}, expected {expected}");
}

#[test]
fn finer_circular_outline_refuses_oversized_work_and_open_seam() {
    use solidcraft_geom::Seg2;

    let expensive = Seg2::Arc {
        center: Vec2::ZERO,
        radius: 1.0e5,
        start: 0.0,
        sweep: std::f64::consts::TAU,
    };
    assert_eq!(super::validity_segment_points(&expensive, 1.0e-5), None);

    let arc = Seg2::Arc {
        center: Vec2::ZERO,
        radius: 16.0,
        start: -0.25,
        sweep: 0.5,
    };
    let a = arc.point_at(1.0);
    let b = arc.point_at(0.0);
    let chord = Seg2::Line { a, b: Vec2::new(b.x + 1.0e-4, b.y) };
    let invalid = Loop2 { segs: vec![arc, chord] };
    let mut points = 0;
    assert!(super::validity_polyline(&invalid, 8.0e-6, &mut points, &|| false).is_none());
    assert_eq!(points, 0, "open-seam refusal must precede outline allocation");
}
