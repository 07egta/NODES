use nodes::model::{Mesh, Tree, Value};
use nodes::persistence;
use nodes::stl_export::{
    ExportOptions, OutputFormat, check_bodies, crc32, encode_3mf, encode_3mf_colored, encode_ply,
    gather_meshes, launch_slicer, numbered_path, prepare_bodies, repair_meshes, slicer_command,
    split_bodies, timestamp_jst, write_bodies,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

// Atomically claim an empty directory. A killed earlier test process may have
// left files under a reused PID; never adopt or delete that directory.
fn claim_directory(root: &Path, prefix: &str, serial: &AtomicU64) -> std::io::Result<PathBuf> {
    loop {
        let number = serial.fetch_add(1, Ordering::Relaxed);
        let path = root.join(format!("{prefix}-{}-{number}", std::process::id()));
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        Self(
            claim_directory(&std::env::temp_dir(), "morphlet-stl-test", &NEXT_DIR)
                .expect("claim an empty test directory"),
        )
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn temporary_directory_claim_skips_stale_data_and_is_safe_under_contention() {
    let parent = TempDir::new();
    let stale = parent.0.join(format!("collision-{}-0", std::process::id()));
    fs::create_dir(&stale).unwrap();
    fs::write(stale.join("sentinel"), b"keep").unwrap();

    // Separate counters emulate independent allocators trying the same names.
    let gate = std::sync::Barrier::new(8);
    let claimed = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..8)
            .map(|_| {
                let root = &parent.0;
                let gate = &gate;
                scope.spawn(move || {
                    let serial = AtomicU64::new(0);
                    gate.wait();
                    TempDir(claim_directory(root, "collision", &serial).unwrap())
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect::<Vec<_>>()
    });
    let paths: std::collections::BTreeSet<_> = claimed.iter().map(|dir| dir.0.clone()).collect();
    assert_eq!(paths.len(), 8);
    assert!(!paths.contains(&stale));
    for dir in &claimed {
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
    }
    drop(claimed);
    assert_eq!(fs::read(stale.join("sentinel")).unwrap(), b"keep");
    assert_eq!(fs::read_dir(&parent.0).unwrap().count(), 1);
}

/// Unit cube with outward-facing counter-clockwise triangles (closed, volume 1).
fn cube() -> Mesh {
    Mesh {
        vertices: vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [1., 1., 0.],
            [0., 1., 0.],
            [0., 0., 1.],
            [1., 0., 1.],
            [1., 1., 1.],
            [0., 1., 1.],
        ],
        triangles: vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
            [1, 2, 6],
            [1, 6, 5],
        ],
    }
}

fn tree(mesh: Mesh) -> Tree {
    Tree::single(Value::Mesh(Arc::new(mesh)))
}

fn stats_of(mesh: &Mesh) -> persistence::ExportReport {
    persistence::mesh_stats(&[tree(mesh.clone())]).unwrap()
}

fn bounds_of(mesh: &Mesh) -> ([f64; 3], [f64; 3]) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in &mesh.vertices {
        for (axis, value) in p.iter().enumerate() {
            lo[axis] = lo[axis].min(*value);
            hi[axis] = hi[axis].max(*value);
        }
    }
    (lo, hi)
}

#[test]
fn binary_stl_has_correct_header_count_and_size() {
    let dir = TempDir::new();
    let path = dir.file("cube.stl");
    let summary = write_bodies(OutputFormat::StlBinary, &path, &[cube()], false).unwrap();
    assert_eq!(summary.triangles, 12);
    let bytes = fs::read(&path).unwrap();
    assert_eq!(bytes.len(), 84 + 50 * 12);
    assert_eq!(
        u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]),
        12
    );
    assert!(bytes[..80].starts_with(b"NODES binary STL"));
}

#[test]
fn ascii_stl_parses_back_to_the_same_triangles() {
    let dir = TempDir::new();
    let path = dir.file("cube_ascii.stl");
    write_bodies(OutputFormat::StlAscii, &path, &[cube()], false).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("solid "));
    assert!(text.trim_end().ends_with("endsolid NODES"));
    assert_eq!(text.matches("facet normal").count(), 12);
    assert_eq!(text.matches("vertex ").count(), 36);
}

