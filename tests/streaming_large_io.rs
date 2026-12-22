//! Independent contracts for bounded inspection and ordinary v1 streaming.
use nodes::model::{Graph, NodeKind};
use nodes::persistence::streaming::{self, IoBudget, Phase, RawStlSummary, RawXyzSummary};
use nodes::persistence::{self, Project};
use std::cell::{Cell, RefCell};
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

static NEXT: AtomicU64 = AtomicU64::new(0);
const SAMPLES: usize = 9;
const FIXED_PROJECT: &str = r#"{"schema_version":1,"name":"fixed","graph":{"nodes":[{"id":0,"kind":"number","name":"number","position":[0,0],"params":{"value":1.0},"inputs":{},"preview":false,"baked":{"data":{"branches":[{"path":[0],"items":[{"type":"number","value":2.0}]}]}}}],"next_id":1}}"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nodes-streaming-contract-{}-{n}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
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

fn never() -> bool {
    false
}

fn quiet(_: streaming::Progress) {}

fn budget(chunk: usize) -> IoBudget {
    IoBudget::new(chunk, 512 * 1024 * 1024).unwrap()
}

fn project(nodes: usize) -> Project {
    let mut graph = Graph::default();
    for i in 0..nodes {
        let previous = graph.nodes.last().map(|node| node.id);
        graph
            .add(
                if i.is_multiple_of(2) {
                    NodeKind::Number
                } else {
                    NodeKind::Add
                },
                [(i % 100) as f32 * 150., (i / 100) as f32 * 100.],
            )
            .unwrap();
        let node = graph.nodes.last_mut().unwrap();
        node.name = format!("数値 {i}");
        if !i.is_multiple_of(2) {
            // The authored fixture is validated by the production save boundary.
            node.inputs.insert("a".into(), previous.unwrap());
        }
    }
    Project::new("ストリーミング試験", graph)
}

fn write_stl(path: &Path, count: u32) {
    let mut file = BufWriter::new(File::create(path).unwrap());
    let mut header = [0u8; 80];
    header[..5].copy_from_slice(b"solid");
    file.write_all(&header).unwrap();
    file.write_all(&count.to_le_bytes()).unwrap();
    for i in 0..count {
        let x = (i % 1024) as f32;
        let mut record = [0u8; 50];
        let coordinates = [x, 0., 0., x + 1., 0., 0., x, 1., 1.];
        for (index, coordinate) in coordinates.into_iter().enumerate() {
            let offset = 12 + 4 * index;
            record[offset..offset + 4].copy_from_slice(&coordinate.to_le_bytes());
        }
        file.write_all(&record).unwrap();
    }
    file.flush().unwrap();
}

fn write_xyz(path: &Path, count: usize) {
    let mut file = BufWriter::new(File::create(path).unwrap());
    for i in 0..count {
        writeln!(file, "{} {} -3.125", i % 1024, i % 16).unwrap();
    }
    file.flush().unwrap();
}

#[test]
fn ordinary_project_bytes_roundtrip_and_stock_parity() {
    let dir = TempDir::new();
    let path = dir.file("作品.morph");
    let authored = project(1000);
    let expected = persistence::encode_normal_copy(&authored).unwrap();
    streaming::save_project(&path, &authored, budget(50), &never, &quiet).unwrap();
    assert_eq!(fs::read(&path).unwrap(), expected);
    let actual = streaming::load_project(&path, budget(53), &never, &quiet).unwrap();
    assert_eq!(actual, persistence::load(&path).unwrap());
    assert!(persistence::same_parameter_bits(
        &actual.graph,
        &authored.graph
    ));

    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut checked = 0;
    for entry in fs::read_dir(examples).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|s| s.to_str()) == Some("morph") {
            let reference = persistence::load(&path);
            let candidate = streaming::load_project(&path, budget(127), &never, &quiet);
            match (reference, candidate) {
                (Ok(a), Ok(b)) => {
                    assert_eq!(a, b, "{}", path.display());
                    assert!(persistence::same_parameter_bits(&a.graph, &b.graph));
                    checked += 1;
                }
                (Err(_), Err(_)) => {}
                other => panic!("acceptance mismatch for {}: {other:?}", path.display()),
            }
        }
    }
    assert!(checked > 0);
}

