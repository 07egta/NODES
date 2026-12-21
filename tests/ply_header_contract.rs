//! PLY-only fixtures for header state, byte boundaries and mixed indexed records.
//! On a checkout without PLY import, only extension admission is exercised.
use nodes::import::{format_of, read_file};
use nodes::model::Mesh;
use nodes::stl_export::encode_ply;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const HEADER: &str = "ply\nformat ascii 1.0\ncomment end_header is not a directive\nobj_info fixture\n\
element vertex 3\nproperty double x\nproperty double y\nproperty double z\n\
element face 1\nproperty list uchar uint vertex_indices\nend_header\n";
const BODY: &str = "0 0 0\n2 0 0\n0 3 0\n3 0 2 1\n";
const VERTICES: [[f64; 3]; 3] = [[0., 0., 0.], [2., 0., 0.], [0., 3., 0.]];
const BAD_HEADER: &str = "Invalid or unsupported PLY header";
const BAD_BODY: &str = "Invalid, truncated or extra PLY data";

struct FixtureDir(PathBuf);

impl FixtureDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let serial = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "nodes-ply-header-contract-{}-{serial}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("cannot create PLY fixture directory: {error}"),
            }
        }
    }

    fn read(&self, name: &str, bytes: &[u8]) -> Result<Mesh, String> {
        let path = self.0.join(format!("{name}.PLY"));
        fs::write(&path, bytes).unwrap();
        let result = read_file(path.to_str().unwrap(), &|| false);
        assert_eq!(fs::read(&path).unwrap(), bytes, "source changed: {name}");
        result
    }
}

impl Drop for FixtureDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn import_available() -> bool {
    let available = format_of(Path::new("fixture.PLY")).is_some();
    if !available {
        eprintln!("PLY import is unregistered; rejection checks are admission-only");
    }
    available
}

fn expect_reject(dir: &FixtureDir, admitted: bool, name: &str, bytes: &[u8], reason: &str) {
    let error = dir.read(name, bytes).expect_err(name);
    let expected = if admitted { reason } else { "拡張子" };
    assert!(error.contains(expected), "{name}: {error}");
}

fn expect_control(dir: &FixtureDir, admitted: bool, name: &str, bytes: &[u8]) {
    let result = dir.read(name, bytes);
    if admitted {
        let mesh = result.unwrap();
        assert_eq!(mesh.vertices, VERTICES, "{name}");
        assert_eq!(mesh.triangles, [[0, 2, 1]], "{name}");
    } else {
        assert!(result.expect_err(name).contains("拡張子"), "{name}");
    }
}

fn ascii(header: &str) -> Vec<u8> {
    format!("{header}{BODY}").into_bytes()
}

fn header_at_length(length: usize) -> String {
    let before = HEADER.strip_suffix("end_header\n").unwrap();
    let padding = length - HEADER.len() - "comment \n".len();
    let header = format!("{before}comment {}\nend_header\n", "a".repeat(padding));
    assert_eq!(header.len(), length);
    header
}

