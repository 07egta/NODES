use nodes::import::parse_stl;
use nodes::mesh_fabrication::{audit, signed_volume, split_islands};

type Triangle = [[f64; 3]; 3];

fn tetra(sign: f64) -> [Triangle; 4] {
    let vertices = [[0., 0., 0.], [1., 0., 0.], [0., sign, 0.], [0., 0., sign]];
    [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]].map(|face| face.map(|i| vertices[i]))
}

fn solid(name: &str, triangles: &[Triangle]) -> String {
    use std::fmt::Write;
    let mut out = format!("solid {name}\r\n");
    for face in triangles {
        out.push_str("  facet normal 0 0 0\r\n    outer loop\r\n");
        for &[x, y, z] in face {
            writeln!(&mut out, "      vertex {x} {y} {z}\r").unwrap();
        }
        out.push_str("    endloop\r\n  endfacet\r\n");
    }
    write!(&mut out, "endsolid {name}\r\n").unwrap();
    out
}

fn pair(name_a: &str, name_b: &str) -> String {
    format!(
        "{}{}",
        solid(name_a, &tetra(1.)),
        solid(name_b, &tetra(-1.))
    )
}

#[test]
fn ascii_stl_touching_solid_blocks_keep_their_own_topology() {
    for (a, b) in [("upper", "lower"), ("part", "part"), ("", "")] {
        let text = format!("\u{feff}{}", pair(a, b));
        let mesh = parse_stl(text.as_bytes(), &|| false).unwrap();
        assert_eq!((mesh.vertices.len(), mesh.triangles.len()), (8, 8));
        assert!(audit(&mesh, &|| false).unwrap().closed_oriented());
        let islands = split_islands(&mesh, &|| false).unwrap();
        assert_eq!(islands.len(), 2);
        for island in islands {
            assert_eq!((island.vertices.len(), island.triangles.len()), (4, 4));
            assert!(audit(&island, &|| false).unwrap().closed_oriented());
            assert!((signed_volume(&island, &|| false).unwrap() - 1. / 6.).abs() < 1e-12);
        }
    }
}

#[test]
fn one_ascii_solid_and_binary_keep_existing_position_welding() {
    let both = [tetra(1.), tetra(-1.)].concat();
    let ascii = solid("combined", &both);
    let mut binary = vec![0u8; 80];
    binary.extend_from_slice(&(both.len() as u32).to_le_bytes());
    for triangle in &both {
        binary.extend_from_slice(&[0u8; 12]);
        for corner in triangle {
            for coordinate in corner {
                binary.extend_from_slice(&(*coordinate as f32).to_le_bytes());
            }
        }
        binary.extend_from_slice(&[0u8; 2]);
    }
    for file in [ascii.as_bytes(), &binary] {
        let mesh = parse_stl(file, &|| false).unwrap();
        assert_eq!((mesh.vertices.len(), mesh.triangles.len()), (6, 8));
        assert_eq!(audit(&mesh, &|| false).unwrap().non_manifold_edges, 1);
    }
}

#[test]
fn empty_blocks_and_second_block_failure_do_not_change_atomic_import() {
    let one = solid("first", &tetra(1.));
    let empty = solid("empty", &[]);
    let text = format!("{empty}{one}{empty}");
    assert_eq!(
        parse_stl(text.as_bytes(), &|| false).unwrap(),
        parse_stl(one.as_bytes(), &|| false).unwrap()
    );
    let cropped = format!("{one}solid second\nfacet normal 0 0 1\n");
    assert!(parse_stl(cropped.as_bytes(), &|| false).is_err());
    assert!(parse_stl(text.as_bytes(), &|| true).is_err());
}
