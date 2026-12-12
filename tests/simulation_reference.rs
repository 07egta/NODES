use nodes::{
    compute::{AcceleratorFailure, Backend, ComputeError, ComputeMode, Vector, VectorAccelerator},
    compute_wgpu::WgpuVectorAccelerator,
    engine::Evaluator,
    model::{Graph, NodeKind, Value},
    physics::simulation::{self as sim, Boundary, Grid, particles as p},
};
use std::cell::Cell;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

fn close(a: f64, b: f64, tolerance: f64) {
    assert!((a - b).abs() <= tolerance, "{a} != {b}");
}

#[test]
fn automata_2d_blinker_and_3d_exact_neighbor_count() {
    let grid = Grid::new([5, 5, 1]).unwrap();
    let mut initial = vec![0; grid.len()];
    for j in [11, 12, 13] {
        initial[j] = 1;
    }
    let after = sim::automaton(
        grid,
        &initial,
        1 << 3,
        (1 << 2) | (1 << 3),
        Boundary::FixedZero,
        1,
        &|| false,
    )
    .unwrap();
    let mut expected = vec![0; grid.len()];
    for j in [7, 12, 17] {
        expected[j] = 1;
    }
    assert_eq!(after, expected);
    assert_eq!(
        sim::automaton(grid, &after, 8, 12, Boundary::FixedZero, 1, &|| false).unwrap(),
        initial
    );

    let grid = Grid::new([3, 3, 3]).unwrap();
    let mut cells = vec![0; grid.len()];
    cells[0] = 1;
    let out = sim::automaton(grid, &cells, 2, 0, Boundary::Periodic, 1, &|| false).unwrap();
    assert_eq!(out.iter().map(|&x| usize::from(x)).sum::<usize>(), 26);
    assert_eq!(out[0], 0);
    let out = sim::automaton(grid, &cells, 2, 0, Boundary::FixedZero, 1, &|| false).unwrap();
    assert_eq!(out.iter().map(|&x| usize::from(x)).sum::<usize>(), 7);
}

#[test]
fn seeded_cells_and_inner_loop_cancellation() {
    let grid = Grid::new([24, 24, 24]).unwrap();
    let a = sim::seeded_cells(grid, 0.2, 0, &|| false).unwrap();
    assert_eq!(a, sim::seeded_cells(grid, 0.2, 0, &|| false).unwrap());
    assert_ne!(a, sim::seeded_cells(grid, 0.2, 1, &|| false).unwrap());
    let calls = Cell::new(0);
    let cancel = || {
        calls.set(calls.get() + 1);
        calls.get() > 3
    };
    assert!(sim::automaton(grid, &a, 32, 48, Boundary::Periodic, 1, &cancel).is_err());
    assert!(sim::automaton(grid, &a, 32, 48, Boundary::Periodic, 10_000, &|| false).is_err());
    assert!(Grid::new([128; 3]).is_err());
    assert!(Grid::new([0, 1, 1]).is_err());
    assert!(sim::seeded_cells(grid, f64::NAN, 1, &|| false).is_err());
}

#[test]
fn reaction_uniform_equilibrium_and_diffusion_mass() {
    let grid = Grid::new([7, 7, 1]).unwrap();
    let a = vec![1.; grid.len()];
    let b = vec![0.; grid.len()];
    let cfg = sim::GrayScott {
        diffusion_a: 0.2,
        diffusion_b: 0.1,
        feed: 0.035,
        kill: 0.06,
        dt: 0.1,
        steps: 100,
        boundary: Boundary::Periodic,
    };
    assert_eq!(
        sim::gray_scott(grid, &a, &b, cfg, &|| false).unwrap(),
        (a, b)
    );
    let mut initial = vec![0.; grid.len()];
    initial[24] = 1.;
    let zeros = vec![0.; grid.len()];
    let diffusion = sim::GrayScott {
        feed: 0.,
        kill: 0.,
        steps: 1,
        ..cfg
    };
    let (after, _) = sim::gray_scott(grid, &initial, &zeros, diffusion, &|| false).unwrap();
    close(after[24], 0.92, 1e-14);
    for j in [17, 23, 25, 31] {
        close(after[j], 0.02, 1e-14);
    }
    for boundary in [Boundary::Periodic, Boundary::Reflect] {
        let (a, _) = sim::gray_scott(
            grid,
            &initial,
            &zeros,
            sim::GrayScott {
                steps: 100,
                boundary,
                ..diffusion
            },
            &|| false,
        )
        .unwrap();
        close(a.iter().sum(), 1., 1e-12);
        assert!(a.iter().all(|&x| x >= 0.));
    }
    let mut edge = vec![0.; grid.len()];
    edge[0] = 1.;
    let (a, _) = sim::gray_scott(
        grid,
        &edge,
        &zeros,
        sim::GrayScott {
            boundary: Boundary::FixedZero,
            ..diffusion
        },
        &|| false,
    )
    .unwrap();
    close(a.iter().sum(), 0.96, 1e-14);
    assert!(
        sim::gray_scott(
            grid,
            &initial,
            &zeros,
            sim::GrayScott {
                diffusion_a: 1.,
                dt: 1.,
                ..cfg
            },
            &|| false
        )
        .is_err()
    );
}