#[test]
fn scale_and_bed_placement_are_applied_in_order() {
    let options = ExportOptions {
        scale: 10.0,
        place_on_bed: true,
        center_xy: true,
        ..ExportOptions::default()
    };
    let bodies = prepare_bodies(&[cube()], &options).unwrap();
    let (lo, hi) = bounds_of(&bodies[0]);
    assert!((lo[2]).abs() < 1e-9, "lowest point must sit on the bed");
    assert!((hi[2] - 10.0).abs() < 1e-9);
    assert!((lo[0] + 5.0).abs() < 1e-9 && (hi[0] - 5.0).abs() < 1e-9);
    assert!((lo[1] + 5.0).abs() < 1e-9 && (hi[1] - 5.0).abs() < 1e-9);

    let as_modelled = ExportOptions {
        scale: 2.0,
        place_on_bed: false,
        ..ExportOptions::default()
    };
    let kept = prepare_bodies(&[cube()], &as_modelled).unwrap();
    let (lo, hi) = bounds_of(&kept[0]);
    assert!(lo.iter().all(|v| v.abs() < 1e-9));
    assert!((hi[0] - 2.0).abs() < 1e-9);
}

#[test]
fn repair_fixes_a_flipped_face() {
    let mut mesh = cube();
    mesh.triangles[4].swap(1, 2);
    assert!(stats_of(&mesh).inconsistent_edges > 0);
    let (repaired, report) = repair_meshes(&[mesh]).unwrap();
    assert!(report.changed());
    let after = stats_of(&repaired[0]);
    assert_eq!(after.inconsistent_edges, 0);
    assert_eq!(after.open_edges, 0);
    assert!(
        after.signed_volume_mm3 > 0.9,
        "outward orientation expected"
    );
}

#[test]
fn repair_fills_a_missing_triangle_hole() {
    let mut mesh = cube();
    mesh.triangles.remove(0);
    assert!(stats_of(&mesh).open_edges > 0);
    let (repaired, report) = repair_meshes(&[mesh]).unwrap();
    assert_eq!(report.filled_holes, 1);
    assert_eq!(repaired[0].triangles.len(), 12);
    assert_eq!(
        repaired[0].vertices.len(),
        8,
        "repair must preserve the original vertices"
    );
    assert_eq!(report.added_triangles, 1);
    let after = stats_of(&repaired[0]);
    assert_eq!(after.open_edges, 0);
    assert_eq!(after.inconsistent_edges, 0);
}

#[test]
fn split_bodies_counts_disconnected_parts() {
    let mut two = cube();
    let offset = two.vertices.len() as u32;
    let mut far = cube();
    for p in &mut far.vertices {
        p[0] += 10.0;
    }
    two.vertices.extend(far.vertices.iter().copied());
    two.triangles.extend(
        far.triangles
            .iter()
            .map(|t| [t[0] + offset, t[1] + offset, t[2] + offset]),
    );
    let parts = split_bodies(&two);
    assert_eq!(parts.len(), 2);
    assert!(parts.iter().all(|p| p.triangles.len() == 12));
    let (_, stats) = check_bodies(&parts, 256.0).unwrap();
    assert_eq!(stats.bodies, 2);
}

#[test]
fn check_flags_oversize_and_tiny_models() {
    let (checks, _) = check_bodies(&[cube()], 0.5).unwrap();
    assert!(
        checks
            .iter()
            .any(|c| c.level == nodes::stl_export::Level::Error)
    );
    let mut tiny = cube();
    for p in &mut tiny.vertices {
        for v in p.iter_mut() {
            *v *= 0.01;
        }
    }
    let (checks, _) = check_bodies(&[tiny], 256.0).unwrap();
    assert!(
        checks
            .iter()
            .any(|c| c.level == nodes::stl_export::Level::Warn)
    );
}

#[test]
fn gather_counts_non_mesh_values_as_skipped() {
    let trees = vec![tree(cube()), Tree::single(Value::Number(3.0))];
    let (meshes, skipped) = gather_meshes(&trees).unwrap();
    assert_eq!(meshes.len(), 1);
    assert_eq!(skipped, 1);
}

#[test]
fn file_names_and_split_numbering() {
    assert_eq!(timestamp_jst(UNIX_EPOCH), "19700101-0900");
    assert_eq!(
        numbered_path(Path::new("out/vase.stl"), 2, 3),
        PathBuf::from("out/vase_02.stl")
    );
    assert_eq!(
        numbered_path(Path::new("out/vase.stl"), 1, 1),
        PathBuf::from("out/vase.stl")
    );
}

#[test]
fn crc32_matches_the_standard_check_value() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}

