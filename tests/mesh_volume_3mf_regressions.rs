use nodes::import::parse_3mf;
use nodes::mesh_fabrication::{audit, signed_volume};
use nodes::model::Mesh;
use nodes::stl_export::encode_3mf;

const TRIANGLES: [[u32; 3]; 4] = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];
const DISTANT_ORIGIN: [f64; 3] = [1_000_000., 1_000_001., 1_000_002.];
// Three edge vectors in exact multiples of 1/128 mm. The orientation and
// volume are not affected by storing these points at the translated position.
const DISTANT_EDGES: [[i32; 3]; 3] = [[-39, -1, -12], [19, 42, -23], [-20, -7, -41]];
const DISTANT_VOLUME: f64 = 63_714. / (6. * 128. * 128. * 128.);

fn no() -> bool {
    false
}

fn tetra(vertices: [[f64; 3]; 4]) -> Mesh {
    Mesh {
        vertices: vertices.into(),
        triangles: TRIANGLES.into(),
    }
}

fn distant_tetra() -> Mesh {
    let [a, b, c] = DISTANT_EDGES
        .map(|v| std::array::from_fn(|axis| DISTANT_ORIGIN[axis] + f64::from(v[axis]) / 128.));
    tetra([DISTANT_ORIGIN, a, b, c])
}

fn assert_volume_and_roundtrip(mesh: &Mesh, expected_mm3: f64) {
    assert!(audit(mesh, &no).unwrap().closed_oriented());
    let measured = signed_volume(mesh, &no).unwrap();
    assert!(
        (measured - expected_mm3).abs() < 1e-12,
        "expected {expected_mm3}, got {measured}"
    );
    let bytes = encode_3mf(std::slice::from_ref(mesh)).unwrap();
    let reopened = parse_3mf(&bytes, &no).unwrap();
    assert_eq!(&reopened, mesh);
    assert!((signed_volume(&reopened, &no).unwrap() - expected_mm3).abs() < 1e-12);
}

#[test]
fn distant_tetra_does_not_depend_on_unused_first_vertex() {
    let mut mesh = distant_tetra();
    assert_volume_and_roundtrip(&mesh, DISTANT_VOLUME);
    mesh.vertices.insert(0, [0.; 3]);
    for t in &mut mesh.triangles {
        *t = t.map(|i| i + 1);
    }
    assert_eq!(audit(&mesh, &no).unwrap().isolated_vertices, 1);
    assert_volume_and_roundtrip(&mesh, DISTANT_VOLUME);
}

#[test]
fn disconnected_shells_keep_their_volume_after_translation() {
    let first = tetra([[0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]);
    let second = distant_tetra();
    let mut mesh = Mesh {
        vertices: first.vertices.into_iter().chain(second.vertices).collect(),
        triangles: first
            .triangles
            .into_iter()
            .chain(second.triangles.into_iter().map(|t| t.map(|i| i + 4)))
            .collect(),
    };
    assert_volume_and_roundtrip(&mesh, 1. / 6. + DISTANT_VOLUME);
    mesh.triangles.rotate_left(4);
    assert_volume_and_roundtrip(&mesh, 1. / 6. + DISTANT_VOLUME);
    assert!(signed_volume(&mesh, &|| true).is_err());
}

#[test]
fn a_reversed_inner_shell_still_subtracts_volume() {
    let mut outer = tetra([[0.; 3], [4., 0., 0.], [0., 4., 0.], [0., 0., 4.]]);
    let inner = tetra([[0.5; 3], [1.5, 0.5, 0.5], [0.5, 1.5, 0.5], [0.5, 0.5, 1.5]]);
    outer.vertices.extend(inner.vertices);
    outer.triangles.extend(inner.triangles.into_iter().map(|t| {
        let [a, b, c] = t.map(|i| i + 4);
        [a, c, b]
    }));
    assert_volume_and_roundtrip(&outer, (64. - 1.) / 6.);
}