#[test]
fn header_state_and_declaration_errors() {
    let dir = FixtureDir::new();
    let admitted = import_available();
    expect_control(&dir, admitted, "comment-decoy", &ascii(HEADER));
    let cases = [
        ("wrong-magic", "ply\n", "PLY\n", BAD_HEADER),
        (
            "format-repeated",
            "format ascii 1.0\n",
            "format ascii 1.0\nformat ascii 1.0\n",
            BAD_HEADER,
        ),
        ("format-absent", "format ascii 1.0\n", "", BAD_HEADER),
        (
            "unknown-encoding",
            "format ascii 1.0",
            "format binary_middle_endian 1.0",
            BAD_HEADER,
        ),
        (
            "negative-count",
            "element vertex 3",
            "element vertex -3",
            BAD_HEADER,
        ),
        (
            "overflow-count",
            "element vertex 3",
            "element vertex 18446744073709551616",
            BAD_HEADER,
        ),
        (
            "face-before-vertex",
            "element vertex 3",
            "element face 1\nelement vertex 3",
            BAD_HEADER,
        ),
        (
            "face-repeated",
            "element face 1",
            "element face 1\nelement face 1",
            BAD_HEADER,
        ),
        (
            "unknown-element",
            "element face 1",
            "element edge 1\nelement face 1",
            BAD_HEADER,
        ),
        (
            "unknown-list-property",
            "property double z",
            "property double z\nproperty list uchar int neighbors",
            BAD_HEADER,
        ),
        (
            "unsupported-coordinate-type",
            "property double x",
            "property short x",
            "Unsupported PLY scalar: short",
        ),
        (
            "unsupported-count-type",
            "property list uchar uint vertex_indices",
            "property list ushort uint vertex_indices",
            "Unsupported PLY scalar: ushort",
        ),
        (
            "float-index-type",
            "property list uchar uint vertex_indices",
            "property list uchar float vertex_indices",
            "Unsupported PLY face list types",
        ),
        (
            "face-list-repeated",
            "property list uchar uint vertex_indices\n",
            "property list uchar uint vertex_indices\nproperty list uchar uint vertex_indices\n",
            BAD_HEADER,
        ),
        (
            "terminator-extra-token",
            "end_header\n",
            "end_header trailing\n",
            BAD_HEADER,
        ),
    ];
    for (name, from, to, reason) in cases {
        let header = HEADER.replacen(from, to, 1);
        assert_ne!(header, HEADER, "{name}: mutation not applied");
        expect_reject(&dir, admitted, name, &ascii(&header), reason);
    }
    let mut non_utf8 = ascii(HEADER);
    non_utf8[0] = 0xff;
    expect_reject(&dir, admitted, "non-utf8", &non_utf8, BAD_HEADER);
}

#[test]
fn header_limit_counts_bytes_through_real_terminator() {
    let dir = FixtureDir::new();
    let admitted = import_available();
    let with_bom = |bytes: &[u8]| {
        let mut out = vec![0xef, 0xbb, 0xbf];
        out.extend_from_slice(bytes);
        out
    };
    for (label, bom) in [("plain", false), ("bom", true)] {
        for size in [65_535, 65_536] {
            let header = header_at_length(size);
            let bytes = ascii(&header);
            let bytes = if bom { with_bom(&bytes) } else { bytes };
            expect_control(&dir, admitted, &format!("limit-{label}-{size}"), &bytes);
        }
        let header = header_at_length(65_537);
        let bytes = ascii(&header);
        let bytes = if bom { with_bom(&bytes) } else { bytes };
        expect_reject(
            &dir,
            admitted,
            &format!("limit-{label}-plus-one"),
            &bytes,
            BAD_HEADER,
        );
    }
}

fn binary(little: bool, signed: bool) -> (Vec<u8>, usize) {
    let encoding = if little {
        "binary_little_endian"
    } else {
        "binary_big_endian"
    };
    let mut header = HEADER.replace("format ascii", &format!("format {encoding}"));
    if signed {
        header = header.replace("uchar uint", "uchar int");
    }
    let mut bytes = header.into_bytes();
    for point in VERTICES {
        for coordinate in point {
            let raw = if little {
                coordinate.to_le_bytes()
            } else {
                coordinate.to_be_bytes()
            };
            bytes.extend_from_slice(&raw);
        }
    }
    let face = bytes.len();
    bytes.push(3);
    for index in [0_u32, 2, 1] {
        let raw = if little {
            index.to_le_bytes()
        } else {
            index.to_be_bytes()
        };
        bytes.extend_from_slice(&raw);
    }
    assert_eq!(bytes.len() - face, 13);
    (bytes, face)
}

#[test]
fn malformed_binary_face_fields_with_unchanged_record_size() {
    let dir = FixtureDir::new();
    let admitted = import_available();
    for little in [true, false] {
        let order = if little { "le" } else { "be" };
        let (valid, face) = binary(little, false);
        expect_control(&dir, admitted, &format!("{order}-control"), &valid);
        for count in [2, 4, 255] {
            let mut bytes = valid.clone();
            bytes[face] = count;
            expect_reject(
                &dir,
                admitted,
                &format!("{order}-count-{count}"),
                &bytes,
                "PLY only supports triangle faces",
            );
        }
        let mut bytes = valid.clone();
        bytes[face + 1..face + 5].fill(0xff);
        expect_reject(
            &dir,
            admitted,
            &format!("{order}-uint-max"),
            &bytes,
            "PLY face index out of range",
        );
        let mut bytes = valid;
        bytes[face + 5..face + 9].reverse();
        expect_reject(
            &dir,
            admitted,
            &format!("{order}-wrong-endian-index"),
            &bytes,
            "PLY face index out of range",
        );
        let (mut bytes, face) = binary(little, true);
        expect_control(&dir, admitted, &format!("{order}-signed-control"), &bytes);
        bytes[face + 1..face + 5].fill(0xff);
        expect_reject(
            &dir,
            admitted,
            &format!("{order}-negative-index"),
            &bytes,
            "PLY face index out of range",
        );
    }
}