#[test]
fn physarum_deposit_mass_and_replay() {
    let grid = Grid::new([16, 16, 1]).unwrap();
    let zero = vec![0.; grid.len()];
    let cfg = sim::Physarum {
        agents: 32,
        steps: 20,
        seed: 0,
        diffusion: 0.2,
        evaporation: 0.,
        deposit: 0.5,
        boundary: Boundary::Periodic,
    };
    let a = sim::physarum(grid, &zero, cfg, &|| false).unwrap();
    close(a.iter().sum(), 320., 1e-10);
    assert_eq!(a, sim::physarum(grid, &zero, cfg, &|| false).unwrap());
    let b = sim::physarum(
        grid,
        &zero,
        sim::Physarum {
            evaporation: 0.25,
            ..cfg
        },
        &|| false,
    )
    .unwrap();
    close(b.iter().sum(), 16. * (1. - 0.75_f64.powi(20)) / 0.25, 1e-10);
    assert!(
        sim::physarum(
            grid,
            &zero,
            sim::Physarum {
                diffusion: 0.26,
                ..cfg
            },
            &|| false
        )
        .is_err()
    );
    assert!(sim::physarum(grid, &zero, cfg, &|| true).is_err());
}

#[test]
fn growth_history_no_overlap_and_no_nutrient_no_birth() {
    let grid = Grid::new([16, 16, 1]).unwrap();
    let mut cells = vec![0; grid.len()];
    cells[136] = 1;
    let cfg = sim::Growth {
        steps: 100,
        seed: 0,
        probability: 1.,
        max_population: 80,
        boundary: Boundary::FixedZero,
    };
    let nutrients = vec![1.; grid.len()];
    let a = sim::cell_growth(grid, &cells, &nutrients, cfg, &|| false).unwrap();
    assert_eq!(
        a,
        sim::cell_growth(grid, &cells, &nutrients, cfg, &|| false).unwrap()
    );
    assert_eq!(a.births.len(), 79);
    let mut born = vec![None; grid.len()];
    born[136] = Some(0);
    for birth in &a.births {
        assert!(born[birth.parent].unwrap() < birth.step);
        assert!(born[birth.child].is_none());
        born[birth.child] = Some(birth.step);
        let a = grid.coordinates(birth.parent);
        let b = grid.coordinates(birth.child);
        assert!(a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 1));
    }
    let zero = vec![0.; grid.len()];
    assert_eq!(
        sim::cell_growth(grid, &cells, &zero, cfg, &|| false)
            .unwrap()
            .cells,
        cells
    );
}

#[test]
fn ballistic_and_uniform_magnetic_analytic_oracles() {
    let start = p::Particle {
        position: [0.; 3],
        velocity: [1., 0., 0.],
    };
    let path = p::ballistic(start, [0., 0., -9.81], 0.01, 100, &|| false).unwrap();
    assert_eq!(path.len(), 101);
    close(path[100][0], 1., 1e-12);
    close(path[100][2], -4.905, 1e-12);
    let circle = p::magnetic_trajectory(
        start,
        [0., 0., 2.],
        1.,
        std::f64::consts::PI / 4.,
        4,
        &|| false,
    )
    .unwrap();
    close(circle[1][0], 0.5, 1e-12);
    close(circle[1][1], -0.5, 1e-12);
    close(circle[2][1], -1., 1e-12);
    close(circle[4][0], 0., 1e-12);
    close(circle[4][1], 0., 1e-12);
    let reverse = p::magnetic_trajectory(
        start,
        [0., 0., 2.],
        -1.,
        std::f64::consts::PI / 4.,
        1,
        &|| false,
    )
    .unwrap();
    close(reverse[1][1], 0.5, 1e-12);
    let straight = p::magnetic_trajectory(start, [0., 0., 1e-20], 1., 0.1, 100, &|| false).unwrap();
    close(straight[100][0], 10., 1e-12);
    assert!(p::ballistic(start, [0.; 3], 0., 2, &|| false).is_err());
}