#[test]
fn malformed_and_future_project_never_publish() {
    let dir = TempDir::new();
    let path = dir.file("bad.morph");
    let original = persistence::encode_normal_copy(&project(2)).unwrap();
    let mut extra = original.clone();
    extra.extend_from_slice(b"{}");
    for bad in [
        Vec::new(),
        b"{\"schema_version\":2}".to_vec(),
        b"{\"schema_version\":1,\"schema_version\":1}".to_vec(),
        original[..original.len() / 2].to_vec(),
        extra,
    ] {
        fs::write(&path, bad).unwrap();
        assert!(persistence::load(&path).is_err());
        assert!(streaming::load_project(&path, budget(64), &never, &quiet).is_err());
    }
    // A future format keeps its version diagnosis even with duplicate members.
    for future in [
        b"{\"schema_version\":2}".as_slice(),
        b"{\"schema_version\":2,\"extra\":1,\"extra\":2}".as_slice(),
    ] {
        fs::write(&path, future).unwrap();
        let expected = persistence::load(&path).unwrap_err();
        assert!(expected.contains("形式 v2"), "{expected}");
        assert_eq!(
            streaming::load_project(&path, budget(64), &never, &quiet).unwrap_err(),
            expected
        );
    }
    fs::write(&path, original).unwrap();
    assert!(streaming::load_project(&path, IoBudget::new(50, 1).unwrap(), &never, &quiet).is_err());
    let stop = Cell::new(false);
    assert!(
        streaming::load_project(&path, budget(50), &|| stop.get(), &|p| {
            if p.bytes > 0 {
                stop.set(true);
            }
        })
        .is_err()
    );
}

#[test]
fn duplicate_json_members_are_rejected_without_rewriting_source() {
    let dir = TempDir::new();
    let path = dir.file("duplicate.morph");
    let duplicate = FIXED_PROJECT.replace("\"value\":2.0", "\"value\":2.0,\"value\":3.0");
    assert_ne!(duplicate.as_str(), FIXED_PROJECT);
    fs::write(&path, &duplicate).unwrap();
    let error = streaming::load_project(&path, budget(64), &never, &quiet).unwrap_err();
    assert!(
        error.contains("作品のJSONを安全に読み込めません"),
        "{error}"
    );
    assert!(error.contains("duplicate JSON object member"), "{error}");
    assert_eq!(fs::read(&path).unwrap(), duplicate.as_bytes());

    fs::write(&path, FIXED_PROJECT).unwrap();
    let actual = streaming::load_project(&path, budget(64), &never, &quiet).unwrap();
    assert_eq!(actual, persistence::load(&path).unwrap());
    assert_eq!(fs::read(&path).unwrap(), FIXED_PROJECT.as_bytes());
}