#[test]
fn ascii_rgb_rejects_invalid_channel_values_before_geometry_only_loss_guard() {
    let dir = FixtureDir::new();
    let admitted = import_available();
    let header = HEADER.replace(
        "property double z\n",
        "property double z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\n",
    );
    for (name, invalid) in [("negative", "-1"), ("overflow", "256"), ("fraction", "1.5")] {
        let bytes = format!("{header}0 0 0 {invalid} 0 255\n2 0 0 1 2 3\n0 3 0 4 5 6\n3 0 2 1\n");
        expect_reject(&dir, admitted, name, bytes.as_bytes(), BAD_BODY);
    }
}

#[test]
fn mixed_mesh_and_unreferenced_point_records_keep_global_indices_and_bits() {
    // Not a point-cloud API: the existing indexed exporter admits this mixed input
    // only because it contains a triangle. Point-only export is covered by #1435.
    let points = Mesh {
        vertices: vec![[-0.0, f64::from_bits(1), 42.0], [7.0, -8.0, 9.0]],
        triangles: Vec::new(),
    };
    let triangle = Mesh {
        vertices: VERTICES.to_vec(),
        triangles: vec![[0, 2, 1]],
    };
    let expected = [
        [-0.0, f64::from_bits(1), 42.0],
        [7.0, -8.0, 9.0],
        VERTICES[0],
        VERTICES[1],
        VERTICES[2],
    ];
    for colored in [false, true] {
        let output = encode_ply(&[points.clone(), triangle.clone()], colored).unwrap();
        let marker = b"end_header\n";
        let offset = output
            .windows(marker.len())
            .position(|w| w == marker)
            .unwrap()
            + marker.len();
        let header = std::str::from_utf8(&output[..offset]).unwrap();
        assert!(header.contains("element vertex 5\n"));
        assert!(header.contains("element face 1\n"));
        assert!(header.contains("property list uchar uint vertex_indices\n"));
        let payload = &output[offset..];
        let stride = if colored { 27 } else { 24 };
        assert_eq!(payload.len(), 5 * stride + 13);
        for (index, point) in expected.iter().enumerate() {
            let record = &payload[index * stride..(index + 1) * stride];
            for (component, coordinate) in point.iter().enumerate() {
                let start = component * 8;
                let bits = u64::from_le_bytes(record[start..start + 8].try_into().unwrap());
                assert_eq!(bits, coordinate.to_bits());
            }
            if colored {
                let expected_rgb = if index < 2 {
                    [0xe6, 0x4b, 0x35]
                } else {
                    [0x4d, 0xbb, 0xd5]
                };
                assert_eq!(&record[24..], &expected_rgb);
            }
        }
        assert_eq!(
            &payload[5 * stride..],
            &[3, 2, 0, 0, 0, 4, 0, 0, 0, 3, 0, 0, 0]
        );
    }
}

#[test]
fn utf8_bom_is_accepted_without_shifting_header_or_body_offsets() {
    let dir = FixtureDir::new();
    let admitted = import_available();
    let with_bom = |bytes: &[u8]| {
        let mut out = vec![0xef, 0xbb, 0xbf];
        out.extend_from_slice(bytes);
        out
    };
    expect_control(&dir, admitted, "bom-ascii", &with_bom(&ascii(HEADER)));
    for (label, little, signed) in [
        ("bom-binary-le", true, false),
        ("bom-binary-be", false, true),
    ] {
        let (valid, _) = binary(little, signed);
        expect_control(&dir, admitted, label, &with_bom(&valid));
    }
    // Only one leading UTF-8 BOM is part of the accepted header envelope.
    let doubled = with_bom(&with_bom(&ascii(HEADER)));
    expect_reject(&dir, admitted, "double-bom", &doubled, BAD_HEADER);
}