#[test]
fn flock_periodic_neighbors_and_speed_bound() {
    let initial = [
        p::Particle {
            position: [0.1, 5., 5.],
            velocity: [0.; 3],
        },
        p::Particle {
            position: [9.9, 5., 5.],
            velocity: [0.; 3],
        },
    ];
    let cfg = p::Flock {
        side: 10.,
        radius: 5.,
        alignment: 0.,
        cohesion: 1.,
        separation: 0.,
        max_speed: 1.,
        dt: 0.1,
        steps: 1,
    };
    let a = p::flock(&initial, cfg, &|| false).unwrap();
    close(a[0].velocity[0], -0.02, 1e-12);
    close(a[1].velocity[0], 0.02, 1e-12);
    assert_eq!(a, p::flock(&initial, cfg, &|| false).unwrap());
    let a = p::flock(&initial, p::Flock { steps: 100, ..cfg }, &|| false).unwrap();
    assert!(
        a.iter()
            .all(|p| p.position.iter().all(|x| (0. ..10.).contains(x))
                && p.velocity.iter().map(|x| x * x).sum::<f64>() <= 1.0000000001)
    );
    assert!(
        p::flock(
            &initial,
            p::Flock {
                dt: 1.,
                max_speed: 100.,
                ..cfg
            },
            &|| false
        )
        .is_err()
    );
}

fn fluid_config() -> p::Sph {
    p::Sph {
        side: 10.,
        smoothing: 2.,
        particle_mass: 1.,
        rest_density: 0.1,
        sound_speed: 2.,
        viscosity: 0.,
        gravity: [0.; 2],
        dt: 0.001,
        steps: 100,
        boundary: p::BoxMode::Periodic,
    }
}

#[test]
fn sph_density_pair_pressure_momentum_and_stability() {
    let initial = [
        p::Particle {
            position: [4.5, 5., 0.],
            velocity: [0.; 3],
        },
        p::Particle {
            position: [5.5, 5., 0.],
            velocity: [0.; 3],
        },
    ];
    let cfg = fluid_config();
    let first = p::sph(&initial, p::Sph { steps: 0, ..cfg }, &|| false).unwrap();
    let expected = (1. + 0.75_f64.powi(3)) / std::f64::consts::PI;
    close(first.density[0], expected, 1e-14);
    close(first.density[1], expected, 1e-14);
    close(first.pressure[0], 4. * (expected - 0.1), 1e-14);
    let out = p::sph(&initial, cfg, &|| false).unwrap();
    close(
        out.particles[0].velocity[0] + out.particles[1].velocity[0],
        0.,
        1e-12,
    );
    assert!(out.particles[0].position[0] < initial[0].position[0]);
    assert!(out.particles[1].position[0] > initial[1].position[0]);
    assert!(out.density.iter().all(|x| x.is_finite() && *x > 0.));
    assert_eq!(
        out.particles,
        p::sph(&initial, cfg, &|| false).unwrap().particles
    );
    assert!(p::sph(&initial, p::Sph { dt: 1., ..cfg }, &|| false).is_err());
    assert!(p::sph(&initial, cfg, &|| true).is_err());
}

