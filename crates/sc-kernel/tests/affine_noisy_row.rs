//! Allowed last-row roundoff in an affine placement must not warp a real B-rep.
use solidcraft_geom::Vec3;
use solidcraft_kernel::{KernelError, box_solid, place_matrix, transform_matrix};

const CLEAN: [[f64; 4]; 4] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 13.0, 0.0, 1.0]];

#[test]
fn accepted_affine_noise_does_not_move_the_copy_off_its_position() {
    let a = Vec3::new(950_272.0, 3.0, 5.0);
    let b = a + Vec3::new(2.0, 3.0, 4.0);
    let source = box_solid(a, b).unwrap();
    let mut noisy = CLEAN;
    noisy[0][3] = 5e-13;
    noisy[1][3] = -2e-13;
    noisy[2][3] = 3e-13;
    noisy[3][3] += 5e-13;
    let tess = source.tessellate(0.01).unwrap();
    let mesh = solidcraft_kernel::mesh_body(&tess.positions, &tess.triangles).unwrap();
    assert!(mesh.is_mesh());
    for transform in [transform_matrix, place_matrix] {
        let reference = transform(&source, CLEAN).unwrap().outline_bounds();
        let body = transform(&source, noisy).unwrap();
        let bbox = body.outline_bounds();
        assert!((bbox.min - reference.min).len() < 1e-9 && (bbox.max - reference.max).len() < 1e-9, "{bbox:?} versus affine {reference:?}");
        let mesh_box = transform(&mesh, noisy).unwrap().outline_bounds();
        assert!((mesh_box.min - reference.min).len() < 1e-9 && (mesh_box.max - reference.max).len() < 1e-9);
        let volume = solidcraft_kernel::measure(&body).unwrap().volume;
        assert!((volume - 24.0).abs() < 1e-7, "volume {volume}");
    }
}

#[test]
fn real_perspective_and_singular_matrices_are_still_rejected() {
    let source = box_solid(Vec3::ZERO, Vec3::new(2.0, 3.0, 4.0)).unwrap();
    let mut perspective = CLEAN;
    perspective[0][3] = 2e-12;
    let mut flat = CLEAN;
    flat[2][2] = 0.0;
    let mut bad_weight = CLEAN;
    bad_weight[3][3] += 2e-12;
    for m in [perspective, flat, bad_weight] {
        assert!(matches!(transform_matrix(&source, m), Err(KernelError::Invalid(_))));
    }
}