#[test]
fn duplicate_json_members_keep_typed_details_and_escaped_keys() {
    let dir = TempDir::new();
    let path = dir.file("duplicate-detail.morph");
    let cases: [(&str, String, &[&str]); 5] = [
        (
            "duplicate field",
            FIXED_PROJECT.replace("\"id\":0", "\"id\":0,\"id\":0"),
            &["duplicate field `id`"],
        ),
        (
            "duplicate node map key",
            FIXED_PROJECT.replace(
                "\"params\":{\"value\":1.0}",
                "\"params\":{\"value\":1.0,\"value\":2.0}",
            ),
            &["duplicate node map key: value"],
        ),
        (
            "escaped key",
            FIXED_PROJECT.replace("\"value\":2.0", "\"value\":2.0,\"\\u0076alue\":3.0"),
            &[],
        ),
        (
            "unicode key in nested array",
            FIXED_PROJECT.replace(
                "{\"type\":\"number\",\"value\":2.0}",
                "{\"type\":\"number\",\"value\":2.0,\"名前\":1,\"\\u540d\\u524d\":2}",
            ),
            &[],
        ),
        (
            "duplicate in deeply nested arrays",
            FIXED_PROJECT.replace(
                "\"data\":{\"branches\"",
                "\"data\":{\"extra\":[[[{\"k\":1,\"k\":2}]]],\"branches\"",
            ),
            &[],
        ),
    ];
    for (name, duplicate, details) in cases {
        assert_ne!(duplicate.as_str(), FIXED_PROJECT, "{name}");
        fs::write(&path, &duplicate).unwrap();
        let expected = persistence::decode_project(duplicate.as_bytes()).unwrap_err();
        let streaming_error =
            streaming::load_project(&path, budget(64), &never, &quiet).unwrap_err();
        assert_eq!(streaming_error, expected, "{name}");
        assert!(
            streaming_error.contains("作品のJSONを安全に読み込めません"),
            "{name}: {streaming_error}"
        );
        assert!(
            streaming_error.contains("duplicate JSON object member"),
            "{name}: {streaming_error}"
        );
        for detail in details {
            assert!(
                streaming_error.contains(*detail),
                "{name}: {streaming_error}"
            );
        }
        assert_eq!(fs::read(&path).unwrap(), duplicate.as_bytes(), "{name}");
    }
}

#[test]
fn normal_project_load_reports_one_monotonic_read_cycle() {
    let dir = TempDir::new();
    let path = dir.file("progress.morph");
    let authored = project(200);
    let bytes = persistence::encode_normal_copy(&authored).unwrap();
    fs::write(&path, &bytes).unwrap();
    let events = RefCell::new(Vec::new());
    let actual = streaming::load_project(&path, budget(50), &never, &|p| {
        events.borrow_mut().push(p);
    })
    .unwrap();
    assert_eq!(actual, persistence::load(&path).unwrap());
    let events = events.into_inner();
    let total = bytes.len() as u64;
    let reading: Vec<_> = events
        .iter()
        .filter(|p| p.phase == Phase::ReadingProject)
        .collect();
    assert!(reading.len() > 2, "{events:?}");
    assert_eq!(reading.first().unwrap().bytes, 0);
    assert!(reading.iter().all(|p| p.total == Some(total)));
    for pair in reading.windows(2) {
        assert!(pair[1].bytes >= pair[0].bytes, "{events:?}");
    }
    assert_eq!(reading.last().unwrap().bytes, total);
    assert_eq!(
        reading.iter().filter(|p| p.bytes == 0).count(),
        1,
        "reading restarted: {events:?}"
    );
    let validating: Vec<_> = events
        .iter()
        .filter(|p| p.phase == Phase::ValidatingProject)
        .collect();
    assert_eq!(validating.len(), 1, "{events:?}");
    assert_eq!(validating[0].bytes, total);
    assert_eq!(validating[0].total, Some(total));
    let first_validating = events
        .iter()
        .position(|p| p.phase == Phase::ValidatingProject)
        .unwrap();
    assert!(
        events[..first_validating]
            .iter()
            .all(|p| p.phase == Phase::ReadingProject)
    );
    assert!(
        events[first_validating..]
            .iter()
            .all(|p| p.phase == Phase::ValidatingProject)
    );
}

#[test]
fn project_cancel_before_commit_and_byte_cap_keep_old_file() {
    let dir = TempDir::new();
    let path = dir.file("destination.morph");
    persistence::save(&path, &project(2)).unwrap();
    let previous = fs::read(&path).unwrap();
    let new = project(100);
    for phase in [Phase::WritingProject, Phase::Staged] {
        let stop = Cell::new(false);
        let result = streaming::save_project(&path, &new, budget(50), &|| stop.get(), &|p| {
            if p.phase == phase && p.bytes > 0 {
                stop.set(true);
            }
        });
        assert!(result.is_err());
        assert!(stop.get());
        assert_eq!(fs::read(&path).unwrap(), previous);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }
    assert!(
        streaming::save_project(&path, &new, IoBudget::new(50, 100).unwrap(), &never, &quiet,)
            .is_err()
    );
    assert_eq!(fs::read(&path).unwrap(), previous);
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    streaming::save_project(&path, &new, budget(64), &never, &quiet).unwrap();
    assert_eq!(persistence::load(&path).unwrap(), new);
}