#[test]
fn sph_isolated_particle_viscosity_and_reflecting_wall() {
    let single = [p::Particle {
        position: [0.01, 5., 0.],
        velocity: [-1., 0., 0.],
    }];
    let cfg = p::Sph {
        boundary: p::BoxMode::Reflect,
        steps: 20,
        ..fluid_config()
    };
    let result = p::sph(&single, cfg, &|| false).unwrap();
    close(result.particles[0].position[0], 0.01, 1e-12);
    close(result.particles[0].velocity[0], 1., 1e-12);

    let pair = [
        p::Particle {
            position: [4.5, 5., 0.],
            velocity: [0., 0.2, 0.],
        },
        p::Particle {
            position: [5.5, 5., 0.],
            velocity: [0., -0.2, 0.],
        },
    ];
    let result = p::sph(
        &pair,
        p::Sph {
            rest_density: 1.,
            viscosity: 0.5,
            ..cfg
        },
        &|| false,
    )
    .unwrap();
    assert!(result.particles[0].velocity[1].abs() < 0.2);
    close(
        result.particles[0].velocity[1] + result.particles[1].velocity[1],
        0.,
        1e-12,
    );
}

struct Broken;
impl VectorAccelerator for Broken {
    fn add(
        &mut self,
        _: &[Vector],
        _: &[Vector],
        _: &AtomicBool,
    ) -> Result<Vec<Vector>, AcceleratorFailure> {
        Err(AcceleratorFailure::DeviceLost)
    }
}

#[test]
fn preview_kick_preserves_cpu_reference_and_reports_fallback() {
    let cancel = AtomicBool::new(false);
    let v = [[1., 2., 3.], [0.; 3]];
    let a = [[2., -4., 6.], [4., 8., 12.]];
    let expected = vec![[1.5, 1., 4.5], [1., 2., 3.]];
    let cpu =
        sim::preview_velocity_kick(&v, &a, 0.25, ComputeMode::CpuOnly, None, &cancel).unwrap();
    assert_eq!(cpu.values, expected);
    assert_eq!(cpu.backend, Backend::CpuForced);
    let actual = sim::preview_velocity_kick(
        &v,
        &a,
        0.25,
        ComputeMode::PreferAccelerator,
        Some(&mut Broken),
        &cancel,
    )
    .unwrap();
    assert_eq!(actual.values, expected);
    assert_eq!(
        actual.backend,
        Backend::CpuFallback(AcceleratorFailure::DeviceLost)
    );
    assert_eq!(
        sim::preview_velocity_kick(&v, &a, f32::NAN, ComputeMode::CpuOnly, None, &cancel)
            .unwrap_err(),
        ComputeError::NonFiniteInput
    );
    assert_eq!(
        sim::preview_velocity_kick(
            &v,
            &a,
            0.25,
            ComputeMode::CpuOnly,
            None,
            &AtomicBool::new(true)
        )
        .unwrap_err(),
        ComputeError::Cancelled
    );
}

#[test]
fn native_nodes_register_evaluate_and_serialize() {
    for kind in [
        NodeKind::SimGrayScottField,
        NodeKind::SimLife3d,
        NodeKind::SimPhysarumPoints,
        NodeKind::SimPhysarumField,
        NodeKind::SimCellDivision,
        NodeKind::SimMyceliumNetwork,
        NodeKind::SimBallistic,
        NodeKind::SimMagneticTrajectory,
        NodeKind::SimFlock,
        NodeKind::SimSphParticles,
        NodeKind::SimSphDensity,
        NodeKind::SimSphPressure,
        NodeKind::SimSphVelocity,
    ] {
        assert!(NodeKind::all().contains(&kind));
        let mut graph = Graph::default();
        let id = graph.add(kind, [0., 0.]).unwrap();
        graph
            .node_mut(id)
            .unwrap()
            .params
            .insert("steps".into(), 1.);
        let json = serde_json::to_string(&graph).unwrap();
        let loaded: Graph = serde_json::from_str(&json).unwrap();
        assert_eq!(graph, loaded);
        let evaluation = Evaluator::default().evaluate(&loaded, &|| false);
        let output = evaluation.outputs[&id]
            .as_ref()
            .unwrap_or_else(|err| panic!("{kind:?}: {err}"));
        assert!(output.branches.values().flatten().all(|value| match value {
            Value::Point(p) => p.iter().all(|x| x.is_finite()),
            Value::Number(x) => x.is_finite(),
            Value::Curve(c) => c.points.len() == 2,
            _ => false,
        }));
        if kind == NodeKind::SimGrayScottField {
            assert_eq!(output.item_count(), 24 * 24);
        }
    }
}

