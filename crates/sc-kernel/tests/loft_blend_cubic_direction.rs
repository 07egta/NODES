//! A cubic cross-section run must retain the direction of its third derivative near either end.
use solidcraft_geom::Vec3;
use solidcraft_kernel::loft_blend::loft_blend;
use solidcraft_kernel::{Body, Continuity, Frame, sample_grid};

const STEPS: usize = 990;

fn cubic_loft(count: usize, reversed: bool) -> Body {
    let sections: Vec<Vec<Frame>> = (0..count)
        .map(|i| {
            let t = i as f64 / (count - 1) as f64;
            let (u, sign) = if reversed { (1.0 - t, -1.0) } else { (t, 1.0) };
            let leave =
                Vec3::new(3.0 * u * u, 0.0, 30.0) * if i + 1 == count { -sign } else { sign };
            [0.0, 2.0]
                .into_iter()
                .map(|y| Frame {
                    p: Vec3::new(u * u * u, y, 30.0 * u),
                    leave,
                    bend: Vec3::ZERO,
                    bend_change: Vec3::ZERO,
                })
                .collect()
        })
        .collect();
    loft_blend(&sections, [Continuity::G3, Continuity::G3], [0.0, 0.0], 2).unwrap()
}

fn d3x(points: &[Vec<Vec3>], index: usize, backwards: bool) -> f64 {
    // Eight equally spaced samples on the same degree <= 7 polynomial span.
    // These weights differentiate every monomial 1,u,…,u⁷ exactly at u=0.
    let weights = [
        -967.0, 5104.0, -11_787.0, 15_560.0, -12_725.0, 6432.0, -1849.0, 232.0,
    ];
    let delta = if backwards { -8 } else { 8 };
    let x0 = points[index][0].x;
    let sum: f64 = weights
        .into_iter()
        .enumerate()
        .map(|(j, c)| c * (points[(index as isize + delta * j as isize) as usize][0].x - x0))
        .sum();
    sum / (120.0 * (delta as f64 / STEPS as f64).powi(3))
}

#[test]
fn cubic_run_is_positive_at_the_penultimate_section_from_both_sides() {
    for count in [4, 6] {
        for reversed in [false, true] {
            let body = cubic_loft(count, reversed);
            let q = sample_grid(&body, STEPS + 1, 2).unwrap();
            let expected = if reversed { -6.0 } else { 6.0 };
            for i in 1..count - 1 {
                let j = STEPS * i / (count - 1);
                let left = d3x(&q, j, true);
                let right = d3x(&q, j, false);
                assert!(
                    (left - expected).abs() < 1e-6 && (right - expected).abs() < 1e-6,
                    "count {count} reversed {reversed} section {i}: x''' {left:.6}, {right:.6} versus {expected}"
                );
            }
        }
    }
}
