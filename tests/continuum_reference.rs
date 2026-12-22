use nodes::continuum::{
    Constraint, Error, Material, Mode, Options, Problem, Solution, displacement_error, solve,
};
use std::cell::Cell;

const E: f64 = 1000.0;
const NU: f64 = 0.3;
const H: f64 = 0.2;

fn material() -> Material {
    Material {
        young: E,
        poisson: NU,
        thickness: H,
    }
}

fn grid(nx: usize, ny: usize) -> (Vec<[f64; 2]>, Vec<[usize; 3]>) {
    let mut vertices = Vec::new();
    for j in 0..=ny {
        for i in 0..=nx {
            vertices.push([2.0 * i as f64 / nx as f64, j as f64 / ny as f64]);
        }
    }
    let mut triangles = Vec::new();
    for j in 0..ny {
        for i in 0..nx {
            let a = j * (nx + 1) + i;
            let b = a + 1;
            let d = a + nx + 1;
            let c = d + 1;
            triangles.extend([[a, b, c], [a, c, d]]);
        }
    }
    (vertices, triangles)
}

fn constraint(vertex: usize, axis: usize, displacement: f64) -> Constraint {
    Constraint {
        vertex,
        axis,
        displacement,
    }
}

fn near(actual: f64, expected: f64, tol: f64) {
    assert!(
        (actual - expected).abs() <= tol,
        "actual {actual:e}, expected {expected:e}, tol {tol:e}"
    );
}

fn tension_boundary(nx: usize, ny: usize) -> (Vec<[f64; 2]>, Vec<Constraint>) {
    let mut force = vec![[0.0; 2]; (nx + 1) * (ny + 1)];
    let mut constraints = vec![constraint(0, 1, 0.0)];
    for j in 0..=ny {
        constraints.push(constraint(j * (nx + 1), 0, 0.0));
        let weight = if j == 0 || j == ny { 0.5 } else { 1.0 };
        force[j * (nx + 1) + nx][0] = 10.0 * H * weight / ny as f64;
    }
    (force, constraints)
}

fn uniaxial(mode: Mode, reverse: bool) -> Solution {
    let (vertices, mut triangles) = grid(4, 3);
    if reverse {
        for t in &mut triangles {
            t.swap(1, 2);
        }
    }
    let (forces, constraints) = tension_boundary(4, 3);
    let problem = Problem {
        vertices: &vertices,
        triangles: &triangles,
        forces: &forces,
        constraints: &constraints,
        material: material(),
        mode,
    };
    let sol = solve(&problem, Options::default(), &|| false).unwrap();
    assert!(sol.residual <= sol.residual_target);
    assert!(sol.relative_residual.unwrap() < 1e-8);
    assert!(sol.iterations > 0);
    assert!(sol.minimum_quality > 0.5 && sol.minimum_quality <= 1.0);

    // Exact uniform uniaxial stress with traction-free horizontal edges.
    let ex = if mode == Mode::PlaneStress {
        10.0 / E
    } else {
        10.0 * (1.0 - NU * NU) / E
    };
    let ey = if mode == Mode::PlaneStress {
        -NU * ex
    } else {
        -NU * ex / (1.0 - NU)
    };
    let exact: Vec<_> = vertices.iter().map(|p| [ex * p[0], ey * p[1]]).collect();
    let error = displacement_error(&sol, &exact).unwrap();
    assert!(error.maximum < 1e-9);
    assert!(error.rms < 1e-9);
    assert!(error.relative_l2.unwrap() < 1e-7);
    for (eps, sigma) in sol.strain.iter().zip(&sol.stress) {
        for (&a, b) in eps.iter().zip([ex, ey, 0.0]) {
            near(a, b, 1e-8);
        }
        for (&a, b) in sigma.iter().zip([10.0, 0.0, 0.0]) {
            near(a, b, 1e-5);
        }
    }
    near(sol.reaction.iter().map(|r| r[0]).sum(), -2.0, 1e-7);
    near(sol.reaction.iter().map(|r| r[1]).sum(), 0.0, 1e-7);
    // Area 2 m², thickness H; U = 1/2 sigma_x epsilon_x volume.
    near(sol.strain_energy, 0.5 * 10.0 * ex * 2.0 * H, 1e-8);
    sol
}

