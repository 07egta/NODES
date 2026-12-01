use solidcraft_kernel::{FairOptions, fair_curve};

#[test]
fn cubic_fairing_is_invariant_to_a_large_cad_world_origin() {
    let knots = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    let opts = FairOptions {
        iterations: 3,
        ..FairOptions::default()
    };
    // C(t)=(30t,0,3ht(1-t)), so ∫|C''|²dt = 36h². All input positions
    // (including h) are exactly representable after applying these origins.
    let h = 0.03125;
    for origin in [
        [0.0, 0.0, 0.0],
        [1_048_576.0, -1_048_576.0, 1_048_576.0],
        [-16_777_216.0, 8_388_608.0, 16_777_216.0],
    ] {
        let ctrl = std::array::from_fn::<_, 4, _>(|i| {
            [
                origin[0] + 10.0 * i as f64,
                origin[1],
                origin[2] + if i == 1 || i == 2 { h } else { 0.0 },
            ]
        });
        let out = fair_curve(3, &knots, &ctrl, &opts).unwrap();
        eprintln!("{origin:?}: {:?}", out.report);
        assert!(
            (out.report.energy_before - 36.0 * h * h).abs() < 1e-8,
            "input energy"
        );
        assert!(
            out.report.energy_after < 1e-8,
            "full step should straighten the curve"
        );
        assert!((out.report.movement - h).abs() < 1e-8);
        assert!(out.report.steps >= 1);
        assert_eq!([out.ctrl[0], out.ctrl[3]], [ctrl[0], ctrl[3]]);
        for i in 1..=2 {
            assert!((out.ctrl[i][0] - ctrl[i][0]).abs() <= 1e-8);
            assert!((out.ctrl[i][1] - origin[1]).abs() <= 1e-8);
            assert!((out.ctrl[i][2] - origin[2]).abs() <= 1e-8);
        }
    }
}

#[test]
fn bicubic_fairing_is_invariant_to_a_large_cad_world_origin() {
    use solidcraft_geom::Grid;
    use solidcraft_kernel::fair_net;

    let knots = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    let opts = FairOptions {
        iterations: 3,
        ..FairOptions::default()
    };
    let h = 0.03125;
    // P(u,v)=(30u, 15v, 9hu(1-u)v(1-v)). Integrating the thin-plate energy
    // gives h²(2·18²/30 + 2·9²/9) = 39.6h².
    for origin in [
        [0.0, 0.0, 0.0],
        [1_048_576.0, -1_048_576.0, 1_048_576.0],
        [-16_777_216.0, 8_388_608.0, 16_777_216.0],
    ] {
        let ctrl = Grid::from_fn([4, 4], |i, j| {
            let interior = (1..=2).contains(&i) && (1..=2).contains(&j);
            [
                origin[0] + 10.0 * i as f64,
                origin[1] + 5.0 * j as f64,
                origin[2] + if interior { h } else { 0.0 },
            ]
        })
        .unwrap();
        let out = fair_net([3, 3], [&knots, &knots], &ctrl, &opts).unwrap();
        eprintln!("{origin:?}: {:?}", out.report);
        assert!(
            (out.report.energy_before - 39.6 * h * h).abs() < 1e-8,
            "input energy"
        );
        assert!(
            out.report.energy_after < 1e-8,
            "full step should flatten the patch"
        );
        assert!((out.report.movement - h).abs() < 1e-8);
        assert!(out.report.steps >= 1);
        for (at, (old, new)) in ctrl.cells().iter().zip(out.ctrl.cells()).enumerate() {
            if (1..=2).contains(&(at / 4)) && (1..=2).contains(&(at % 4)) {
                assert!((new[0] - old[0]).abs() < 1e-8);
                assert!((new[1] - old[1]).abs() < 1e-8);
                assert!((new[2] - origin[2]).abs() < 1e-8);
            } else {
                assert_eq!(old, new);
            }
        }
    }
}
