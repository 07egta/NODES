use nodes::import::parse_3mf;
use nodes::mesh_fabrication::signed_volume;
use nodes::model::Mesh;
use nodes::stl_export::{encode_3mf, encode_3mf_colored};

#[test]
fn three_mf_round_trip_keeps_faces_without_emitting_unused_positions() {
    let dense = Mesh {
        vertices: vec![
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [0.0, 3.0, 0.0],
            [0.0, 0.0, 4.0],
        ],
        triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    };
    let sparse = Mesh {
        vertices: vec![
            [-500.0, 0.0, 0.0],
            dense.vertices[0],
            [0.0, 600.0, 0.0],
            dense.vertices[1],
            dense.vertices[2],
            dense.vertices[3],
            [0.0, 0.0, -700.0],
        ],
        triangles: vec![[1, 4, 3], [1, 3, 5], [1, 5, 4], [3, 4, 5]],
    };
    for encode in [encode_3mf, encode_3mf_colored] {
        let data = encode(std::slice::from_ref(&sparse)).unwrap();
        let loaded = parse_3mf(&data, &|| false).unwrap();
        assert_eq!(loaded.vertices, dense.vertices);
        assert_eq!(loaded.triangles, dense.triangles);
        assert!((signed_volume(&loaded, &|| false).unwrap() - 4.0).abs() < 1e-12);
        assert_eq!(data, encode(std::slice::from_ref(&dense)).unwrap());
    }
}