#[test]
fn stl_scans_complete_records_and_preserves_original_bytes() {
    let dir = TempDir::new();
    let source = dir.file("source.stl");
    let destination = dir.file("copy.stl");
    write_stl(&source, 20_003);
    for chunk in [50, 51, 127, 65_536] {
        let previous = Cell::new(0);
        let summary = streaming::scan_binary_stl(&source, budget(chunk), &never, &|p| {
            assert_eq!(p.phase, Phase::ScanningBinaryStl);
            assert!(p.bytes >= previous.get());
            assert!(p.bytes <= p.total.unwrap());
            previous.set(p.bytes);
        })
        .unwrap();
        assert_eq!(summary.raw_facets, 20_003);
        assert_eq!(summary.source_bytes, 84 + 20_003 * 50);
        assert_eq!(previous.get(), summary.source_bytes);
        assert_eq!(summary.min, [0., 0., 0.]);
        assert_eq!(summary.max, [1024., 1., 1.]);
        assert!(summary.record_buffer_bytes <= chunk);
    }
    let result =
        streaming::copy_binary_stl(&source, &destination, budget(127), &never, &quiet).unwrap();
    assert_eq!(result.raw_facets, 20_003);
    assert_eq!(fs::read(&source).unwrap(), fs::read(&destination).unwrap());
}

#[test]
fn stl_errors_and_cancellation_never_replace_destination() {
    let dir = TempDir::new();
    let source = dir.file("source.stl");
    let destination = dir.file("destination.stl");
    write_stl(&source, 1000);
    fs::write(&destination, b"old destination").unwrap();
    for phase in [Phase::ScanningBinaryStl, Phase::Staged] {
        let stop = Cell::new(false);
        assert!(
            streaming::copy_binary_stl(&source, &destination, budget(127), &|| stop.get(), &|p| {
                if p.phase == phase && p.bytes > 0 {
                    stop.set(true);
                }
            },)
            .is_err()
        );
        assert!(stop.get());
        assert_eq!(fs::read(&destination).unwrap(), b"old destination");
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
    }
    let valid = fs::read(&source).unwrap();
    let mut invalid = valid.clone();
    invalid[96..100].copy_from_slice(&f32::NAN.to_le_bytes());
    for malformed in [
        valid[..valid.len() - 1].to_vec(),
        [valid.clone(), vec![0]].concat(),
        invalid,
    ] {
        fs::write(&source, malformed).unwrap();
        assert!(
            streaming::copy_binary_stl(&source, &destination, budget(127), &never, &quiet).is_err()
        );
        assert_eq!(fs::read(&destination).unwrap(), b"old destination");
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
    }
    fs::write(&source, valid).unwrap();
    assert!(
        streaming::scan_binary_stl(&source, IoBudget::new(50, 100).unwrap(), &never, &quiet)
            .is_err()
    );
    streaming::copy_binary_stl(&source, &destination, budget(127), &never, &quiet).unwrap();
    assert_eq!(fs::read(&source).unwrap(), fs::read(&destination).unwrap());
}

#[test]
fn xyz_uses_existing_lexer_and_preserves_exact_bytes() {
    let dir = TempDir::new();
    let path = dir.file("source.xyz");
    let destination = dir.file("copy.xyz");
    let bytes = "# コメント\r\n-2.5 0 3 # first\r\n\n1e2\t-4 5\n7 8 -9".as_bytes();
    fs::write(&path, bytes).unwrap();
    let points = nodes::point_cloud::parse_xyz(bytes, &never).unwrap();
    let summary = streaming::scan_xyz(&path, budget(50), &never, &quiet).unwrap();
    assert_eq!(summary.points as usize, points.len());
    assert_eq!(summary.bounds, Some(([-2.5, -4., -9.], [100., 8., 5.])));
    assert_eq!(summary.buffer_bytes, 101);
    assert_eq!(
        streaming::copy_xyz(&path, &destination, budget(50), &never, &quiet).unwrap(),
        summary
    );
    assert_eq!(fs::read(&destination).unwrap(), bytes);

    fs::write(&path, b"# empty\n").unwrap();
    let empty = streaming::scan_xyz(&path, budget(50), &never, &quiet).unwrap();
    assert_eq!(empty.points, 0);
    assert_eq!(empty.bounds, None);
}