/// No timing thresholds in CI. Run explicitly on an idle release-mode machine.
#[test]
#[ignore = "manual CPU timing; use --release -- --ignored --nocapture"]
fn benchmark_cpu_simulation_scales() {
    for side in [16, 32, 64] {
        let grid = Grid::new([side, side, 1]).unwrap();
        let cells = sim::seeded_cells(grid, 0.2, 42, &|| false).unwrap();
        let mut times = Vec::new();
        for _ in 0..5 {
            let start = Instant::now();
            let out =
                sim::automaton(grid, &cells, 8, 12, Boundary::Periodic, 100, &|| false).unwrap();
            std::hint::black_box(out);
            times.push(start.elapsed());
        }
        times.sort_unstable();
        println!(
            "CA side={side} steps=100 median={:?} two-grid-bytes={}",
            times[2],
            2 * grid.len()
        );
    }
}

/// Explicit opt-in physical adapter test. CPU verification is included in GPU wall time.
#[test]
#[ignore = "requires real supported wgpu adapter; run on Intel Arc and another GPU"]
fn benchmark_existing_gpu_velocity_kick() {
    let cancel = AtomicBool::new(false);
    let mut accelerator = WgpuVectorAccelerator::default();
    for count in [256, 4096, 65_536] {
        let v = vec![[1., 2., 3.]; count];
        let a = vec![[2., -4., 6.]; count];
        let mut cpu_times = Vec::new();
        let mut gpu_times = Vec::new();
        for _ in 0..5 {
            let start = Instant::now();
            let cpu = sim::preview_velocity_kick(&v, &a, 0.25, ComputeMode::CpuOnly, None, &cancel)
                .unwrap();
            cpu_times.push(start.elapsed());
            let start = Instant::now();
            let gpu = sim::preview_velocity_kick(
                &v,
                &a,
                0.25,
                ComputeMode::PreferAccelerator,
                Some(&mut accelerator),
                &cancel,
            )
            .unwrap();
            gpu_times.push(start.elapsed());
            assert_eq!(
                gpu.backend,
                Backend::AcceleratorVerified,
                "{:?}",
                accelerator.adapter_info()
            );
            assert_eq!(cpu.values, gpu.values);
        }
        cpu_times.sort_unstable();
        gpu_times.sort_unstable();
        println!(
            "count={count} adapter={:?} cpu={:?} gpu_with_validation={:?}",
            accelerator.adapter_info(),
            cpu_times[2],
            gpu_times[2]
        );
    }
}

#[test]
fn simulation_examples_load_and_produce_geometry() {
    for name in [
        "01-life3d.morph",
        "02-mycelium.morph",
        "03-mycelium3d.morph",
        "04-physarum3d.morph",
    ] {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("examples/simulation")
            .join(name);
        let project = nodes::persistence::load(&path).unwrap();
        let evaluation = Evaluator::default().evaluate(&project.graph, &|| false);
        let output = evaluation.outputs[&1].as_ref().unwrap();
        assert!(output.item_count() > 0, "{name}");
    }
}

#[test]
fn volumetric_physarum_six_neighbor_diffusion_and_replay() {
    let grid = Grid::new([3; 3]).unwrap();
    let mut initial = vec![0.; grid.len()];
    initial[13] = 1.;
    let cfg = sim::Physarum {
        agents: 8,
        steps: 1,
        seed: 7,
        diffusion: 0.1,
        evaporation: 0.,
        deposit: 0.,
        boundary: Boundary::FixedZero,
    };
    let out = sim::physarum(grid, &initial, cfg, &|| false).unwrap();
    for (j, &v) in out.iter().enumerate() {
        let expected = if j == 13 {
            0.4
        } else if [4, 10, 12, 14, 16, 22].contains(&j) {
            0.1
        } else {
            0.
        };
        close(v, expected, 1e-14);
    }
    let mut corner = vec![0.; grid.len()];
    corner[0] = 1.;
    let absorbed = sim::physarum(grid, &corner, cfg, &|| false).unwrap();
    close(absorbed.iter().sum(), 0.7, 1e-14);
    for boundary in [Boundary::Periodic, Boundary::Reflect] {
        let conserved =
            sim::physarum(grid, &corner, sim::Physarum { boundary, ..cfg }, &|| false).unwrap();
        close(conserved.iter().sum(), 1., 1e-14);
        let seeded = sim::Physarum {
            steps: 12,
            deposit: 0.5,
            evaporation: 0.25,
            boundary,
            ..cfg
        };
        let zero = vec![0.; grid.len()];
        let a = sim::physarum(grid, &zero, seeded, &|| false).unwrap();
        close(a.iter().sum(), 4. * (1. - 0.75_f64.powi(12)) / 0.25, 1e-12);
        assert_eq!(a, sim::physarum(grid, &zero, seeded, &|| false).unwrap());
    }
    assert!(
        sim::physarum(
            grid,
            &initial,
            sim::Physarum {
                diffusion: 0.2,
                ..cfg
            },
            &|| false,
        )
        .is_err()
    );
    assert!(sim::physarum(grid, &initial, cfg, &|| true).is_err());
}

