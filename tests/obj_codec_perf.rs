//! OBJ-only regression tests and an opt-in paired native codec benchmark.
use nodes::import::parse_obj;
use nodes::model::{Mesh, Tree, Value};
use nodes::persistence::export_obj;
use std::fmt::Write;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("nodes-obj-codec-{}-{id}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn obj_lexers_preserve_numeric_bits_and_ignored_fields() {
    let ascii = "v +0.0 -0.0 5e-324\r\n\
                 v 1.25e0 0 0\r\n\
                 v 0 2. 0\r\n\
                 vt 0 0\r\nvn 0 0 1\r\ng a b\r\no object\r\n\
                 fo +01/1/1 -2//1 \\\r\n -1/2 # comment \\\r\n";
    let expected = parse_obj(ascii.as_bytes(), &|| false).unwrap();
    assert_eq!(expected.triangles, vec![[0, 1, 2]]);
    assert_eq!(expected.vertices[0][0].to_bits(), 0.0f64.to_bits());
    assert_eq!(expected.vertices[0][1].to_bits(), (-0.0f64).to_bits());
    assert_eq!(expected.vertices[0][2].to_bits(), 1);
    assert_eq!(expected.vertices[1], [1.25, 0., 0.]);
    assert_eq!(expected.vertices[2], [0., 2., 0.]);

    // Every separator is a Unicode whitespace accepted by the original lexer.
    for whitespace in [
        '\t', '\u{000c}', '\u{000b}', '\u{0085}', '\u{00a0}', '\u{2003}', '\u{3000}',
    ] {
        let text = format!("\u{feff}{}", ascii.replace(' ', &whitespace.to_string()));
        let actual = parse_obj(text.as_bytes(), &|| false).unwrap();
        assert_eq!(actual.triangles, expected.triangles);
        for (a, b) in actual.vertices.iter().zip(&expected.vertices) {
            assert_eq!(a.map(f64::to_bits), b.map(f64::to_bits));
        }
    }

    // A malformed UTF-8 byte in an ignored comment must still be harmless.
    let mut bytes = ascii.as_bytes().to_vec();
    bytes.extend_from_slice(b"# \xff\n");
    let actual = parse_obj(&bytes, &|| false).unwrap();
    assert_eq!(actual.triangles, expected.triangles);
    assert_eq!(actual.vertices, expected.vertices);
}

#[test]
fn obj_bad_position_indices_return_errors_without_panics() {
    for (token, diagnostic) in [
        ("0", "0 は使えません"),
        ("-0/1/1", "0 は使えません"),
        ("4", "存在しない頂点"),
        ("-4//1", "存在しない頂点"),
        ("9223372036854775807", "存在しない頂点"),
        ("-9223372036854775808", "存在しない頂点"),
        ("9223372036854775808", "頂点番号が正しくありません"),
        ("-9223372036854775809", "頂点番号が正しくありません"),
        ("/1/1", "頂点番号が正しくありません"),
        ("1.0", "頂点番号が正しくありません"),
    ] {
        let text = format!("v 0 0 0\nv 1 0 0\nv 0 1 0\nf {token} 2 3\n");
        let error = parse_obj(text.as_bytes(), &|| false).unwrap_err();
        assert!(error.contains(diagnostic), "{token}: {error}");
    }
    // A negative index refers to the number of vertices at the face, not EOF.
    let text = b"v 0 0 0\nv 1 0 0\nf -3 -2 -1\nv 0 1 0\n";
    assert!(parse_obj(text, &|| false).is_err());
}