fn read_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}
fn read_u16(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

#[test]
fn threemf_zip_has_valid_local_headers_and_mm_units() {
    let bytes = encode_3mf(&[cube()]).unwrap();
    assert_eq!(&bytes[..4], &[0x50, 0x4b, 0x03, 0x04]);

    // Walk the local headers: name, stored size and CRC must agree with the data.
    let mut at = 0usize;
    let mut names = Vec::new();
    let mut model_xml = Vec::new();
    while at + 4 <= bytes.len() && read_u32(&bytes, at) == 0x0403_4b50 {
        let crc = read_u32(&bytes, at + 14);
        let size = read_u32(&bytes, at + 22) as usize;
        let name_len = read_u16(&bytes, at + 26) as usize;
        let start = at + 30;
        let name = String::from_utf8(bytes[start..start + name_len].to_vec()).unwrap();
        let data_start = start + name_len;
        let data = &bytes[data_start..data_start + size];
        assert_eq!(crc32(data), crc, "CRC mismatch in {name}");
        if name == "3D/3dmodel.model" {
            model_xml = data.to_vec();
        }
        names.push(name);
        at = data_start + size;
    }
    assert_eq!(
        names,
        vec!["[Content_Types].xml", "_rels/.rels", "3D/3dmodel.model"]
    );
    let xml = String::from_utf8(model_xml).unwrap();
    assert!(xml.contains("unit=\"millimeter\""));
    assert_eq!(xml.matches("<object ").count(), 1, "single object expected");
    assert!(
        read_u32(&bytes, at) == 0x0201_4b50,
        "central directory follows"
    );
}

#[test]
fn slicer_is_started_directly_without_a_shell() {
    let exe = Path::new(r"C:\Program Files\Bambu Studio\bambu-studio.exe");
    let file = Path::new(r"C:\作品データ\日本語の花器 20261126-2130.stl");
    let command = slicer_command(exe, file);
    assert_eq!(command.get_program(), exe.as_os_str());
    let args: Vec<_> = command.get_args().collect();
    assert_eq!(args, vec![file.as_os_str()]);
    let program = command.get_program().to_string_lossy().to_lowercase();
    assert!(!program.ends_with("cmd.exe") && !program.ends_with("sh"));
}

#[test]
fn missing_export_is_rejected_before_starting_a_slicer() {
    let dir = TempDir::new();
    // A regular file passes the program-path preflight, but cannot be run.
    let exe = dir.file("stand-in.exe");
    fs::write(&exe, b"not an executable").unwrap();
    let missing = dir.file("削除した作品.stl");
    let directory = dir.file("作品名のフォルダー.3mf");
    fs::create_dir(&directory).unwrap();
    for path in [missing, directory] {
        let error = launch_slicer(&exe, &path).unwrap_err();
        assert!(
            error.starts_with("書き出したファイルが見つかりません"),
            "{error}"
        );
    }
}

#[test]
fn options_reject_bad_scale() {
    let bad = ExportOptions {
        scale: f64::NAN,
        ..ExportOptions::default()
    };
    assert!(prepare_bodies(&[cube()], &bad).is_err());
}

#[test]
fn colored_threemf_names_objects_and_lists_one_color_per_body() {
    let mut second = cube();
    for v in &mut second.vertices {
        v[0] += 50.0;
    }
    let bytes = encode_3mf_colored(&[cube(), second]).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("<basematerials id=\"3\">"));
    assert_eq!(text.matches("<base ").count(), 2);
    assert!(text.contains("displaycolor=\"#E64B35\""));
    assert!(text.contains("pid=\"3\" pindex=\"0\""));
    assert!(text.contains("pid=\"3\" pindex=\"1\""));
    // The plain writer is unchanged: no colours, no names.
    let plain = encode_3mf(&[cube()]).unwrap();
    assert!(!String::from_utf8_lossy(&plain).contains("basematerials"));
}

#[test]
fn ply_header_counts_and_binary_size_agree() {
    let body = cube();
    let (v, f) = (body.vertices.len(), body.triangles.len());
    let plain = encode_ply(std::slice::from_ref(&body), false).unwrap();
    let end = b"end_header\n";
    let at = plain.windows(end.len()).position(|w| w == end).unwrap() + end.len();
    let header = String::from_utf8(plain[..at].to_vec()).unwrap();
    assert!(header.starts_with("ply\nformat binary_little_endian 1.0\n"));
    assert!(header.contains(&format!("element vertex {v}\n")));
    assert!(header.contains(&format!("element face {f}\n")));
    assert!(!header.contains("red"));
    assert_eq!(plain.len() - at, v * 24 + f * 13);
    let colored = encode_ply(std::slice::from_ref(&body), true).unwrap();
    assert!(String::from_utf8_lossy(&colored).contains("property uchar red"));
    assert!(colored.len() > plain.len());
}

