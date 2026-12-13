//! Analytic regression tests for the scale-stable differential surface normal.
use nodes::surface_kernel::Sample;

fn sample(du: [f64; 3], dv: [f64; 3]) -> Sample {
    Sample {
        point: [0.; 3],
        du,
        dv,
    }
}

#[test]
fn normal_is_invariant_under_independent_positive_tangent_scaling() {
    let scales = [1e-300, 1e-150, 1., 1e150, 1e300];
    let expected = [-2. / 3., -1. / 3., 2. / 3.];
    let mut worst = 0.0_f64;
    for a in scales {
        for b in scales {
            let n = sample([a, 0., a], [0., 2. * b, b])
                .normal()
                .expect("regular tangent frame");
            for i in 0..3 {
                worst = worst.max((n[i] - expected[i]).abs());
            }
            let reversed = sample([0., 2. * b, b], [a, 0., a])
                .normal()
                .expect("reversed tangent frame");
            for i in 0..3 {
                worst = worst.max((reversed[i] + expected[i]).abs());
            }
        }
    }
    eprintln!("maximum component error over 50 oriented frames: {worst:e}");
    assert!(worst <= 2e-15);
}

#[test]
fn invalid_and_ill_conditioned_frames_are_rejected() {
    for a in [1e-300, 1., 1e300] {
        assert!(sample([a, 0., 0.], [a, 0., 0.]).normal().is_err());
        assert!(sample([a, 0., 0.], [a, a * 1e-14, 0.]).normal().is_err());
        assert!(sample([a, 0., 0.], [0.; 3]).normal().is_err());
    }
    assert!(sample([f64::NAN, 0., 0.], [0., 1., 0.]).normal().is_err());
    assert!(
        sample([1., 0., 0.], [0., f64::INFINITY, 0.])
            .normal()
            .is_err()
    );
}