#[test]
fn volumetric_growth_population_and_birth_adjacency() {
    let grid = Grid::new([5; 3]).unwrap();
    let center = 62;
    let mut initial = vec![0; grid.len()];
    initial[center] = 1;
    let cfg = sim::Growth {
        steps: 100,
        seed: 7,
        probability: 1.,
        max_population: 80,
        boundary: Boundary::FixedZero,
    };
    let nutrients = vec![1.; grid.len()];
    let grown = sim::cell_growth(grid, &initial, &nutrients, cfg, &|| false).unwrap();
    assert_eq!(grown.births.len(), 79);
    assert_eq!(grown.cells.iter().filter(|&&v| v != 0).count(), 80);
    assert_eq!(
        grown,
        sim::cell_growth(grid, &initial, &nutrients, cfg, &|| false).unwrap()
    );
    let mut born = vec![None; grid.len()];
    born[center] = Some(0);
    let mut z_edge = false;
    for birth in &grown.births {
        assert!(born[birth.parent].unwrap() < birth.step);
        assert!(born[birth.child].is_none());
        born[birth.child] = Some(birth.step);
        let a = grid.coordinates(birth.parent);
        let b = grid.coordinates(birth.child);
        assert_ne!(a, b);
        assert!(a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 1));
        z_edge |= a[2] != b[2];
    }
    assert!(z_edge);
    assert!(sim::cell_growth(grid, &initial, &nutrients, cfg, &|| true).is_err());
}

#[test]
fn depth_parameters_preserve_2d_defaults_and_produce_3d_geometry() {
    for kind in [
        NodeKind::SimPhysarumPoints,
        NodeKind::SimPhysarumField,
        NodeKind::SimCellDivision,
        NodeKind::SimMyceliumNetwork,
    ] {
        let mut graph = Graph::default();
        let id = graph.add(kind, [0., 0.]).unwrap();
        let params = &mut graph.node_mut(id).unwrap().params;
        params.insert("side".into(), 8.);
        params.insert("steps".into(), 20.);
        params.remove("depth");
        let old = Evaluator::default().evaluate(&graph, &|| false);
        graph
            .node_mut(id)
            .unwrap()
            .params
            .insert("depth".into(), 1.);
        let explicit = Evaluator::default().evaluate(&graph, &|| false);
        let old_tree = old.outputs[&id].as_ref().unwrap();
        let explicit_tree = explicit.outputs[&id].as_ref().unwrap();
        assert_eq!(old_tree.branches, explicit_tree.branches);
        graph
            .node_mut(id)
            .unwrap()
            .params
            .insert("depth".into(), 4.);
        let volumetric = Evaluator::default().evaluate(&graph, &|| false);
        let tree = volumetric.outputs[&id].as_ref().unwrap();
        if kind == NodeKind::SimPhysarumField {
            assert_eq!(tree.item_count(), 8 * 8 * 4);
        } else {
            assert!(tree.item_count() > 0);
            assert!(tree.branches.values().flatten().any(|value| match value {
                Value::Point(p) => p[2] > 0.,
                Value::Curve(c) => c.points.iter().any(|p| p[2] > 0.),
                _ => false,
            }));
        }
    }
}

