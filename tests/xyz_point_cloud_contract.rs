//! Independent point-only XYZ exchange contract; not a mesh fixture.
use nodes::point_cloud::{MAX_POINTS, Point, parse_xyz, write_xyz};

const SCAN: &[u8] = include_bytes!("fixtures/xyz_point_cloud_contract/scan.xyz");
const EXPECTED: [Point; 6] = [
    [-12.5, 0.125, 3.0],
    [1e-30, -2500.0, 4.25],
    [0.0, -0.0, 1e9],
    [-1e9, f64::MIN_POSITIVE, -4.125],
    [-12.5, 0.125, 3.0],
    [0.10000000000000002, 0.3333333333333333, -1.23e-16],
];

fn assert_points(actual: &[Point], expected: &[Point]) {
    assert_eq!(actual.len(), expected.len(), "point count");
    for (i, (a, e)) in actual.iter().zip(expected).enumerate() {
        for axis in 0..3 {
            assert_eq!(
                a[axis].to_bits(),
                e[axis].to_bits(),
                "point {i}, axis {axis}"
            );
        }
    }
}

#[test]
fn read_preserves_count_order_duplicates_and_coordinates() {
    assert_points(&parse_xyz(SCAN, &|| false).unwrap(), &EXPECTED);
    let crlf = std::str::from_utf8(SCAN).unwrap().replace('\n', "\r\n");
    assert_points(&parse_xyz(crlf.as_bytes(), &|| false).unwrap(), &EXPECTED);
}

#[test]
fn write_has_exactly_one_xyz_record_per_point_and_preserves_values() {
    let mut bytes = Vec::new();
    write_xyz(&EXPECTED, &mut bytes, &|| false).unwrap();

    // Independent record decoding; do not use the production reader as the
    // only export oracle. No face records or invented colour/normal fields.
    let text = std::str::from_utf8(&bytes).unwrap();
    let records: Vec<Point> = text
        .lines()
        .map(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            assert_eq!(fields.len(), 3);
            [
                fields[0].parse::<f64>().unwrap(),
                fields[1].parse::<f64>().unwrap(),
                fields[2].parse::<f64>().unwrap(),
            ]
        })
        .collect();
    assert_points(&records, &EXPECTED);
    assert_points(&parse_xyz(&bytes, &|| false).unwrap(), &EXPECTED);
}

#[test]
fn empty_and_single_point_are_not_meshes() {
    for bytes in [b"".as_slice(), b"# empty\r\n\t\n"] {
        assert!(parse_xyz(bytes, &|| false).unwrap().is_empty());
    }
    let mut bytes = Vec::new();
    write_xyz(&[], &mut bytes, &|| false).unwrap();
    assert!(bytes.is_empty());

    let single = [[-2.5, 0.0, 4.25]];
    assert_points(&parse_xyz(b"-2.5 0 4.25", &|| false).unwrap(), &single);
    write_xyz(&single, &mut bytes, &|| false).unwrap();
    assert_points(&parse_xyz(&bytes, &|| false).unwrap(), &single);
}

#[test]
fn unsupported_attributes_and_invalid_records_are_rejected() {
    // Six columns may describe RGB or normals; neither schema is supported.
    // Nine columns may describe both. No silent truncation to XYZ.
    for bytes in [
        b"1 2 3 255 0 127".as_slice(),
        b"1 2 3 0 0 1",
        b"1 2 3 255 0 127 0 0 1",
        b"1 2 3 4",
        b"1 2",
        b"1,2,3",
        b"1 2 3\n4 5",
        b"NaN 0 0",
        b"0 inf 0",
        b"0 0 -inf",
        b"1000000000.0000001 0 0",
        b"0 -1000000000.0000001 0",
        b"\xff 0 0",
    ] {
        assert!(
            parse_xyz(bytes, &|| false).is_err(),
            "unexpectedly accepted {bytes:?}"
        );
    }
}

#[test]
fn export_prevalidates_all_coordinates_and_honors_immediate_cancel() {
    for invalid in [f64::NAN, f64::INFINITY, -f64::INFINITY, 1e9 + 1.0] {
        let mut bytes = Vec::new();
        assert!(
            write_xyz(
                &[[1.0, 2.0, 3.0], [invalid, 0.0, 0.0]],
                &mut bytes,
                &|| false
            )
            .is_err()
        );
        assert!(bytes.is_empty());
    }
    let mut bytes = Vec::new();
    assert!(write_xyz(&EXPECTED, &mut bytes, &|| true).is_err());
    assert!(bytes.is_empty());
    assert!(parse_xyz(SCAN, &|| true).is_err());
}

#[test]
fn count_limit_is_inclusive_without_deduplication() {
    assert_eq!(MAX_POINTS, 1_000_000);
    let mut input = b"0 1 2\n".repeat(MAX_POINTS);
    let points = parse_xyz(&input, &|| false).unwrap();
    assert_eq!(points.len(), MAX_POINTS);
    assert!(points.iter().all(|p| *p == [0.0, 1.0, 2.0]));
    drop(points);
    input.extend_from_slice(b"0 1 2\n");
    assert!(parse_xyz(&input, &|| false).is_err());

    let too_many = vec![[0.0, 1.0, 2.0]; MAX_POINTS + 1];
    let mut bytes = Vec::new();
    assert!(write_xyz(&too_many, &mut bytes, &|| false).is_err());
    assert!(bytes.is_empty());
}
