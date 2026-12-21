//! OBJ lexical compatibility, exact text emission and opt-in paired timings.
use nodes::import::parse_obj;
use nodes::model::{Mesh, Tree, Value};
use nodes::persistence::export_obj;
use std::fmt::Write as _;
use std::fs;
use std::hint::black_box;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let name = format!("nodes-obj-codec-perf-{}-{id}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn assert_same_mesh(actual: &Mesh, expected: &Mesh) {
    assert_eq!(actual.triangles, expected.triangles);
    assert_eq!(actual.vertices.len(), expected.vertices.len());
    for (a, b) in actual.vertices.iter().zip(&expected.vertices) {
        assert_eq!(a.map(f64::to_bits), b.map(f64::to_bits));
    }
}

#[test]
fn obj_ascii_unicode_and_continued_records_keep_identical_geometry() {
    let plain = b"v 0 -0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let expected = parse_obj(plain, &|| false).unwrap();
    assert_eq!(expected.vertices.len(), 3);
    assert_eq!(expected.triangles.len(), 1);

    // Vertical tab is Unicode whitespace but is not split_ascii_whitespace.
    let vt = b"v\x0b0 -0 0\nv 1 0 0\nv 0 1 0\nf 1\x0b2 3\n";
    assert_same_mesh(&parse_obj(vt, &|| false).unwrap(), &expected);

    // The current codec retains positions, not the corner attributes.
    // Unsupported continued records must not introduce geometry.
    let mut annotated = concat!(
        "\u{feff}v\u{00a0}0\u{000b}-0e0\t0 # comment\r\n",
        "v +1.0 0 0\r\n",
        "v 0 1e0 0\r\n",
        "vt 0.25 0.5\r\n",
        "vn 0 0 1\r\n",
        "g group \\\r\n",
        "v 999 999 999\r\n",
        "o object\r\n",
        "usemtl paint\r\n",
        "fo\u{0085}+0001/1/1 -2//1 \\\r\n",
        "\t-1/1/1 # ignored \\"
    )
    .as_bytes()
    .to_vec();
    annotated.extend_from_slice(b"\xff\r\n");
    assert_same_mesh(&parse_obj(&annotated, &|| false).unwrap(), &expected);
}

#[test]
fn obj_position_index_errors_keep_their_existing_categories() {
    for (index, message) in [
        ("0", "1 から"),
        ("+0", "1 から"),
        ("-0", "1 から"),
        ("4", "存在しない頂点"),
        ("-4", "存在しない頂点"),
        ("9223372036854775807", "存在しない頂点"),
        ("-9223372036854775808", "存在しない頂点"),
        ("9223372036854775808", "頂点番号が正しくありません"),
        ("-9223372036854775809", "頂点番号が正しくありません"),
        ("/1/1", "頂点番号が正しくありません"),
        ("1.0", "頂点番号が正しくありません"),
        ("--1", "頂点番号が正しくありません"),
    ] {
        let text = format!("v 0 0 0\nv 1 0 0\nv 0 1 0\nf {index} 2 3\n");
        let error = parse_obj(text.as_bytes(), &|| false).unwrap_err();
        assert!(error.contains(message), "{index}: {error}");
    }
}

fn grid(side: usize, x_offset: f64) -> Mesh {
    let stride = (side + 1) as u32;
    let mut vertices = Vec::with_capacity((side + 1) * (side + 1));
    let mut triangles = Vec::with_capacity(2 * side * side);
    for y in 0..=side {
        for x in 0..=side {
            vertices.push([x_offset + x as f64 * 0.125, y as f64 * 0.25, 0.0]);
        }
    }
    for y in 0..side as u32 {
        for x in 0..side as u32 {
            let a = y * stride + x;
            triangles.push([a, a + 1, a + stride + 1]);
            triangles.push([a, a + stride + 1, a + stride]);
        }
    }
    Mesh {
        vertices,
        triangles,
    }
}

// Independent text oracle matching the original public OBJ writer contract.
fn reference_text(meshes: &[Mesh]) -> String {
    let mut text = String::from(concat!(
        "# NODES OBJ\n",
        "# Units: millimeters\n",
        "# Triangulated mesh geometry\n"
    ));
    let mut offset = 1usize;
    for (object, mesh) in meshes.iter().enumerate() {
        writeln!(text, "o NODES_{}", object + 1).unwrap();
        for [x, y, z] in &mesh.vertices {
            writeln!(text, "v {x} {y} {z}").unwrap();
        }
        for [a, b, c] in &mesh.triangles {
            let (a, b, c) = (
                *a as usize + offset,
                *b as usize + offset,
                *c as usize + offset,
            );
            writeln!(text, "f {a} {b} {c}").unwrap();
        }
        offset += mesh.vertices.len();
    }
    text
}