/// Independent all-pairs density reference; no spatial buckets.
fn direct_sph_density(particles: &[p::Particle], cfg: p::Sph) -> Vec<f64> {
    let normalization = 4. / (std::f64::consts::PI * cfg.smoothing.powi(2));
    particles
        .iter()
        .map(|a| {
            particles
                .iter()
                .map(|b| {
                    let mut dx = a.position[0] - b.position[0];
                    let mut dy = a.position[1] - b.position[1];
                    if cfg.boundary == p::BoxMode::Periodic {
                        dx -= cfg.side * (dx / cfg.side).round();
                        dy -= cfg.side * (dy / cfg.side).round();
                    }
                    let q = dx.hypot(dy) / cfg.smoothing;
                    cfg.particle_mass * normalization * (1. - q * q).max(0.).powi(3)
                })
                .sum()
        })
        .collect()
}

#[test]
fn sph_sparse_buckets_match_direct_density_across_boundaries() {
    for side in [4., 8., 32.] {
        let mut initial: Vec<_> = [
            [0.05, 1.5, 0.],
            [side - 0.05, 1.5, 0.],
            [0.1, side - 0.1, 0.],
            [side - 0.1, 0.1, 0.],
            [side / 2., side / 2., 0.],
            [side / 2. + 0.7, side / 2., 0.],
            [side / 2. + 0.7, side / 2., 0.],
        ]
        .into_iter()
        .map(|position| p::Particle {
            position,
            velocity: [0.; 3],
        })
        .collect();
        for i in 0..20 {
            initial.push(p::Particle {
                position: [
                    side * (f64::from(i % 5) + 0.25) / 5.,
                    side * (f64::from(i / 5) + 0.75) / 4.,
                    0.,
                ],
                velocity: [0.; 3],
            });
        }
        for boundary in [p::BoxMode::Periodic, p::BoxMode::Reflect] {
            let cfg = p::Sph {
                side,
                smoothing: 1.5,
                rest_density: 0.5,
                boundary,
                steps: 0,
                ..fluid_config()
            };
            let before = p::sph(&initial, cfg, &|| false).unwrap();
            let expected = direct_sph_density(&before.particles, cfg);
            for (&actual, expected) in before.density.iter().zip(expected) {
                close(actual, expected, 1e-11);
            }
            let after = p::sph(&initial, p::Sph { steps: 5, ..cfg }, &|| false).unwrap();
            let expected = direct_sph_density(&after.particles, cfg);
            for (&actual, expected) in after.density.iter().zip(expected) {
                close(actual, expected, 1e-11);
            }
            // No gravity. No wall is reached at this tiny step size.
            for axis in 0..2 {
                close(
                    after.particles.iter().map(|p| p.velocity[axis]).sum(),
                    0.,
                    1e-11,
                );
            }
        }
    }
}

#[test]
#[ignore = "manual CPU SPH timing; use --release -- --ignored --nocapture"]
fn benchmark_sph_neighbor_scales() {
    for n in [4, 8, 16, 32] {
        let initial: Vec<_> = (0..n * n)
            .map(|i| p::Particle {
                position: [2. + f64::from(i % n), 2. + f64::from(i / n), 0.],
                velocity: [0.; 3],
            })
            .collect();
        let cfg = p::Sph {
            side: f64::from(n) + 4.,
            smoothing: 1.5,
            rest_density: 0.5,
            steps: 4,
            ..fluid_config()
        };
        let mut times = Vec::new();
        for _ in 0..5 {
            let start = Instant::now();
            std::hint::black_box(p::sph(&initial, cfg, &|| false).unwrap());
            times.push(start.elapsed());
        }
        times.sort_unstable();
        println!(
            "SPH particles={} steps={} median={:?}",
            initial.len(),
            cfg.steps,
            times[2]
        );
    }
}