#[test]
fn plane_stress_traction_patch_and_reactions() {
    uniaxial(Mode::PlaneStress, false);
}

#[test]
fn plane_strain_traction_patch_and_reactions() {
    uniaxial(Mode::PlaneStrain, false);
}

#[test]
fn winding_does_not_change_physical_result() {
    let forward = uniaxial(Mode::PlaneStress, false);
    let reversed = uniaxial(Mode::PlaneStress, true);
    for (a, b) in forward.displacement.iter().zip(reversed.displacement) {
        near(a[0], b[0], 1e-10);
        near(a[1], b[1], 1e-10);
    }
}

fn bending_error(n: usize) -> f64 {
    let (mut vertices, triangles) = grid(2 * n, n);
    for p in &mut vertices {
        p[1] -= 0.5;
    }
    let curvature = 0.001;
    let mut constraints = Vec::new();
    for (i, &[x, y]) in vertices.iter().enumerate() {
        if x == 0.0 || x == 2.0 || y == -0.5 || y == 0.5 {
            constraints.push(constraint(i, 0, -curvature * x * y));
            constraints.push(constraint(i, 1, curvature * (x * x + NU * y * y) / 2.0));
        }
    }
    let force = vec![[0.0; 2]; vertices.len()];
    let problem = Problem {
        vertices: &vertices,
        triangles: &triangles,
        forces: &force,
        constraints: &constraints,
        material: material(),
        mode: Mode::PlaneStress,
    };
    let sol = solve(&problem, Options::default(), &|| false).unwrap();
    assert!(sol.residual <= sol.residual_target);
    // Exact pure bending: sigma_x = -E*k*y, sigma_y = tau_xy = 0.
    // A three-point triangle quadrature integrates the quadratic squared
    // stress error exactly for the piecewise constant CST result.
    let area = 0.5 * (1.0 / n as f64).powi(2);
    let mut sum = 0.0;
    for (ids, sigma) in triangles.iter().zip(sol.stress) {
        let ys = ids.map(|i| vertices[i][1]);
        for y in ys {
            let sample = (ys.iter().sum::<f64>() + 3.0 * y) / 6.0;
            let error = sigma[0] + E * curvature * sample;
            sum += area / 3.0 * (error * error + sigma[1].powi(2) + 2.0 * sigma[2].powi(2));
        }
    }
    sum.sqrt()
}

#[test]
fn pure_bending_stress_error_decreases_under_refinement() {
    let coarse = bending_error(2);
    let medium = bending_error(4);
    let fine = bending_error(8);
    assert!(coarse > 0.0);
    assert!(medium < 0.6 * coarse);
    assert!(fine < 0.6 * medium);
    // Independent assembled sparse direct solve (documented oracle).
    near(coarse, 0.389_367_554_556_306_7, 1e-6);
    near(medium, 0.194_683_777_278_153_42, 1e-6);
    near(fine, 0.097_341_888_639_076_74, 1e-6);
}

#[test]
fn all_prescribed_affine_motion_and_zero_reference() {
    let vertices = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
    let triangles = [[0, 1, 2]];
    let force = [[0.0; 2]; 3];
    let constraints: Vec<_> = (0..3)
        .flat_map(|i| [constraint(i, 0, 0.001), constraint(i, 1, -0.002)])
        .collect();
    let problem = Problem {
        vertices: &vertices,
        triangles: &triangles,
        forces: &force,
        constraints: &constraints,
        material: material(),
        mode: Mode::PlaneStress,
    };
    let sol = solve(&problem, Options::default(), &|| false).unwrap();
    assert_eq!(sol.iterations, 0);
    assert_eq!(sol.residual, 0.0);
    assert_eq!(sol.relative_residual, None);
    near(sol.strain_energy, 0.0, 1e-20);
    let error = displacement_error(&sol, &[[0.0; 2]; 3]).unwrap();
    assert_eq!(error.relative_l2, None);
    near(error.maximum, 0.001_f64.hypot(0.002), 1e-14);
    assert!(displacement_error(&sol, &[[0.0; 2]; 2]).is_err());
    assert!(displacement_error(&sol, &[[f64::NAN; 2]; 3]).is_err());
}

