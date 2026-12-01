use nodes::{import::parse_stl, mesh_fabrication::signed_volume};

fn write_binary_fixture(faces: &[[[f32; 3]; 3]]) -> Vec<u8> {
    let mut data = vec![0; 80];
    data.extend_from_slice(&(faces.len() as u32).to_le_bytes());
    for triangle in faces {
        data.extend_from_slice(&[0; 12]); // STL normals are not used by the importer.
        for value in triangle.iter().flatten() {
            data.extend_from_slice(&value.to_le_bytes());
        }
        data.extend_from_slice(&[0; 2]);
    }
    data
}

#[test]
fn binary_stl_degenerate_facets_cannot_change_remaining_geometry() {
    let (a, b, c, d) = (
        [0.0, 0.0, 0.0],
        [1.0, 4e-7, 0.0],
        [2.0, 0.0, 0.0],
        [1.0, 0.0, 1.0],
    );
    let genuine = [[a, b, c], [a, d, b], [b, d, c], [c, d, a]];
    // This collinear facet's midpoint quantizes into the bin containing b.
    let ignored = [a, [1.0, 0.0, 0.0], c];
    let load =
        |facets: &[[[f32; 3]; 3]]| parse_stl(&write_binary_fixture(facets), &|| false).unwrap();
    let control = load(&genuine);
    assert_eq!(control.triangles.len(), 4);
    assert!((signed_volume(&control, &|| false).unwrap() - 4e-7 / 3.0).abs() < 1e-14);
    let prefix = [[ignored].as_slice(), &genuine].concat();
    let suffix = [genuine.as_slice(), &[ignored]].concat();
    for altered in [prefix, suffix] {
        let loaded = load(&altered);
        assert_eq!(loaded.vertices, control.vertices);
        assert_eq!(loaded.triangles, control.triangles);
    }
}