#[test]
fn xyz_bad_lines_invalid_utf8_and_cancel_keep_old_file() {
    let dir = TempDir::new();
    let source = dir.file("source.xyz");
    let destination = dir.file("destination.xyz");
    fs::write(&destination, b"old destination").unwrap();
    for bad in [
        b"1 2\n".to_vec(),
        b"1 2 3 4\n".to_vec(),
        b"1 NaN 3\n".to_vec(),
        b"1 2 3\n# \xff\n".to_vec(),
        vec![b' '; 51],
    ] {
        fs::write(&source, bad).unwrap();
        assert!(streaming::copy_xyz(&source, &destination, budget(50), &never, &quiet).is_err());
        assert_eq!(fs::read(&destination).unwrap(), b"old destination");
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
    }
    write_xyz(&source, 1000);
    let stop = Cell::new(false);
    assert!(
        streaming::copy_xyz(&source, &destination, budget(50), &|| stop.get(), &|p| {
            if p.phase == Phase::ScanningXyz && p.bytes > 0 {
                stop.set(true);
            }
        })
        .is_err()
    );
    assert!(stop.get());
    assert_eq!(fs::read(&destination).unwrap(), b"old destination");
    streaming::copy_xyz(&source, &destination, budget(50), &never, &quiet).unwrap();
    assert_eq!(fs::read(&destination).unwrap(), fs::read(&source).unwrap());
}

#[test]
fn growing_source_is_rejected_before_publication() {
    let dir = TempDir::new();
    let stl = dir.file("growing.stl");
    let xyz = dir.file("growing.xyz");
    let morph = dir.file("growing.morph");
    let destination = dir.file("previous");
    write_stl(&stl, 100);
    write_xyz(&xyz, 100);
    persistence::save(&morph, &project(100)).unwrap();
    fs::write(&destination, b"previous").unwrap();
    for (path, phase) in [
        (&stl, Phase::ScanningBinaryStl),
        (&xyz, Phase::ScanningXyz),
        (&morph, Phase::ReadingProject),
    ] {
        let modified = Cell::new(false);
        let grow = |p: streaming::Progress| {
            if p.phase == phase && p.bytes > 0 && !modified.replace(true) {
                OpenOptions::new()
                    .append(true)
                    .open(path)
                    .unwrap()
                    .write_all(b" ")
                    .unwrap();
            }
        };
        match phase {
            Phase::ScanningBinaryStl => assert!(
                streaming::copy_binary_stl(path, &destination, budget(50), &never, &grow).is_err()
            ),
            Phase::ScanningXyz => {
                assert!(streaming::copy_xyz(path, &destination, budget(50), &never, &grow).is_err())
            }
            Phase::ReadingProject => {
                assert!(streaming::load_project(path, budget(50), &never, &grow).is_err())
            }
            _ => unreachable!(),
        }
        assert!(modified.get());
        assert_eq!(fs::read(&destination).unwrap(), b"previous");
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 4);
    }
}

#[test]
fn budget_rejects_invalid_values() {
    assert!(IoBudget::new(49, 100).is_err());
    assert!(IoBudget::new(1024 * 1024 + 1, 100).is_err());
    assert!(IoBudget::new(50, 0).is_err());
}

// Full-byte reference summaries, not the ordinary welded mesh importer.
// The independent reference and candidate process exactly the same raw input.
fn reference_stl(path: &Path) -> RawStlSummary {
    let bytes = fs::read(path).unwrap();
    let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap());
    assert_eq!(bytes.len() as u64, 84 + u64::from(count) * 50);
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for record in bytes[84..].as_chunks::<50>().0 {
        for offset in [12, 24, 36] {
            for axis in 0..3 {
                let start = offset + axis * 4;
                let v = f64::from(f32::from_le_bytes(
                    record[start..start + 4].try_into().unwrap(),
                ));
                assert!(v.is_finite() && v.abs() <= 1.0e9);
                min[axis] = min[axis].min(v);
                max[axis] = max[axis].max(v);
            }
        }
    }
    RawStlSummary {
        raw_facets: count,
        source_bytes: bytes.len() as u64,
        min,
        max,
        record_buffer_bytes: bytes.len(),
    }
}