#[test]
fn singular_even_without_load_and_unsupported_modes() {
    let vertices = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
    let triangles = [[0, 1, 2]];
    let force = [[0.0; 2]; 3];
    let constraints = [constraint(0, 0, 0.0), constraint(0, 1, 0.0)];
    let mut problem = Problem {
        vertices: &vertices,
        triangles: &triangles,
        forces: &force,
        constraints: &constraints,
        material: material(),
        mode: Mode::PlaneStress,
    };
    assert_eq!(
        solve(&problem, Options::default(), &|| false).unwrap_err(),
        Error::Unrestrained
    );
    for mode in [
        Mode::ThreeDimensional,
        Mode::Nonlinear,
        Mode::Fluid,
        Mode::Magnetic,
    ] {
        problem.mode = mode;
        assert_eq!(
            solve(&problem, Options::default(), &|| false).unwrap_err(),
            Error::Unsupported(mode)
        );
    }
}

#[test]
fn malformed_material_constraint_and_mesh_are_rejected() {
    let vertices = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
    let triangles = [[0, 1, 2]];
    let force = [[0.0; 2]; 3];
    let constraints = [
        constraint(0, 0, 0.0),
        constraint(0, 1, 0.0),
        constraint(1, 1, 0.0),
    ];
    let mut problem = Problem {
        vertices: &vertices,
        triangles: &triangles,
        forces: &force,
        constraints: &constraints,
        material: material(),
        mode: Mode::PlaneStress,
    };
    for bad in [
        Material {
            young: 0.0,
            ..material()
        },
        Material {
            poisson: 0.5,
            ..material()
        },
        Material {
            thickness: f64::NAN,
            ..material()
        },
    ] {
        problem.material = bad;
        assert!(matches!(
            solve(&problem, Options::default(), &|| false),
            Err(Error::Invalid(_))
        ));
    }
    problem.material = material();
    let duplicate = [constraints[0], constraints[1], constraints[0]];
    problem.constraints = &duplicate;
    assert!(matches!(
        solve(&problem, Options::default(), &|| false),
        Err(Error::Invalid(_))
    ));
    problem.constraints = &constraints;
    let bad_force = [[f64::INFINITY, 0.0], [0.0; 2], [0.0; 2]];
    problem.forces = &bad_force;
    assert!(matches!(
        solve(&problem, Options::default(), &|| false),
        Err(Error::Invalid(_))
    ));
    problem.forces = &force;
    let bad_mesh = [[0, 1, 3]];
    problem.triangles = &bad_mesh;
    assert!(matches!(
        solve(&problem, Options::default(), &|| false),
        Err(Error::Invalid(_))
    ));
    problem.triangles = &triangles;
    let collinear = [[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]];
    problem.vertices = &collinear;
    assert!(matches!(
        solve(&problem, Options::default(), &|| false),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn disconnected_and_same_side_elements_are_rejected() {
    let vertices = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [0.3, 0.4], [-1.0, 0.0]];
    let force = [[0.0; 2]; 5];
    let constraints = [
        constraint(0, 0, 0.0),
        constraint(0, 1, 0.0),
        constraint(1, 1, 0.0),
    ];
    let point_contact = [[0, 1, 2], [0, 3, 4]];
    let mut problem = Problem {
        vertices: &vertices,
        triangles: &point_contact,
        forces: &force,
        constraints: &constraints,
        material: material(),
        mode: Mode::PlaneStress,
    };
    assert!(matches!(
        solve(&problem, Options::default(), &|| false),
        Err(Error::Invalid(_))
    ));
    let same_side = [[0, 1, 2], [0, 1, 3], [0, 3, 4]];
    problem.triangles = &same_side;
    assert_eq!(
        solve(&problem, Options::default(), &|| false).unwrap_err(),
        Error::Invalid("共有辺の同じ側にある重複要素")
    );
    let nonmanifold = [[0, 1, 2], [0, 1, 4], [0, 1, 3]];
    // The second face is collinear, so even before the nonmanifold check
    // this invalid mesh must not produce a numerical result.
    problem.triangles = &nonmanifold;
    assert!(matches!(
        solve(&problem, Options::default(), &|| false),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn cancellation_and_iteration_exhaustion_never_return_solution() {
    let (vertices, triangles) = grid(4, 3);
    let (forces, constraints) = tension_boundary(4, 3);
    let problem = Problem {
        vertices: &vertices,
        triangles: &triangles,
        forces: &forces,
        constraints: &constraints,
        material: material(),
        mode: Mode::PlaneStress,
    };
    let options = Options {
        max_iterations: 1,
        ..Options::default()
    };
    match solve(&problem, options, &|| false).unwrap_err() {
        Error::NonConverged {
            iterations,
            residual,
            target,
        } => {
            assert_eq!(iterations, 1);
            assert!(residual > target);
        }
        other => panic!("expected non-convergence, got {other:?}"),
    }
    let calls = Cell::new(0);
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() >= 7
    };
    assert_eq!(
        solve(&problem, Options::default(), &stop).unwrap_err(),
        Error::Cancelled
    );
    assert!(calls.get() >= 7);
}

mod plane_t6 {
    //! Six-node triangles (`fea_plane`).
    use super::near;
    use nodes::continuum::{Material, Mode, constitutive};
    use nodes::fea_plane::{run, solver::*};
    use nodes::model::{Curve, Mesh, NodeKind, Value};
    use std::cell::Cell;
    use std::sync::Arc;

    const NO: &dyn Fn() -> bool = &|| false;

    fn matrix(young: f64, poisson: f64) -> [[f64; 3]; 3] {
        let material = Material {
            young,
            poisson,
            thickness: 1.,
        };
        constitutive(material, Mode::PlaneStress).unwrap()
    }

    fn rectangle(
        nx: usize,
        ny: usize,
        x: [f64; 2],
        y: [f64; 2],
    ) -> (Vec<[f64; 2]>, Vec<[usize; 3]>) {
        let (points, triangles) = super::grid(nx, ny);
        let points = points
            .iter()
            .map(|p| {
                [
                    x[0] + (x[1] - x[0]) * p[0] / 2.,
                    y[0] + (y[1] - y[0]) * p[1],
                ]
            })
            .collect();
        (points, triangles)
    }

    fn analyse(
        mesh: &Mesh6,
        d: [[f64; 3]; 3],
        thickness: f64,
        fixed: &[Option<f64>],
        force: &[f64],
    ) -> Result<Solution, String> {
        solve(
            &Model {
                mesh,
                d,
                sigma_z: 0.,
                thickness,
                fixed,
                force,
            },
            NO,
        )
    }

    #[test]
    fn distorted_patch_reproduces_constant_strain() {
        let points = [
            [0., 0.],
            [4., 0.2],
            [4.3, 3.],
            [-0.2, 2.8],
            [1.1, 0.9],
            [2.9, 0.7],
            [3.1, 2.1],
            [0.8, 1.9],
        ];
        let triangles = [
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
            [4, 5, 6],
            [4, 6, 7],
        ];
        let mesh = build(&points, &triangles, NO).unwrap();
        assert_eq!(mesh.points.len(), 8 + 17, "one shared node per edge");
        let exact = |p: [f64; 2]| {
            [
                1e-3 + 2e-3 * p[0] - 5e-4 * p[1],
                -2e-3 + 7e-4 * p[0] + 1.5e-3 * p[1],
            ]
        };
        let mut fixed = vec![None; 2 * mesh.points.len()];
        for &node in mesh.boundary.iter().flatten() {
            let u = exact(mesh.points[node]);
            fixed[2 * node] = Some(u[0]);
            fixed[2 * node + 1] = Some(u[1]);
        }
        let d = matrix(210_000., 0.3);
        let force = vec![0.; fixed.len()];
        let solution = analyse(&mesh, d, 1., &fixed, &force).unwrap();
        let strain = [2e-3, 1.5e-3, 2e-4];
        let sigma: Vec<f64> = d
            .iter()
            .map(|row| row.iter().zip(strain).map(|(a, b)| a * b).sum())
            .collect();
        for (node, &p) in mesh.points.iter().enumerate() {
            for (axis, value) in exact(p).into_iter().enumerate() {
                near(solution.displacement[node][axis], value, 1e-10);
            }
            for (c, &value) in sigma.iter().enumerate() {
                near(solution.stress[node][c] / sigma[0], value / sigma[0], 1e-10);
            }
        }
        assert!(solution.error_percent < 1e-7);
    }

    /// End load on the right face; returns the mesh, solution and nodal forces.
    fn cantilever(n: usize) -> (Mesh6, Solution, Vec<f64>) {
        let (points, triangles) = rectangle(10 * n, n, [0., 100.], [0., 10.]);
        let mesh = build(&points, &triangles, NO).unwrap();
        let mut fixed = vec![None; 2 * mesh.points.len()];
        for (node, p) in mesh.points.iter().enumerate() {
            if p[0] == 0. {
                fixed[2 * node] = Some(0.);
                fixed[2 * node + 1] = Some(0.);
            }
        }
        let mut force = vec![0.; fixed.len()];
        for &edge in &mesh.boundary {
            let [a, b] = [mesh.points[edge[0]], mesh.points[edge[2]]];
            if a[0] == 100. && b[0] == 100. {
                add_edge_load(&mut force, edge, [0., -100. * (a[1] - b[1]).abs()]);
            }
        }
        let solution = analyse(&mesh, matrix(200_000., 0.3), 5., &fixed, &force).unwrap();
        (mesh, solution, force)
    }

    #[test]
    fn cantilever_matches_timoshenko_and_converges_with_balanced_reactions() {
        // P L^3 / (3 E I) + P L / (kappa G A), Cowper's kappa for a rectangle.
        let (load, l, h, t, e, nu) = (1000., 100f64, 10f64, 5., 200_000., 0.3);
        let inertia = t * h.powi(3) / 12.;
        let kappa = 10. * (1. + nu) / (12. + 11. * nu);
        let beam = load * l.powi(3) / (3. * e * inertia)
            + load * l / (kappa * e / (2. * (1. + nu)) * t * h);
        let mut tips = Vec::new();
        let mut errors = Vec::new();
        for n in [1, 2, 4, 8] {
            let (mesh, solution, force) = cantilever(n);
            // Work-conjugate end deflection.
            let tip: f64 = force
                .as_chunks::<2>()
                .0
                .iter()
                .zip(&solution.displacement)
                .map(|(f, u)| f[1] * u[1])
                .sum::<f64>()
                / load;
            tips.push(tip);
            errors.push(solution.error_percent);
            for (axis, applied) in [(0, 0.), (1, -load)] {
                let reaction: f64 = solution.reaction.iter().skip(axis).step_by(2).sum();
                near(reaction + applied, 0., 1e-9 * load);
            }
            assert_eq!(mesh.points.len(), solution.von_mises.len());
        }
        near(tips[3], beam, 0.0025 * beam);
        // The clamped corners are weakly singular, so the order stays below 4.
        for w in tips.windows(3) {
            let order = ((w[1] - w[0]) / (w[2] - w[1])).log2();
            assert!(order > 1.4, "tip order {order}");
        }
        assert!(errors.windows(2).all(|w| w[1] < 0.75 * w[0]), "{errors:?}");
    }

    #[test]
    fn smooth_exact_solution_converges_at_second_order_in_energy() {
        // Timoshenko & Goodier end-loaded cantilever (plane stress).
        let (l, c, e, nu, p) = (8., 1., 1000., 0.3, 2.);
        let inertia = 2. * c * c * c / 3.;
        let shear = e / (2. * (1. + nu));
        let exact = move |[x, y]: [f64; 2]| {
            [
                -p * x * x * y / (2. * e * inertia) - nu * p * y * y * y / (6. * e * inertia)
                    + p * y * y * y / (6. * inertia * shear)
                    + (p * l * l / (2. * e * inertia) - p * c * c / (2. * inertia * shear)) * y,
                nu * p * x * y * y / (2. * e * inertia) + p * x * x * x / (6. * e * inertia)
                    - p * l * l * x / (2. * e * inertia)
                    + p * l * l * l / (3. * e * inertia),
            ]
        };
        let mut last: Option<f64> = None;
        for n in [2, 4, 8] {
            let (points, triangles) = rectangle(4 * n, n, [0., l], [-c, c]);
            let mesh = build(&points, &triangles, NO).unwrap();
            let mut fixed = vec![None; 2 * mesh.points.len()];
            for &node in mesh.boundary.iter().flatten() {
                let u = exact(mesh.points[node]);
                fixed[2 * node] = Some(u[0]);
                fixed[2 * node + 1] = Some(u[1]);
            }
            let force = vec![0.; fixed.len()];
            let solution = analyse(&mesh, matrix(e, nu), 1., &fixed, &force).unwrap();
            let energy = |s: [f64; 3]| {
                (s[0] * s[0] + s[1] * s[1] - 2. * nu * s[0] * s[1]) / e + s[2] * s[2] / shear
            };
            // Edge midpoints integrate quadratics exactly; the error is not
            // quadratic, so this is a sampled norm with the same order.
            let (mut error, mut norm) = (0., 0.);
            for (el, gauss) in mesh.elements.iter().zip(&solution.gauss_stress) {
                let q: [[f64; 2]; 3] = std::array::from_fn(|k| mesh.points[el[k]]);
                let area = 0.5
                    * ((q[1][0] - q[0][0]) * (q[2][1] - q[0][1])
                        - (q[1][1] - q[0][1]) * (q[2][0] - q[0][0]))
                        .abs();
                for (g, weights) in [
                    [2. / 3., 1. / 6., 1. / 6.],
                    [1. / 6., 2. / 3., 1. / 6.],
                    [1. / 6., 1. / 6., 2. / 3.],
                ]
                .iter()
                .enumerate()
                {
                    let [x, y]: [f64; 2] =
                        std::array::from_fn(|k| (0..3).map(|i| weights[i] * q[i][k]).sum());
                    let sigma: [f64; 3] = [
                        -p * x * y / inertia,
                        0.,
                        -p / (2. * inertia) * (c * c - y * y),
                    ];
                    let delta = std::array::from_fn(|k| gauss[g][k] - sigma[k]);
                    error += area / 3. * energy(delta);
                    norm += area / 3. * energy(sigma);
                }
            }
            let relative = 100. * f64::sqrt(error / norm);
            // The recovery estimate tracks the error without being a bound.
            let effectivity = solution.error_percent / relative;
            assert!((0.5..1.5).contains(&effectivity), "{effectivity}");
            if let Some(previous) = last {
                let order = (previous / relative).log2();
                assert!((1.8..2.2).contains(&order), "order {order}");
            }
            last = Some(relative);
        }
    }

    #[test]
    fn plate_with_hole_approaches_the_finite_width_concentration() {
        // Quarter model: hole radius 10, half width 50, half length 150.
        let (a, b, half_length, sigma) = (10., 50., 150., 10.);
        let n = 32;
        let half = n / 2;
        let id = |j: usize, k: usize| j * (n + 1) + k;
        let mut points = Vec::new();
        let mut triangles = Vec::new();
        for j in 0..=n {
            let s = (j as f64 / n as f64).powf(1.6);
            for k in 0..=n {
                let angle = std::f64::consts::FRAC_PI_2 * k as f64 / n as f64;
                let inner = [a * angle.cos(), a * angle.sin()];
                let outer = if k <= half {
                    [b, b * k as f64 / half as f64]
                } else {
                    [b * (n - k) as f64 / half as f64, b]
                };
                points.push([
                    inner[0] + (outer[0] - inner[0]) * s,
                    inner[1] + (outer[1] - inner[1]) * s,
                ]);
            }
        }
        for j in 0..n {
            for k in 0..n {
                let q = [id(j, k), id(j + 1, k), id(j + 1, k + 1), id(j, k + 1)];
                triangles.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
            }
        }
        let mut previous: Vec<usize> = (half..=n).map(|k| id(n, k)).collect();
        for row in 1..=n {
            let y = b + (half_length - b) * row as f64 / n as f64;
            let current: Vec<usize> = (0..=half)
                .map(|i| {
                    points.push([b * (half - i) as f64 / half as f64, y]);
                    points.len() - 1
                })
                .collect();
            for i in 0..half {
                let q = [previous[i], current[i], current[i + 1], previous[i + 1]];
                triangles.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
            }
            previous = current;
        }
        let mesh = build(&points, &triangles, NO).unwrap();
        let mut fixed = vec![None; 2 * mesh.points.len()];
        for (node, p) in mesh.points.iter().enumerate() {
            if p[0].abs() < 1e-9 {
                fixed[2 * node] = Some(0.);
            }
            if p[1].abs() < 1e-9 {
                fixed[2 * node + 1] = Some(0.);
            }
        }
        let mut force = vec![0.; fixed.len()];
        for &edge in &mesh.boundary {
            let [u, w] = [mesh.points[edge[0]], mesh.points[edge[2]]];
            if (u[1] - half_length).abs() < 1e-9 && (w[1] - half_length).abs() < 1e-9 {
                add_edge_load(&mut force, edge, [0., sigma * (u[0] - w[0]).abs()]);
            }
        }
        let solution = analyse(&mesh, matrix(70_000., 0.3), 1., &fixed, &force).unwrap();
        // Peterson, finite-width strip with a central hole, net-section value:
        // Ktn = 3 - 3.14 r + 3.667 r^2 - 1.527 r^3 with r = d / W.
        let r: f64 = a / b;
        let reference = 3. - 314. / 100. * r + 3.667 * r * r - 1.527 * r * r * r;
        let net = solution.stress[id(0, 0)][1] / sigma * (1. - r);
        near(net, reference, 0.015 * reference);
        let reaction: f64 = solution.reaction.iter().skip(1).step_by(2).sum();
        near(reaction, -sigma * b, 1e-9 * sigma * b);
    }

    #[test]
    fn missing_supports_bad_meshes_and_cancellation_are_rejected() {
        let (points, triangles) = rectangle(2, 1, [0., 2.], [0., 1.]);
        let mesh = build(&points, &triangles, NO).unwrap();
        let d = matrix(1000., 0.3);
        let force = vec![0.; 2 * mesh.points.len()];
        let try_fixed = |dofs: &[usize]| {
            let mut fixed = vec![None; force.len()];
            for &dof in dofs {
                fixed[dof] = Some(0.);
            }
            analyse(&mesh, d, 1., &fixed, &force)
        };
        // Nothing; one pinned node (rotation free); two x-supports (y free).
        for dofs in [&[][..], &[0, 1][..], &[0, 6][..]] {
            assert!(try_fixed(dofs).unwrap_err().contains("拘束が足りません"));
        }
        assert!(try_fixed(&[0, 1, 3]).is_ok());

        // A second, loose component is reported even when the first is held.
        let mut two = points.clone();
        two.extend(points.iter().map(|p| [p[0] + 5., p[1]]));
        let mut both = triangles.clone();
        both.extend(triangles.iter().map(|t| t.map(|v| v + points.len())));
        let split = build(&two, &both, NO).unwrap();
        let mut fixed = vec![None; 2 * split.points.len()];
        for dof in [0, 1, 3] {
            fixed[dof] = Some(0.);
        }
        let error = analyse(&split, d, 1., &fixed, &vec![0.; fixed.len()]).unwrap_err();
        assert!(error.contains("全2部品"), "{error}");

        let corner = [[0., 0.], [1., 0.], [0., 1.], [-1., 0.], [0., -1.]];
        let hinge = build(&corner, &[[0, 1, 2], [0, 3, 4]], NO).unwrap();
        let held = vec![Some(0.); 2 * hinge.points.len()];
        let zero = vec![0.; held.len()];
        assert!(
            analyse(&hinge, d, 1., &held, &zero)
                .unwrap_err()
                .contains("頂点1点")
        );

        let square = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
        // Degenerate, inverted neighbour, out of range, folded over.
        assert!(build(&[[0., 0.], [1., 0.], [2., 0.]], &[[0, 1, 2]], NO).is_err());
        assert!(build(&square, &[[0, 1, 2], [0, 3, 2]], NO).is_err());
        assert!(build(&square, &[[0, 1, 9]], NO).is_err());
        assert!(build(&square, &[[0, 1, 2], [0, 1, 3]], NO).is_err());
        assert!(build(&[[f64::NAN, 0.]; 3], &[[0, 1, 2]], NO).is_err());
        assert!(build(&points, &triangles, &|| true).is_err());

        // Cancellation during the solve, at every poll point.
        let (mesh, _, force) = cantilever(1);
        let mut fixed = vec![None; 2 * mesh.points.len()];
        for dof in [0, 1, 3] {
            fixed[dof] = Some(0.);
        }
        for after in [0, 1, 3, 8] {
            let calls = Cell::new(0);
            let stop = || {
                calls.set(calls.get() + 1);
                calls.get() > after
            };
            let model = Model {
                mesh: &mesh,
                d,
                sigma_z: 0.,
                thickness: 1.,
                fixed: &fixed,
                force: &force,
            };
            assert!(solve(&model, &stop).unwrap_err().contains("中止"));
        }
    }

    #[test]
    fn nodes_report_deformation_values_and_input_errors() {
        let flat = Value::Mesh(Arc::new(Mesh {
            vertices: vec![[0., 0., 0.], [20., 0., 0.], [20., 5., 0.], [0., 5., 0.]],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        }));
        let line = |x: f64| {
            Value::Curve(Arc::new(Curve {
                points: vec![[x, 0., 0.], [x, 5., 0.]],
                closed: false,
                geometry: None,
            }))
        };
        let defaults = |kind: NodeKind| -> Vec<Vec<Value>> {
            let mut lists = vec![vec![flat.clone()], vec![line(0.)], vec![line(20.)]];
            lists.extend(
                kind.spec().inputs[3..]
                    .iter()
                    .map(|i| vec![Value::Number(i.default.unwrap())]),
            );
            lists
        };
        let call = |kind, lists: &[Vec<Value>]| {
            let slices: Vec<&[Value]> = lists.iter().map(Vec::as_slice).collect();
            run(kind, &slices, NO)
        };
        let mut lists = defaults(NodeKind::FeaPlaneValues);
        let summary = call(NodeKind::FeaPlaneValues, &lists).unwrap();
        assert_eq!(summary.len(), 3);
        assert!(summary.iter().all(|v| v.number().unwrap() > 0.));
        lists[11] = vec![Value::Number(1.)];
        let nodal = call(NodeKind::FeaPlaneValues, &lists).unwrap();
        let shape = call(NodeKind::FeaPlaneShape, &defaults(NodeKind::FeaPlaneShape)).unwrap();
        let Value::Mesh(mesh) = &shape[0] else {
            panic!("mesh expected");
        };
        assert_eq!(nodal.len(), 3 + mesh.vertices.len());
        assert_eq!(mesh.triangles.len(), 2 * 4 * 4);
        assert!(mesh.vertices.iter().any(|v| v[1] < -1e-4));
        for (slot, bad) in [
            (1, vec![line(7.)]),
            (2, Vec::new()),
            (5, vec![Value::Number(0.)]),
            (6, vec![Value::Number(0.5)]),
            (7, vec![Value::Number(f64::INFINITY)]),
            (9, vec![Value::Number(1.5)]),
        ] {
            let mut lists = defaults(NodeKind::FeaPlaneValues);
            lists[slot] = bad;
            assert!(call(NodeKind::FeaPlaneValues, &lists).is_err(), "{slot}");
        }
    }
}
