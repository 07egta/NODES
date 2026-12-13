use nodes::model::{Mesh, Tree, Value};
use nodes::persistence;
use nodes::stl_export::{
    ExportOptions, OutputFormat, check_bodies, check_report_json, check_report_text, crc32,
    encode_3mf, encode_3mf_colored, encode_ply, gather_meshes, launch_slicer, numbered_path,
    prepare_bodies, repair_meshes, slicer_command, split_bodies, timestamp_jst, write_bodies,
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
fn per_axis_scale_changes_only_its_own_axis() {
    let options = ExportOptions {
        axis_scale: [1.01, 1.0, 1.0],
        place_on_bed: false,
        ..ExportOptions::default()
    };
    let bodies = prepare_bodies(&[cube()], &options).unwrap();
    let (lo, hi) = bounds_of(&bodies[0]);
    assert!((hi[0] - lo[0] - 1.01).abs() < 1e-9, "X grows by 1.01");
    assert!((hi[1] - lo[1] - 1.0).abs() < 1e-9, "Y is unchanged");
    assert!((hi[2] - lo[2] - 1.0).abs() < 1e-9, "Z is unchanged");

    let bad = ExportOptions {
        axis_scale: [1.0, f64::INFINITY, 1.0],
        ..ExportOptions::default()
    };
    assert!(prepare_bodies(&[cube()], &bad).is_err());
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

#[test]
fn print_report_text_and_json_carry_the_same_checks() {
    let (checks, stats) = check_bodies(&[cube()], 256.0).unwrap();
    let text = check_report_text(&checks, &stats);
    let json = check_report_json(&checks, &stats);
    assert!(text.starts_with("造形前チェックレポート\n"));
    assert!(text.contains(&format!("部品数: {}", stats.bodies)));
    let items = json["checks"].as_array().unwrap();
    assert_eq!(items.len(), checks.len());
    for (item, row) in checks.iter().zip(items) {
        assert_eq!(row["title"], item.title);
        assert_eq!(row["detail"], item.detail.as_str());
        assert!(text.contains(&format!("{}: {}", item.title, item.detail)));
    }
    assert_eq!(json["stats"]["triangles"], stats.triangles);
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

#[cfg(test)]
mod threemf_split_palette {
    use nodes::import::parse_3mf;
    use nodes::model::Mesh;
    use nodes::stl_export::{
        BODY_PALETTE, OutputFormat, encode_3mf, encode_3mf_colored, write_bodies_colored,
    };
    use std::{
        collections::BTreeMap,
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };
    use xml::reader::{EventReader, XmlEvent};

    static SERIAL: AtomicU64 = AtomicU64::new(0);

    struct Temporary(PathBuf);
    impl Temporary {
        fn new() -> Self {
            let id = SERIAL.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("nodes-3mf-palette-{}-{id}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temporary {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn tetra(offset: f64) -> Mesh {
        Mesh {
            vertices: vec![
                [offset, 0., 0.],
                [offset + 2., 0., 0.],
                [offset, 3., 0.],
                [offset, 0., 4.],
            ],
            triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        }
    }

    /// The production writer emits standard ZIP storage. Find only its model part.
    fn model_part(zip: &[u8]) -> &[u8] {
        let word = |p| u16::from_le_bytes(zip[p..p + 2].try_into().unwrap()) as usize;
        let dword = |p| u32::from_le_bytes(zip[p..p + 4].try_into().unwrap()) as usize;
        let mut current = 0;
        while dword(current) == 0x04034b50 {
            assert_eq!(word(current + 8), 0);
            let name = current + 30;
            let end_name = name + word(current + 26);
            let data = end_name + word(current + 28);
            let end_data = data + dword(current + 18);
            if &zip[name..end_name] == b"3D/3dmodel.model" {
                return &zip[data..end_data];
            }
            current = end_data;
        }
        panic!("no model part");
    }

    /// Decode the actual base-material references on build objects, not just color strings.
    fn used_colors(zip: &[u8]) -> Vec<String> {
        let mut materials: BTreeMap<u32, Vec<String>> = BTreeMap::new();
        let mut objects = BTreeMap::<u32, (u32, usize)>::new();
        let mut group = None;
        let mut order = Vec::<u32>::new();
        for event in EventReader::new(model_part(zip)) {
            match event.unwrap() {
                XmlEvent::StartElement {
                    name, attributes, ..
                } => {
                    let attr = |key: &str| {
                        attributes
                            .iter()
                            .find(|a| a.name.local_name == key)
                            .unwrap()
                            .value
                            .as_str()
                    };
                    match name.local_name.as_str() {
                        "basematerials" => {
                            let id = attr("id").parse().unwrap();
                            group = Some(id);
                            assert!(materials.insert(id, Vec::new()).is_none());
                        }
                        "base" => materials
                            .get_mut(&group.unwrap())
                            .unwrap()
                            .push(attr("displaycolor").to_owned()),
                        "object" => {
                            let id = attr("id").parse().unwrap();
                            let material = attr("pid").parse().unwrap();
                            let slot = attr("pindex").parse().unwrap();
                            assert_ne!(id, material);
                            assert!(objects.insert(id, (material, slot)).is_none());
                        }
                        "item" => order.push(attr("objectid").parse().unwrap()),
                        _ => {}
                    }
                }
                XmlEvent::EndElement { name } if name.local_name == "basematerials" => group = None,
                _ => {}
            }
        }
        order
            .into_iter()
            .map(|id| {
                let (group, slot) = objects[&id];
                materials[&group][slot].clone()
            })
            .collect()
    }

    #[test]
    fn split_preserves_each_combined_3mf_color_and_exact_mesh() {
        let temp = Temporary::new();
        let bodies: Vec<_> = (0..10).map(|n| tetra(f64::from(n) * 10.)).collect();
        let expected_color: Vec<_> = (0..bodies.len())
            .map(|n| {
                let [r, g, b] = BODY_PALETTE[n % BODY_PALETTE.len()];
                format!("#{r:02X}{g:02X}{b:02X}")
            })
            .collect();
        let combined = encode_3mf_colored(&bodies).unwrap();
        assert_eq!(used_colors(&combined), expected_color);
        let written = write_bodies_colored(
            OutputFormat::ThreeMf,
            &temp.0.join("split.3mf"),
            &bodies,
            true,
            true,
        )
        .unwrap();
        assert_eq!(written.triangles, 4 * bodies.len());
        assert_eq!(written.files.len(), bodies.len());
        let mut split_colors = Vec::new();
        for (i, path) in written.files.iter().enumerate() {
            let bytes = fs::read(path).unwrap();
            let colors = used_colors(&bytes);
            assert_eq!(colors.len(), 1);
            split_colors.extend(colors);
            let mesh = parse_3mf(&bytes, &|| false).unwrap();
            assert_eq!(mesh.vertices, bodies[i].vertices);
            assert_eq!(mesh.triangles, bodies[i].triangles);
        }
        eprintln!("combined={expected_color:?} split={split_colors:?}");
        assert_eq!(split_colors, expected_color);
    }

    #[test]
    fn uncolored_3mf_stays_identical_in_a_split() {
        let temp = Temporary::new();
        let bodies = [tetra(0.), tetra(20.)];
        let written = write_bodies_colored(
            OutputFormat::ThreeMf,
            &temp.0.join("plain.3mf"),
            &bodies,
            true,
            false,
        )
        .unwrap();
        assert_eq!(written.files.len(), 2);
        for (path, body) in written.files.iter().zip(&bodies) {
            let expected = encode_3mf(std::slice::from_ref(body)).unwrap();
            assert_eq!(fs::read(path).unwrap(), expected);
        }
    }
}

#[cfg(test)]
mod print_export_face_bounds {
    //! A mesh may have storage vertices that no printable triangle references.
    use nodes::model::Mesh;
    use nodes::stl_export::{
        ExportOptions, Level, OutputFormat, check_bodies, prepare_bodies, write_bodies,
    };
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    static SERIAL: AtomicU64 = AtomicU64::new(0);

    struct Temporary(PathBuf);
    impl Temporary {
        fn new() -> Self {
            let id = SERIAL.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("nodes-face-bounds-{}-{id}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temporary {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn mesh_with_unused_vertex() -> Mesh {
        Mesh {
            // The four referenced points make a positive, closed tetrahedron.
            vertices: vec![
                [0., 0., 4.],
                [2., 0., 4.],
                [0., 3., 4.],
                [0., 0., 9.],
                [100., -120., -50.],
            ],
            triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        }
    }

    #[test]
    fn binary_stl_bed_placement_uses_the_triangles_actually_written() {
        let source = mesh_with_unused_vertex();
        let options = ExportOptions::default();
        let prepared = prepare_bodies(std::slice::from_ref(&source), &options).unwrap();
        let tmp = Temporary::new();
        let path = tmp.0.join("part.stl");
        write_bodies(OutputFormat::StlBinary, &path, &prepared, false).unwrap();
        let bytes = fs::read(path).unwrap();
        let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap());
        assert_eq!(count, 4);
        assert_eq!(bytes.len(), 84 + 50 * count as usize);
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for tri in bytes[84..].chunks_exact(50) {
            for corner in tri[12..48].chunks_exact(12) {
                for (axis, coordinate) in corner.chunks_exact(4).enumerate() {
                    let v = f32::from_le_bytes(coordinate.try_into().unwrap());
                    lo[axis] = lo[axis].min(v);
                    hi[axis] = hi[axis].max(v);
                }
            }
        }
        eprintln!("serialized faces min={lo:?} max={hi:?}");
        assert_eq!(lo, [-1.0, -1.5, 0.0]);
        assert_eq!(hi, [1.0, 1.5, 5.0]);
        assert_eq!(prepared[0].triangles, source.triangles);
        assert_eq!(prepared[0].vertices.len(), source.vertices.len());
        assert_eq!(source.vertices[4], [100., -120., -50.]);
    }

    #[test]
    fn suggested_bed_size_excludes_unreferenced_vertices() {
        let source = mesh_with_unused_vertex();
        let (checks, stats) = check_bodies(&[source], 20.0).unwrap();
        eprintln!("surface footprint={:?}", stats.size_mm);
        assert_eq!(stats.size_mm, [2., 3., 5.]);
        assert!(
            !checks.iter().any(|check| check.level == Level::Error),
            "{checks:?}"
        );
    }

    #[test]
    fn no_bed_option_keeps_the_existing_scale_only_semantics() {
        let source = mesh_with_unused_vertex();
        let options = ExportOptions {
            scale: 2.,
            place_on_bed: false,
            ..ExportOptions::default()
        };
        let prepared = prepare_bodies(&[source], &options).unwrap();
        assert_eq!(prepared[0].vertices[0], [0., 0., 8.]);
        assert_eq!(prepared[0].vertices[4], [200., -240., -100.]);
    }

    #[test]
    fn ignoring_unused_vertices_for_bounds_does_not_bypass_export_validation() {
        let mut bad_index = mesh_with_unused_vertex();
        bad_index.triangles[0][0] = 21;
        assert!(check_bodies(&[bad_index], 20.).is_err());
        let mut nonfinite = mesh_with_unused_vertex();
        nonfinite.vertices[4][0] = f64::NAN;
        assert!(check_bodies(&[nonfinite], 20.).is_err());
    }
}