#[test]
fn ply_rejects_non_finite_coordinates() {
    let mut body = cube();
    body.vertices[0][1] = f64::INFINITY;
    assert!(encode_ply(&[body], false).is_err());
}

#[cfg(test)]
mod ply_indexed_precision {
    use nodes::model::Mesh;
    use nodes::stl_export::{OutputFormat, encode_ply, numbered_path, write_bodies_colored};
    use std::{fs, path::PathBuf, sync::atomic::AtomicU64};

    static SERIAL: AtomicU64 = AtomicU64::new(0);
    struct Temporary(PathBuf);
    impl Temporary {
        fn new() -> Self {
            Self(
                super::claim_directory(&std::env::temp_dir(), "nodes-indexed-ply", &SERIAL)
                    .expect("claim an empty PLY test directory"),
            )
        }
    }
    impl Drop for Temporary {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sliver() -> Mesh {
        // Both X coordinates in the same 1e-6 mm weld bucket, but the long face has area 2e-6 mm².
        Mesh {
            vertices: vec![[1e-7, 0., 0.], [2e-7, 0., 0.], [0., 40., 0.]],
            triangles: vec![[0, 1, 2]],
        }
    }

    fn check_payload(bytes: &[u8], mesh: &Mesh, rgb: bool) {
        let end = b"end_header\n";
        let offset = bytes.windows(end.len()).position(|w| w == end).unwrap() + end.len();
        let header = std::str::from_utf8(&bytes[..offset]).unwrap();
        assert!(header.contains("property double x\n") && header.contains("element face 1\n"));
        let vertex_size = 24 + if rgb { 3 } else { 0 };
        assert_eq!(bytes.len(), offset + vertex_size * 3 + 13);
        for (record, expected) in bytes[offset..]
            .chunks_exact(vertex_size)
            .take(3)
            .zip(&mesh.vertices)
        {
            for (part, x) in record[..24].as_chunks::<8>().0.iter().zip(expected) {
                assert_eq!(u64::from_le_bytes(*part), x.to_bits());
            }
        }
        let face = &bytes[offset + vertex_size * 3..];
        assert_eq!(face[0], 3);
        let corners: Vec<_> = face[1..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|i| u32::from_le_bytes(*i))
            .collect();
        assert_eq!(corners, [0, 1, 2]);
    }

    #[test]
    fn f64_ply_preserves_distinct_close_vertices_and_original_winding() {
        let mesh = sliver();
        let bytes = encode_ply(std::slice::from_ref(&mesh), false).unwrap();
        check_payload(&bytes, &mesh, false);
    }

    #[test]
    fn colored_split_ply_emits_both_bodies_with_their_exact_f64_coordinates() {
        let first = sliver();
        let mut second = sliver();
        for xyz in &mut second.vertices {
            xyz[2] = 20.;
        }
        let temporary = Temporary::new();
        let base = temporary.0.join("slivers.ply");
        let summary = write_bodies_colored(
            OutputFormat::Ply,
            &base,
            &[first.clone(), second.clone()],
            true,
            true,
        )
        .unwrap();
        assert_eq!(summary.triangles, 2);
        assert_eq!(
            summary.files,
            [numbered_path(&base, 1, 2), numbered_path(&base, 2, 2)]
        );
        for (path, mesh) in summary.files.iter().zip([&first, &second]) {
            check_payload(&fs::read(path).unwrap(), mesh, true);
        }
    }

    #[test]
    fn truly_degenerate_or_invalid_ply_is_still_refused() {
        let mut mesh = sliver();
        mesh.vertices[1] = mesh.vertices[0];
        assert!(encode_ply(&[mesh.clone()], false).is_err());
        mesh.vertices[1][0] = 1.;
        mesh.triangles[0][1] = 0;
        assert!(encode_ply(&[mesh.clone()], false).is_err());
        mesh.triangles[0][1] = 3;
        assert!(encode_ply(&[mesh.clone()], false).is_err());
        mesh.triangles[0][1] = 1;
        mesh.vertices[1][0] = f64::INFINITY;
        assert!(encode_ply(&[mesh], false).is_err());
    }

    #[test]
    fn stl_still_enforces_its_welded_print_precision() {
        let temporary = Temporary::new();
        let path = temporary.0.join("sliver.stl");
        for format in [OutputFormat::StlBinary, OutputFormat::StlAscii] {
            assert!(write_bodies_colored(format, &path, &[sliver()], false, false).is_err());
            assert!(!path.exists());
        }
    }
}