#[test]
fn xpbd_compliant_spring_converges_to_analytic_oscillator() {
    use nodes::xpbd::{Distance, Settings, State, step};

    let spring = Distance {
        a: 0,
        b: 1,
        rest: 1.,
        compliance: 0.25,
    };
    let weights = [0., 1.];
    let mut previous_error = f64::INFINITY;
    for steps in [50, 100, 200] {
        let dt = 1. / f64::from(steps);
        let mut state = State {
            positions: vec![[0.; 3], [1.25, 0., 0.]],
            velocities: vec![[0.; 3]; 2],
            frame: 0,
        };
        let cfg = Settings {
            dt,
            iterations: 4,
            gravity: [0.; 3],
            damping: 0.,
            floor: None,
            friction: 0.,
        };
        let initial = sim::xpbd_monitor::distance_diagnostics(
            &state,
            &weights,
            &[spring],
            cfg.gravity,
            &|| false,
        )
        .unwrap();
        close(initial.elastic_energy, 0.125, 1e-14);
        for _ in 0..steps {
            step(&mut state, &weights, &[spring], cfg, &|| false).unwrap();
        }
        // Implicit Euler for a scalar spring with omega=2. Its discrete
        // closed form has an amplitude decay and phase lag, unlike exact
        // undamped oscillation; refining dt must reduce the error.
        let theta = f64::from(steps) * (2. * dt).atan();
        let amplitude_ratio = (1. + (2. * dt).powi(2)).sqrt().powi(-steps);
        close(
            state.positions[1][0],
            1. + 0.25 * amplitude_ratio * theta.cos(),
            1e-10,
        );
        close(
            state.velocities[1][0],
            -0.5 * amplitude_ratio * theta.sin(),
            1e-10,
        );
        let analytic_position = 1. + 0.25 * 2_f64.cos();
        let error = (state.positions[1][0] - analytic_position).abs();
        assert!(error < previous_error);
        previous_error = error;
        let end = sim::xpbd_monitor::distance_diagnostics(
            &state,
            &weights,
            &[spring],
            cfg.gravity,
            &|| false,
        )
        .unwrap();
        close(
            end.kinetic_energy + end.elastic_energy,
            0.125 * amplitude_ratio.powi(2),
            1e-10,
        );
        close(end.max_abs_error, end.rms_error, 1e-14);
    }
}

#[test]
fn xpbd_hard_constraint_long_run_and_midframe_cancel() {
    use nodes::xpbd::{Distance, Settings, State, step};

    let mut state = State {
        positions: vec![[0., 0., 2.], [0., 0., 1.]],
        velocities: vec![[0.; 3]; 2],
        frame: 0,
    };
    let constraint = Distance {
        a: 0,
        b: 1,
        rest: 1.,
        compliance: 0.,
    };
    let cfg = Settings {
        dt: 0.01,
        iterations: 4,
        gravity: [0., 0., -9.81],
        damping: 0.,
        floor: None,
        friction: 0.,
    };
    let weights = [0., 1.];
    for _ in 0..1000 {
        step(&mut state, &weights, &[constraint], cfg, &|| false).unwrap();
    }
    let diag = sim::xpbd_monitor::distance_diagnostics(
        &state,
        &weights,
        &[constraint],
        cfg.gravity,
        &|| false,
    )
    .unwrap();
    close(diag.max_abs_error, 0., 1e-12);
    close(diag.kinetic_energy, 0., 1e-12);
    close(diag.gravitational_potential, 9.81, 1e-12);
    assert_eq!(state.frame, 1000);
    let before = state.clone();
    let calls = Cell::new(0);
    assert!(
        step(&mut state, &weights, &[constraint], cfg, &|| {
            calls.set(calls.get() + 1);
            calls.get() > 2
        })
        .is_err()
    );
    assert_eq!(state, before);
    assert!(
        sim::xpbd_monitor::distance_diagnostics(
            &state,
            &weights,
            &[constraint],
            cfg.gravity,
            &|| true,
        )
        .is_err()
    );
    let bad = Distance {
        compliance: f64::NAN,
        ..constraint
    };
    assert!(
        sim::xpbd_monitor::distance_diagnostics(&state, &weights, &[bad], cfg.gravity, &|| false,)
            .is_err()
    );
}

#[test]
fn xpbd_free_fall_matches_discrete_and_continuous_reference() {
    use nodes::xpbd::{Settings, State, step};

    for steps in [50, 100, 200] {
        let dt = 1. / f64::from(steps);
        let cfg = Settings {
            dt,
            iterations: 1,
            gravity: [0., 0., -9.81],
            damping: 0.,
            floor: None,
            friction: 0.,
        };
        let mut state = State {
            positions: vec![[0., 0., 10.]],
            velocities: vec![[0.; 3]],
            frame: 0,
        };
        for _ in 0..steps {
            step(&mut state, &[1.], &[], cfg, &|| false).unwrap();
        }
        let exact = 10. - 0.5 * 9.81;
        close(state.velocities[0][2], -9.81, 1e-10);
        close(state.positions[0][2], exact - 0.5 * 9.81 * dt, 1e-10);
    }
}