#[test]
fn obj_reused_face_storage_does_not_leak_old_corners() {
    let text = b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n\
                 v 3 0 0\nv 4 0 0\nv 3 1 0\n\
                 f 1 2 3 4\nf -3 -2 -1\n";
    let mesh = parse_obj(text, &|| false).unwrap();
    assert_eq!(mesh.vertices.len(), 7);
    assert_eq!(mesh.triangles.len(), 3);
    let last = mesh.triangles[2].map(|i| mesh.vertices[i as usize]);
    assert_eq!(last, [[3., 0., 0.], [4., 0., 0.], [3., 1., 0.]]);
    assert!(parse_obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\nf 1 2\n", &|| false).is_err());
}

fn grid(side: u32, shift: f64) -> Mesh {
    let row = side + 1;
    let mut vertices = Vec::with_capacity((row * row) as usize);
    let mut triangles = Vec::with_capacity((2 * side * side) as usize);
    for y in 0..row {
        for x in 0..row {
            vertices.push([f64::from(x) + 0.125 + shift, f64::from(y) + 0.375, 0.]);
        }
    }
    for y in 0..side {
        for x in 0..side {
            let a = y * row + x;
            triangles.extend([[a, a + 1, a + row], [a + 1, a + row + 1, a + row]]);
        }
    }
    Mesh {
        vertices,
        triangles,
    }
}

// Independent, straightforward reference of the existing OBJ text contract.
// Unlike the candidate exporter, this does not chunk or flush.
fn expected_obj(meshes: &[&Mesh]) -> String {
    let mut text = "# NODES OBJ\n# Units: millimeters\n# Triangulated mesh geometry\n".to_owned();
    let mut offset = 1usize;
    for (object, mesh) in meshes.iter().enumerate() {
        writeln!(text, "o NODES_{}", object + 1).unwrap();
        for &[x, y, z] in &mesh.vertices {
            writeln!(text, "v {x} {y} {z}").unwrap();
        }
        for &[a, b, c] in &mesh.triangles {
            writeln!(
                text,
                "f {} {} {}",
                a as usize + offset,
                b as usize + offset,
                c as usize + offset
            )
            .unwrap();
        }
        offset += mesh.vertices.len();
    }
    text
}

fn assert_geometry(actual: &Mesh, expected: &Mesh) {
    assert_eq!(actual.vertices.len(), expected.vertices.len());
    assert_eq!(actual.triangles.len(), expected.triangles.len());
    // Welding numbers vertices in first-use order. Compare oriented corners,
    // rather than incorrectly requiring the source's row-major vertex order.
    for (a, b) in actual.triangles.iter().zip(&expected.triangles) {
        for (&i, &j) in a.iter().zip(b) {
            assert_eq!(actual.vertices[i as usize], expected.vertices[j as usize]);
        }
    }
}

#[test]
fn obj_export_chunk_boundaries_keep_exact_bytes_and_global_indices() {
    let first = grid(64, 0.);
    let mut second = grid(1, 1000.);
    second.vertices[0][2] = f64::from_bits(1);
    second.vertices[1][2] = -0.;
    let expected = expected_obj(&[&first, &second]);
    assert!(expected.len() > 128 * 1024);
    let triangles = first.triangles.len() + second.triangles.len();
    let trees = [
        Tree::single(Value::Mesh(Arc::new(first))),
        Tree::single(Value::Mesh(Arc::new(second))),
    ];
    let dir = TempDir::new();
    let path = dir.0.join("two.obj");
    let report = export_obj(&path, &trees).unwrap();
    assert_eq!(report.triangles, triangles);
    assert_eq!(fs::read(path).unwrap(), expected.as_bytes());
}

#[test]
fn obj_export_bad_index_does_not_replace_destination() {
    let dir = TempDir::new();
    let path = dir.0.join("keep.obj");
    fs::write(&path, b"existing").unwrap();
    let mut mesh = grid(1, 0.);
    mesh.triangles[0][2] = u32::MAX;
    let trees = [Tree::single(Value::Mesh(Arc::new(mesh)))];
    assert!(export_obj(&path, &trees).is_err());
    assert_eq!(fs::read(path).unwrap(), b"existing");
}

// Mixed absolute/relative indices and the four existing corner token forms.
fn import_fixture(mesh: &Mesh) -> String {
    let mut text = String::from("o benchmark\ng grid group\nvt 0 0\nvn 0 0 1\n");
    for &[x, y, z] in &mesh.vertices {
        writeln!(text, "v {x} {y} {z}").unwrap();
    }
    let count = mesh.vertices.len() as i64;
    for (i, &[a, b, c]) in mesh.triangles.iter().enumerate() {
        let [a, b, c] = [a, b, c].map(i64::from);
        match i % 4 {
            0 => writeln!(text, "f {} {} {}", a + 1, b + 1, c + 1).unwrap(),
            1 => writeln!(text, "f {}/1 {}/1 {}/1", a + 1, b + 1, c + 1).unwrap(),
            2 => writeln!(text, "f {}//1 {}//1 {}//1", a - count, b - count, c - count).unwrap(),
            _ => writeln!(
                text,
                "f {}/1/1 {}/1/1 {}/1/1",
                a - count,
                b - count,
                c - count
            )
            .unwrap(),
        }
    }
    text
}

fn median_ms(samples: &mut [f64]) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[samples.len() / 2]
}

#[test]
#[ignore = "large native release benchmark; run explicitly on the same machine for both SHAs"]
fn obj_codec_large_paired_fixture() {
    let dir = TempDir::new();
    for side in [224, 447] {
        let mesh = grid(side, 0.);
        let input = import_fixture(&mesh);
        let expected = expected_obj(&[&mesh]);
        let mesh = Arc::new(mesh);
        let trees = [Tree::single(Value::Mesh(Arc::clone(&mesh)))];
        let mut parse_ms = Vec::new();
        let mut export_ms = Vec::new();
        for sample in 0..6 {
            let started = Instant::now();
            let parsed = parse_obj(input.as_bytes(), &|| false).unwrap();
            let parse_elapsed = started.elapsed().as_secs_f64() * 1000.;
            assert_geometry(&parsed, &mesh);
            drop(parsed);

            // Each write has a fresh target, excluding backup/overwrite differences.
            let path = dir.0.join(format!("grid-{side}-{sample}.obj"));
            let started = Instant::now();
            let report = export_obj(&path, &trees).unwrap();
            let export_elapsed = started.elapsed().as_secs_f64() * 1000.;
            assert_eq!(report.triangles, mesh.triangles.len());
            assert_eq!(fs::read(&path).unwrap(), expected.as_bytes());
            fs::remove_file(path).unwrap();
            if sample != 0 {
                parse_ms.push(parse_elapsed);
                export_ms.push(export_elapsed);
            }
        }
        println!(
            "OBJ side={side} vertices={} triangles={} input_bytes={} output_bytes={} parse_ms={parse_ms:?} export_ms={export_ms:?}",
            mesh.vertices.len(),
            mesh.triangles.len(),
            input.len(),
            expected.len(),
        );
        println!(
            "OBJ median side={side} parse_ms={:.3} export_ms={:.3}",
            median_ms(&mut parse_ms),
            median_ms(&mut export_ms),
        );
    }
}
