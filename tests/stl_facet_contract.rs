//! Independent STL facet contract: no NODES reader, repair, or tessellation.
//! See Library of Congress STL family / ASCII / binary descriptions (2025-02-25).
use nodes::model::Mesh;
use nodes::stl_export::{OutputFormat, write_bodies};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

type Point = [f64; 3];
static NEXT: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "nodes-stl-facet-contract-{}-{id}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("cannot create fixture directory: {e}"),
            }
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug)]
struct Facet {
    normal: Point,
    vertices: [Point; 3],
}

fn expect_word<'a>(words: &mut impl Iterator<Item = &'a str>, expected: &str) {
    assert_eq!(words.next(), Some(expected));
}

fn read_point<'a>(words: &mut impl Iterator<Item = &'a str>) -> Point {
    std::array::from_fn(|_| words.next().unwrap().parse().unwrap())
}

// This deliberately checks the exact grammar emitted by NODES, not a general
// importer. Never reconstruct/weld vertices or infer normals while parsing.
fn ascii_facets(text: &str) -> Vec<Facet> {
    let mut words = text.split_whitespace();
    expect_word(&mut words, "solid");
    expect_word(&mut words, "NODES");
    let mut facets = Vec::new();
    while let Some(word) = words.next() {
        if word == "endsolid" {
            expect_word(&mut words, "NODES");
            assert_eq!(words.next(), None);
            return facets;
        }
        assert_eq!(word, "facet");
        expect_word(&mut words, "normal");
        let normal = read_point(&mut words);
        expect_word(&mut words, "outer");
        expect_word(&mut words, "loop");
        let vertices = std::array::from_fn(|_| {
            expect_word(&mut words, "vertex");
            read_point(&mut words)
        });
        expect_word(&mut words, "endloop");
        expect_word(&mut words, "endfacet");
        facets.push(Facet { normal, vertices });
    }
    panic!("missing endsolid");
}

fn binary_facets(bytes: &[u8]) -> Vec<Facet> {
    assert!(bytes.len() >= 84);
    let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
    assert_eq!(count, 4);
    assert_eq!(bytes.len(), 84 + count * 50);
    bytes[84..]
        .as_chunks::<50>()
        .0
        .iter()
        .map(|record| {
            let point = |offset: usize| {
                std::array::from_fn(|i| {
                    let start = offset + 4 * i;
                    f64::from(f32::from_le_bytes(
                        record[start..start + 4].try_into().unwrap(),
                    ))
                })
            };
            assert_eq!(&record[48..50], &[0, 0]);
            Facet {
                normal: point(0),
                vertices: [point(12), point(24), point(36)],
            }
        })
        .collect()
}

// A translated scalene right tetrahedron: unequal XYZ extents and four faces.
// Analytic volume = 2*3*5/6 = 5. Face order is deliberately explicit.
fn tetrahedron([x, y, z]: Point) -> Mesh {
    Mesh {
        vertices: vec![[x, y, z], [x + 2., y, z], [x, y + 3., z], [x, y, z + 5.]],
        triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    }
}

fn minus(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: Point, b: Point) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn check_facets(facets: &[Facet], mesh: &Mesh, binary: bool, outward: bool) -> f64 {
    assert_eq!(facets.len(), 4);
    let project = |p: Point| {
        if binary {
            p.map(|v| f64::from(v as f32))
        } else {
            p
        }
    };
    let origin = project(mesh.vertices[0]);
    let interior: Point = std::array::from_fn(|axis| {
        mesh.vertices.iter().map(|&p| project(p)[axis]).sum::<f64>() / 4.
    });
    let mut volume = 0.;
    for (facet, face) in facets.iter().zip(&mesh.triangles) {
        // Stronger than STL conformance: the current writer also preserves the
        // source record order and cyclic start. A mirrored axis cannot pass.
        let expected = face.map(|i| project(mesh.vertices[i as usize]));
        assert_eq!(facet.vertices, expected);
        let [a, b, c] = facet.vertices;
        let area = cross(minus(b, a), minus(c, a));
        let length = dot(area, area).sqrt();
        assert!(length > 0.);
        let geometric_normal = area.map(|v| v / length);
        let tol = if binary { 2e-7 } else { 1e-12 };
        assert!((dot(facet.normal, facet.normal).sqrt() - 1.).abs() < tol);
        for (actual, expected) in facet.normal.into_iter().zip(geometric_normal) {
            assert!((actual - expected).abs() < tol);
        }
        // The known interior lies strictly behind every outward-oriented face.
        let side = dot(facet.normal, minus(interior, a));
        assert!(if outward { side < 0. } else { side > 0. });
        volume += dot(minus(a, origin), cross(minus(b, origin), minus(c, origin))) / 6.;
    }
    let expected_volume = if outward { 5. } else { -5. };
    assert!((volume - expected_volume).abs() < 1e-9);
    volume
}