fn reference_xyz(path: &Path) -> RawXyzSummary {
    let bytes = fs::read(path).unwrap();
    let text = std::str::from_utf8(&bytes).unwrap();
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    let mut points = 0;
    for line in text.lines() {
        // Fixture uses only three columns. Not a general XYZ parser.
        let mut fields = line.split_whitespace();
        for axis in 0..3 {
            let value = fields.next().unwrap().parse::<f64>().unwrap();
            min[axis] = min[axis].min(value);
            max[axis] = max[axis].max(value);
        }
        assert!(fields.next().is_none());
        points += 1;
    }
    RawXyzSummary {
        points,
        source_bytes: bytes.len() as u64,
        bounds: Some((min, max)),
        buffer_bytes: bytes.len(),
    }
}

#[cfg(target_os = "linux")]
fn peak_kib() -> Option<u64> {
    fs::read_to_string("/proc/self/status")
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

#[cfg(windows)]
fn peak_kib() -> Option<u64> {
    let query = format!("(Get-Process -Id {}).PeakWorkingSet64", std::process::id());
    let output = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &query])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(
        String::from_utf8(output.stdout)
            .ok()?
            .trim()
            .parse::<u64>()
            .ok()?
            / 1024,
    )
}

#[cfg(not(any(target_os = "linux", windows)))]
fn peak_kib() -> Option<u64> {
    None
}

fn sample(mode: &str, input: &Path, output: &Path) -> serde_json::Value {
    let before = peak_kib();
    let started;
    let elapsed;
    let peak;
    match mode {
        "project_load_reference" | "project_load_stream" => {
            started = Instant::now();
            let actual = if mode.ends_with("stream") {
                streaming::load_project(input, budget(65_536), &never, &quiet).unwrap()
            } else {
                persistence::load(input).unwrap()
            };
            elapsed = started.elapsed();
            peak = peak_kib();
            let expected = persistence::load(input).unwrap();
            assert_eq!(actual, expected);
            assert!(persistence::same_parameter_bits(
                &actual.graph,
                &expected.graph
            ));
        }
        "project_save_reference" | "project_save_stream" => {
            let document = persistence::load(input).unwrap();
            started = Instant::now();
            if mode.ends_with("stream") {
                streaming::save_project(output, &document, budget(65_536), &never, &quiet).unwrap();
            } else {
                persistence::save(output, &document).unwrap();
            }
            elapsed = started.elapsed();
            peak = peak_kib();
            assert_eq!(fs::read(output).unwrap(), fs::read(input).unwrap());
            assert_eq!(persistence::load(output).unwrap(), document);
        }
        "stl_scan_reference" | "stl_scan_stream" => {
            started = Instant::now();
            let actual = if mode.ends_with("stream") {
                streaming::scan_binary_stl(input, budget(65_536), &never, &quiet).unwrap()
            } else {
                reference_stl(input)
            };
            elapsed = started.elapsed();
            peak = peak_kib();
            let expected = reference_stl(input);
            assert_eq!(actual.raw_facets, expected.raw_facets);
            assert_eq!(actual.source_bytes, expected.source_bytes);
            assert_eq!(actual.min, expected.min);
            assert_eq!(actual.max, expected.max);
        }
        "xyz_scan_reference" | "xyz_scan_stream" => {
            started = Instant::now();
            let actual = if mode.ends_with("stream") {
                streaming::scan_xyz(input, budget(65_536), &never, &quiet).unwrap()
            } else {
                reference_xyz(input)
            };
            elapsed = started.elapsed();
            peak = peak_kib();
            let expected = reference_xyz(input);
            assert_eq!(actual.points, expected.points);
            assert_eq!(actual.source_bytes, expected.source_bytes);
            assert_eq!(actual.bounds, expected.bounds);
        }
        _ => panic!("unknown mode"),
    }
    serde_json::json!({
        "mode": mode,
        "elapsed_ms": elapsed.as_secs_f64() * 1000.,
        "peak_kib": peak,
        "initial_peak_kib": before,
        "source_bytes": fs::metadata(input).unwrap().len(),
    })
}

