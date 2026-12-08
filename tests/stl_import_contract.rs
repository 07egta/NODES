//! Independent STL reader fixtures. Writer byte contracts are covered separately by #1421.
use nodes::import::parse_stl;
use nodes::model::Mesh;
use std::fmt::Write;

type Facet = [[f64; 3]; 3];

fn ascii(name: &str, normal: &str, facets: &[Facet]) -> Vec<u8> {
    let mut text = format!("solid {name}\n");
    for facet in facets {
        writeln!(text, "facet normal {normal}\nouter loop").unwrap();
        for [x, y, z] in facet {
            writeln!(text, "vertex {x} {y} {z}").unwrap();
        }
        text.push_str("endloop\nendfacet\n");
    }
    writeln!(text, "endsolid {name}").unwrap();
    text.into_bytes()
}

fn binary(header: &str, normal: [f32; 3], facets: &[Facet]) -> Vec<u8> {
    let mut bytes = vec![0; 80];
    bytes[..header.len()].copy_from_slice(header.as_bytes());
    bytes.extend_from_slice(&u32::try_from(facets.len()).unwrap().to_le_bytes());
    for facet in facets {
        for value in normal {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        for corner in facet {
            for &value in corner {
                bytes.extend_from_slice(&(value as f32).to_le_bytes());
            }
        }
        bytes.extend_from_slice(&0u16.to_le_bytes());
    }
    bytes
}

fn read(bytes: &[u8]) -> Mesh {
    parse_stl(bytes, &|| false).unwrap()
}

fn ordered_faces(mesh: &Mesh) -> Vec<Facet> {
    mesh.triangles
        .iter()
        .map(|face| face.map(|index| mesh.vertices[index as usize]))
        .collect()
}

// Asymmetric, translated triangle: signed projected XY double area is +12.
const CCW: Facet = [[-2., 3., 5.], [2., 3., 5.], [-2., 6., 5.]];
const CW: Facet = [CCW[0], CCW[2], CCW[1]];

#[test]
fn stored_normal_cannot_override_vertex_winding() {
    for (facet, expected_area) in [(CCW, 12.), (CW, -12.)] {
        // Both an opposite-direction normal and a zero normal are tolerated.
        for normal in [[0., 0., 1.], [0., 0., -1.], [0., 0., 0.]] {
            let [x, y, z] = normal;
            let text = ascii("sample", &format!("{x} {y} {z}"), &[facet]);
            let raw = binary("sample", normal, &[facet]);
            for bytes in [text, raw] {
                let mesh = read(&bytes);
                assert_eq!(ordered_faces(&mesh), [facet]);
                let [a, b, c] = ordered_faces(&mesh)[0];
                let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
                assert_eq!(area, expected_area);
            }
        }
    }
}

#[test]
fn unit_like_solid_names_and_headers_are_not_scale_metadata() {
    // STL lacks a standardized unit field. Names/comments do not change coordinates.
    for name in ["inch", "mm", "units=cm", "solid units=inch"] {
        for bytes in [
            ascii(name, "0 0 1", &[CCW]),
            binary(name, [0., 0., 1.], &[CCW]),
        ] {
            let mesh = read(&bytes);
            assert_eq!(ordered_faces(&mesh), [CCW]);
            assert_eq!(mesh.vertices.len(), 3);
        }
    }
}

#[test]
fn ascii_f64_and_binary_f32_have_distinct_coordinate_precision() {
    // At x=1024, the binary32 spacing is 2^-13. A 0.00003 increment
    // is below half a ULP, so the nearest binary32 value is 1024.125.
    let source = [
        [1024.12503, -2., 1.],
        [1026.12503, -2., 1.],
        [1024.12503, 1., 1.],
    ];
    let rounded = [
        [1024.125, -2., 1.],
        [1026.125, -2., 1.],
        [1024.125, 1., 1.],
    ];
    let text = b"solid decimal\nfacet normal 0 0 1\nouter loop\n\
                 vertex 1.02412503e3 -2 1\nvertex 1.02612503e3 -2 1\n\
                 vertex 1.02412503e3 1 1\nendloop\nendfacet\nendsolid decimal\n";
    let ascii_mesh = read(text);
    let binary_mesh = read(&binary("decimal", [0., 0., 1.], &[source]));
    assert_eq!(ordered_faces(&ascii_mesh), [source]);
    assert_eq!(ordered_faces(&binary_mesh), [rounded]);
    let delta = ascii_mesh.vertices[0][0] - binary_mesh.vertices[0][0];
    assert!((delta - 0.00003).abs() < 1e-12);
}

#[test]
fn welding_collapsed_and_repeated_facets_are_dropped_in_both_encodings() {
    // These distinct raw points occupy one 1e-6 weld cell, even after binary32 rounding.
    // This is not the raw collinear facet regression owned by #588.
    let near = [[0.25, 0.25, 0.], [0.2500001, 0.25, 0.], [0.25, 1., 0.]];
    let repeated = [[8., 8., 0.], [8., 8., 0.], [9., 8., 0.]];
    for facets in [[near, CCW, repeated], [repeated, CCW, near]] {
        for bytes in [
            ascii("mixed", "0 0 1", &facets),
            binary("mixed", [0., 0., 1.], &facets),
        ] {
            let mesh = read(&bytes);
            assert_eq!(ordered_faces(&mesh), [CCW]);
            assert_eq!(mesh.vertices.len(), 3);
        }
    }
    for bytes in [
        ascii("empty", "0 0 1", &[near, repeated]),
        binary("empty", [0., 0., 1.], &[near, repeated]),
    ] {
        assert!(parse_stl(&bytes, &|| false).is_err());
    }
}

#[test]
fn invalid_normal_fields_have_encoding_specific_existing_behavior() {
    // Malformed/nonconforming files: ASCII normal tokens are validated, while the
    // binary reader skips all 12 normal bytes. Do not infer STL conformance from acceptance.
    let invalid_ascii = ascii("invalid", "NaN 0 1", &[CCW]);
    assert!(parse_stl(&invalid_ascii, &|| false).is_err());
    let invalid_binary = binary("invalid", [f32::NAN, 0., 1.], &[CCW]);
    assert_eq!(ordered_faces(&read(&invalid_binary)), [CCW]);
}
