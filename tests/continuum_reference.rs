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