fn write_pair(mesh: &Mesh, outward: bool) -> (Vec<Facet>, Vec<Facet>) {
    let dir = TempDir::new();
    let ascii = dir.0.join("ascii.stl");
    let binary = dir.0.join("binary.stl");
    for (format, path) in [
        (OutputFormat::StlAscii, &ascii),
        (OutputFormat::StlBinary, &binary),
    ] {
        let summary = write_bodies(format, path, std::slice::from_ref(mesh), false).unwrap();
        assert_eq!(summary.triangles, 4);
    }
    let a = ascii_facets(&fs::read_to_string(ascii).unwrap());
    let b = binary_facets(&fs::read(binary).unwrap());
    let va = check_facets(&a, mesh, false, outward);
    let vb = check_facets(&b, mesh, true, outward);
    assert!((va - vb).abs() < 1e-9);
    (a, b)
}

#[test]
fn exact_asymmetric_xyz_and_outward_facet_order_match_between_encodings() {
    let mesh = tetrahedron([-7.25, 11.5, -3.75]);
    let (ascii, binary) = write_pair(&mesh, true);
    for (a, b) in ascii.iter().zip(&binary) {
        assert_eq!(a.vertices, b.vertices);
    }
}

#[test]
fn decimal_coordinates_match_at_binary_f32_precision_not_f64_precision() {
    let mesh = tetrahedron([1234.123456789, -567.987654321, 9.23456789]);
    let (ascii, binary) = write_pair(&mesh, true);
    let mut max_error: f64 = 0.;
    for (a, b) in ascii.iter().zip(&binary) {
        for (av, bv) in a.vertices.into_iter().zip(b.vertices) {
            for (x, y) in av.into_iter().zip(bv) {
                assert_eq!(y, f64::from(x as f32));
                max_error = max_error.max((x - y).abs());
            }
        }
    }
    assert!(max_error > 0. && max_error < 0.00005);
}

#[test]
fn reversed_input_is_preserved_not_silently_repaired_by_codec() {
    let mut mesh = tetrahedron([-7.25, 11.5, -3.75]);
    for face in &mut mesh.triangles {
        face.swap(1, 2);
    }
    // This is a diagnostic control, not a conforming outward STL.
    write_pair(&mesh, false);
}

#[test]
fn ascii_can_preserve_geometry_that_binary_quantization_collapses() {
    let mesh = tetrahedron([100_000_000., 0., 0.]);
    let dir = TempDir::new();
    let ascii = dir.0.join("ascii.stl");
    let binary = dir.0.join("binary.stl");
    write_bodies(
        OutputFormat::StlAscii,
        &ascii,
        std::slice::from_ref(&mesh),
        false,
    )
    .unwrap();
    check_facets(
        &ascii_facets(&fs::read_to_string(ascii).unwrap()),
        &mesh,
        false,
        true,
    );
    // f32 cannot distinguish 100000000 from 100000002. Preserve any previous
    // destination on error; do not demand impossible ASCII/binary equality.
    fs::write(&binary, b"previous destination").unwrap();
    assert!(write_bodies(OutputFormat::StlBinary, &binary, &[mesh], false).is_err());
    assert_eq!(fs::read(binary).unwrap(), b"previous destination");
}
