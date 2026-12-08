//! Independent periodic quad cages for Forms-style modeling.
//!
//! Dimensions specify the control cage, not an analytic CAD surface.
//! General Catmull-Clark subdivision and ACC fitting use the existing Cage API.

use crate::kernel_bridge::{self as kb, R, Stop};
use crate::subd::Cage;
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::TAU;

/// Deliberately bounded before any multiplication or allocation.
pub const MAX_FORM_SEGMENTS: usize = 64;

fn poll(stop: Stop<'_>) -> R<()> {
    if stop() {
        Err(kb::STOPPED.into())
    } else {
        Ok(())
    }
}

fn valid_length(value: f64) -> bool {
    value > kb::tol::ABS && value <= kb::limits::MAX_COORDINATE
}

fn check_segments(segments: usize) -> R<()> {
    if !(4..=MAX_FORM_SEGMENTS).contains(&segments) {
        return Err(format!("分割数は 4〜{MAX_FORM_SEGMENTS} にしてください。"));
    }
    Ok(())
}

/// Revolve a closed radial-height profile. Both periodic seams share indices;
/// there are no duplicated seam vertices. The profile must run with outward
/// winding: outer side upwards, upper side inwards.
fn periodic_profile_cage(
    segments: usize,
    profile: &[[f64; 2]],
    sharp_rings: bool,
    stop: Stop<'_>,
) -> R<Cage> {
    let rows = profile.len();
    let index = |row: usize, col: usize| (row * segments + col) as u32;
    let mut vertices = Vec::with_capacity(rows * segments);
    let mut faces = Vec::with_capacity(rows * segments);
    let mut creases = BTreeSet::new();
    for (row, &[radius, z]) in profile.iter().enumerate() {
        poll(stop)?;
        let next_row = (row + 1) % rows;
        for col in 0..segments {
            let next_col = (col + 1) % segments;
            let angle = TAU * col as f64 / segments as f64;
            let (sin, cos) = angle.sin_cos();
            vertices.push([radius * cos, radius * sin, z]);
            let a = index(row, col);
            let b = index(row, next_col);
            faces.push(vec![
                a,
                b,
                index(next_row, next_col),
                index(next_row, col),
            ]);
            if sharp_rings {
                creases.insert((a.min(b), a.max(b)));
            }
        }
    }
    Cage::from_stored(vertices, faces, creases, BTreeMap::new(), stop)
}

/// Closed ring torus control cage (all vertices have valence four).
///
/// The input radii define the sampled control polygon only. The resulting
/// Catmull-Clark limit and its finite preview are not an exact circular torus.
/// Use the existing exact CAD torus API when exact radii are required.
pub fn torus_cage(
    major_radius: f64,
    minor_radius: f64,
    major_segments: usize,
    minor_segments: usize,
    stop: Stop<'_>,
) -> R<Cage> {
    poll(stop)?;
    check_segments(major_segments)?;
    check_segments(minor_segments)?;
    if !valid_length(major_radius)
        || !valid_length(minor_radius)
        || major_radius - minor_radius <= kb::tol::ABS
        || major_radius + minor_radius > kb::limits::MAX_COORDINATE
    {
        return Err("トーラスの主半径・副半径が無効です。穴のある正の寸法を指定してください。".into());
    }
    let profile: Vec<[f64; 2]> = (0..minor_segments)
        .map(|i| {
            let angle = TAU * i as f64 / minor_segments as f64;
            let (sin, cos) = angle.sin_cos();
            [major_radius + minor_radius * cos, minor_radius * sin]
        })
        .collect();
    periodic_profile_cage(major_segments, &profile, false, stop)
}

/// Straight hollow tube control cage, based at Z=0, with annular end walls.
///
/// The material boundary is closed (genus one), not a sheet cylinder.
/// Sharp rim rings are optional permanent crease tags. They preserve edge
/// intent, not exact circular dimensions, through the existing subdivision.
pub fn tube_cage(
    outer_radius: f64,
    inner_radius: f64,
    height: f64,
    segments: usize,
    sharp_rims: bool,
    stop: Stop<'_>,
) -> R<Cage> {
    poll(stop)?;
    check_segments(segments)?;
    if !valid_length(outer_radius)
        || !valid_length(inner_radius)
        || !valid_length(height)
        || outer_radius - inner_radius <= kb::tol::ABS
    {
        return Err("チューブの内外半径・高さが無効です。正の肉厚を指定してください。".into());
    }
    let profile = [
        [outer_radius, 0.],
        [outer_radius, height],
        [inner_radius, height],
        [inner_radius, 0.],
    ];
    periodic_profile_cage(segments, &profile, sharp_rims, stop)
}
