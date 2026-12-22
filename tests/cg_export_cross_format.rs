//! One asymmetric two-body source, checked against independent OBJ/PLY records.
use nodes::model::Mesh;
use nodes::stl_export::{OutputFormat, write_bodies_colored};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const VERTICES: [[f64; 3]; 8] = [
    [0., 0., 0.],
    [2., 0., 0.],
    [0., 3., 0.],
    [0., 0., 5.],
    [11., -2., 7.],
    [15., -2., 7.],
    [11., 4., 7.],
    [11., -2., 9.],
];
const FACES: [[u32; 3]; 8] = [
    [0, 2, 1],
    [0, 1, 3],
    [0, 3, 2],
    [1, 2, 3],
    [4, 6, 5],
    [4, 5, 7],
    [4, 7, 6],
    [5, 6, 7],
];
// Independent values, not imported from the writer's palette.
const COLORS: [[u8; 3]; 2] = [[230, 75, 53], [77, 187, 213]];

fn bodies() -> [Mesh; 2] {
    [
        Mesh {
            vertices: VERTICES[..4].to_vec(),
            triangles: FACES[..4].to_vec(),
        },
        Mesh {
            vertices: VERTICES[4..].to_vec(),
            triangles: FACES[4..].iter().map(|f| f.map(|i| i - 4)).collect(),
        },
    ]
}

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = format!(
            "{stamp}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(format!(
            "nodes-cg-cross-format-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn check_obj(path: &Path) {
    let text = fs::read_to_string(path).unwrap();
    let mut vertices = Vec::<[f64; 3]>::new();
    let mut faces = Vec::<[u32; 3]>::new();
    let mut objects = Vec::new();
    for line in text.lines() {
        let words: Vec<_> = line.split_whitespace().collect();
        match words.as_slice() {
            [] | ["#", ..] => {}
            ["o", name] => objects.push(*name),
            ["v", x, y, z] => {
                vertices.push([x.parse().unwrap(), y.parse().unwrap(), z.parse().unwrap()]);
            }
            ["f", a, b, c] => {
                // Only one-based position indices are advertised on this baseline.
                faces.push([a, b, c].map(|s| {
                    s.parse::<u32>()
                        .unwrap()
                        .checked_sub(1)
                        .expect("OBJ indices start at one")
                }));
            }
            _ => panic!("unexpected OBJ record on geometry-only baseline: {line}"),
        }
    }
    assert_eq!(objects, ["NODES_1", "NODES_2"]);
    assert_eq!(vertices, VERTICES);
    assert_eq!(faces, FACES);
}

fn check_ply(path: &Path, colored: bool) {
    let bytes = fs::read(path).unwrap();
    let marker = b"end_header\n";
    let end = bytes
        .windows(marker.len())
        .position(|w| w == marker)
        .expect("PLY header terminator")
        + marker.len();
    let header = std::str::from_utf8(&bytes[..end]).unwrap();
    let color_properties = if colored {
        "property uchar red\nproperty uchar green\nproperty uchar blue\n"
    } else {
        ""
    };
    let expected = format!(
        "ply\nformat binary_little_endian 1.0\ncomment NODES; units: millimeters\n\
         element vertex 8\nproperty double x\nproperty double y\nproperty double z\n\
         {color_properties}element face 8\nproperty list uchar uint vertex_indices\nend_header\n"
    );
    assert_eq!(header, expected);
    let stride = if colored { 27 } else { 24 };
    let vertex_bytes = VERTICES.len() * stride;
    let payload = &bytes[end..];
    assert_eq!(payload.len(), vertex_bytes + FACES.len() * 13);
    let (vertex_data, face_data) = payload.split_at(vertex_bytes);
    for (index, (row, expected)) in vertex_data.chunks_exact(stride).zip(VERTICES).enumerate() {
        let xyz: [f64; 3] = std::array::from_fn(|i| {
            f64::from_le_bytes(row[8 * i..8 * (i + 1)].try_into().unwrap())
        });
        assert_eq!(xyz, expected, "vertex {index}");
        if colored {
            assert_eq!(&row[24..27], &COLORS[index / 4]);
        }
    }
    for (row, expected) in face_data.as_chunks::<13>().0.iter().zip(FACES) {
        assert_eq!(row[0], 3, "triangle list count");
        let indices: [u32; 3] = std::array::from_fn(|i| {
            u32::from_le_bytes(row[1 + 4 * i..5 + 4 * i].try_into().unwrap())
        });
        assert_eq!(indices, expected, "global indices and winding");
    }
}

fn export_and_verify(dir: &Path) {
    let bodies = bodies();
    for (name, format, colored) in [
        ("fixture.obj", OutputFormat::Obj, true),
        ("plain.ply", OutputFormat::Ply, false),
        ("colored.ply", OutputFormat::Ply, true),
    ] {
        let path = dir.join(name);
        let summary = write_bodies_colored(format, &path, &bodies, false, colored).unwrap();
        assert_eq!(summary.triangles, 8);
        assert_eq!(summary.files, std::slice::from_ref(&path));
        match format {
            OutputFormat::Obj => check_obj(&path),
            OutputFormat::Ply => check_ply(&path, colored),
            _ => unreachable!(),
        }
    }
    assert_eq!(fs::read_dir(dir).unwrap().count(), 3);
}

#[test]
fn cg_exports_preserve_the_same_positions_indices_and_supported_color() {
    let dir = TempDir::new();
    export_and_verify(&dir.0);
}

// Explicit opt-in, with a new directory only; ordinary CI never leaves files.
#[test]
#[ignore = "manual external-reader fixture generation; requires a new output directory"]
fn emit_cg_fixture_for_external_reader() {
    let dir =
        PathBuf::from(std::env::var_os("NODES_CG_FIXTURE_DIR").expect("set NODES_CG_FIXTURE_DIR"));
    fs::create_dir(&dir).expect("fixture directory must not already exist");
    export_and_verify(&dir);
    let split = write_bodies_colored(
        OutputFormat::Ply,
        &dir.join("分割.ply"),
        &bodies(),
        true,
        true,
    )
    .unwrap();
    assert_eq!(split.triangles, 8);
    assert_eq!(
        split.files,
        [dir.join("分割_01.ply"), dir.join("分割_02.ply")]
    );
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 5);
    println!("CG fixture files: {}", dir.display());
}