#[test]
fn obj_writer_matches_every_byte_across_text_chunks_and_objects() {
    let mut meshes = [grid(55, 0.0), grid(55, 30.0)];
    meshes[0].vertices[0][2] = -0.0;
    meshes[1].vertices[0][2] = f64::from_bits(1);
    let expected = reference_text(&meshes);
    assert!(expected.len() > 3 * 64 * 1024);
    let trees = meshes.map(|mesh| Tree::single(Value::Mesh(Arc::new(mesh))));
    let temp = TempDir::new();
    let path = temp.0.join("chunks.obj");
    let report = export_obj(&path, &trees).unwrap();
    assert_eq!(report.triangles, 4 * 55 * 55);
    let actual = fs::read(path).unwrap();
    assert_eq!(actual.as_slice(), expected.as_bytes());
}

fn annotated_text(mesh: &Mesh) -> String {
    let mut text = String::from("o grid\nvt 0 0\nvn 0 0 1\ng grid\n");
    for [x, y, z] in &mesh.vertices {
        writeln!(text, "v {x:e} {y:e} {z:e}").unwrap();
    }
    let count = mesh.vertices.len() as i64;
    for [a, b, c] in &mesh.triangles {
        let (a, b, c) = (
            i64::from(*a) - count,
            i64::from(*b) - count,
            i64::from(*c) - count,
        );
        writeln!(text, "f {a}/1/1 {b}//1 {c}/1/1").unwrap();
    }
    text
}

fn median_ms(times: &mut [Duration]) -> f64 {
    times.sort_unstable();
    times[times.len() / 2].as_secs_f64() * 1000.0
}

fn digest(mesh: &Mesh) -> u64 {
    // Fixed FNV-1a-style word mixing, independent of randomized hash tables.
    let mut hash = 0xcbf29ce484222325u64;
    for word in mesh
        .vertices
        .iter()
        .flatten()
        .map(|x| x.to_bits())
        .chain(mesh.triangles.iter().flatten().map(|&i| u64::from(i)))
    {
        hash = (hash ^ word).wrapping_mul(0x100000001b3);
    }
    hash
}

/// Copy this same file to the pinned baseline and run both release builds.
/// Timings exclude fixture generation, result comparisons and file readback.
#[test]
#[ignore = "paired large OBJ benchmark; run explicitly with --release --ignored --nocapture"]
fn obj_codec_large_release_timings() {
    let temp = TempDir::new();
    for side in [64, 224, 490] {
        let mesh = grid(side, 0.0);
        let expected = reference_text(std::slice::from_ref(&mesh));
        let annotated = annotated_text(&mesh);
        let reference = parse_obj(expected.as_bytes(), &|| false).unwrap();
        let alternate = parse_obj(annotated.as_bytes(), &|| false).unwrap();
        assert_same_mesh(&alternate, &reference);
        assert_eq!(reference.vertices.len(), mesh.vertices.len());
        assert_eq!(reference.triangles.len(), mesh.triangles.len());
        let trees = [Tree::single(Value::Mesh(Arc::new(mesh)))];
        let mut plain_times = Vec::new();
        let mut annotated_times = Vec::new();
        let mut export_times = Vec::new();

        for rep in 0..5 {
            let start = Instant::now();
            let actual = parse_obj(black_box(expected.as_bytes()), &|| false).unwrap();
            plain_times.push(start.elapsed());
            assert_same_mesh(&actual, &reference);

            let start = Instant::now();
            let actual = parse_obj(black_box(annotated.as_bytes()), &|| false).unwrap();
            annotated_times.push(start.elapsed());
            assert_same_mesh(&actual, &reference);

            let path = temp.0.join(format!("grid-{side}-{rep}.obj"));
            let start = Instant::now();
            let report = export_obj(&path, black_box(&trees)).unwrap();
            export_times.push(start.elapsed());
            assert_eq!(report.triangles, reference.triangles.len());
            let bytes = fs::read(&path).unwrap();
            assert_eq!(bytes.as_slice(), expected.as_bytes());
            fs::remove_file(path).unwrap();
        }

        println!(
            "vertices={} faces={} plain_bytes={} annotated_bytes={} digest={:016x} parse_ms={:.3} annotated_parse_ms={:.3} export_ms={:.3}",
            reference.vertices.len(),
            reference.triangles.len(),
            expected.len(),
            annotated.len(),
            digest(&reference),
            median_ms(&mut plain_times),
            median_ms(&mut annotated_times),
            median_ms(&mut export_times),
        );
    }
}