#[test]
#[ignore = "invoked in a fresh child process by the benchmark"]
fn io_perf_child() {
    let Ok(mode) = std::env::var("NODES_STREAM_IO_MODE") else {
        return;
    };
    let input = PathBuf::from(std::env::var_os("NODES_STREAM_IO_INPUT").unwrap());
    let output = PathBuf::from(std::env::var_os("NODES_STREAM_IO_OUTPUT").unwrap());
    println!("NODES_STREAM_SAMPLE {}", sample(&mode, &input, &output));
}

fn measure_pair(label: &str, modes: [&str; 2], input: &Path, output: &Path) {
    let exe = std::env::current_exe().unwrap();
    let mut measurements = [Vec::new(), Vec::new()];
    for iteration in 0..SAMPLES {
        for index in [iteration % 2, 1 - iteration % 2] {
            if modes[index].starts_with("project_save") {
                fs::copy(input, output).unwrap();
            }
            let child = std::process::Command::new(&exe)
                .args(["--exact", "io_perf_child", "--ignored", "--nocapture"])
                .env("NODES_STREAM_IO_MODE", modes[index])
                .env("NODES_STREAM_IO_INPUT", input)
                .env("NODES_STREAM_IO_OUTPUT", output)
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&child.stdout);
            assert!(
                child.status.success(),
                "child failed: {stdout}\n{}",
                String::from_utf8_lossy(&child.stderr)
            );
            let data = stdout
                .lines()
                .find_map(|line| {
                    line.split_once("NODES_STREAM_SAMPLE ")
                        .map(|(_, data)| data)
                })
                .expect("child sample");
            let value: serde_json::Value = serde_json::from_str(data).unwrap();
            println!("NODES_STREAM_RAW {label} {value}");
            measurements[index].push(value);
        }
    }
    for (index, values) in measurements.iter().enumerate() {
        let mut times: Vec<f64> = values
            .iter()
            .map(|value| value["elapsed_ms"].as_f64().unwrap())
            .collect();
        times.sort_by(f64::total_cmp);
        let peak = values.iter().filter_map(|v| v["peak_kib"].as_u64()).max();
        println!(
            "NODES_STREAM_RESULT {label} {} n={SAMPLES} p50_ms={:.3} p95_ms={:.3} peak_kib={peak:?}",
            modes[index],
            times[SAMPLES / 2],
            times[(95 * SAMPLES).div_ceil(100) - 1]
        );
    }
}

#[test]
#[ignore = "release benchmark with 100 MB STL and fresh subprocesses"]
fn benchmark_large_io() {
    let dir = TempDir::new();
    let input = dir.file("input.morph");
    let output = dir.file("output.morph");
    for nodes in [1000, 10_000] {
        persistence::save(&input, &project(nodes)).unwrap();
        let label = format!("project_{nodes}");
        measure_pair(
            &label,
            ["project_load_reference", "project_load_stream"],
            &input,
            &output,
        );
        measure_pair(
            &label,
            ["project_save_reference", "project_save_stream"],
            &input,
            &output,
        );
    }
    let stl = dir.file("large.stl");
    let xyz = dir.file("large.xyz");
    for count in [100_000, 2_000_000] {
        write_stl(&stl, count);
        write_xyz(&xyz, count as usize);
        measure_pair(
            &format!("stl_{count}"),
            ["stl_scan_reference", "stl_scan_stream"],
            &stl,
            &output,
        );
        measure_pair(
            &format!("xyz_{count}"),
            ["xyz_scan_reference", "xyz_scan_stream"],
            &xyz,
            &output,
        );
    }
}
