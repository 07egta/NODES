//! Independent XYZ point-cloud byte/stream I/O contract. No mesh or geometry algorithms.
use nodes::point_cloud::{MAX_POINTS, Point, parse_xyz, write_xyz};

const SOURCE: &[u8] = include_bytes!("fixtures/point_cloud_xyz_dec09/unorganized.xyz");

fn expected() -> [Point; 5] {
    [
        [-0.0, f64::from_bits(1.0_f64.to_bits() + 1), -12.5],
        [-7.25, 8.125, 0.0],
        [-7.25, 8.125, 0.0],
        [-7.250000000000001, 8.125, 0.0],
        [1.0e9, -1.0e9, f64::from_bits(1)],
    ]
}

fn assert_points(actual: &[Point], want: &[Point]) {
    assert_eq!(actual.len(), want.len(), "point count");
    for (i, (a, b)) in actual.iter().zip(want).enumerate() {
        for axis in 0..3 {
            assert_eq!(
                a[axis].to_bits(),
                b[axis].to_bits(),
                "point {i} axis {axis}"
            );
        }
    }
}

#[test]
fn independent_import_preserves_order_count_duplicates_and_f64() {
    assert_points(&parse_xyz(SOURCE, &|| false).unwrap(), &expected());
    let crlf = std::str::from_utf8(SOURCE).unwrap().replace('\n', "\r\n");
    assert_points(&parse_xyz(crlf.as_bytes(), &|| false).unwrap(), &expected());
    let no_final_newline = SOURCE.strip_suffix(b"\n").unwrap();
    assert_points(
        &parse_xyz(no_final_newline, &|| false).unwrap(),
        &expected(),
    );
}

#[test]
fn export_matches_independent_three_column_oracle_and_roundtrips() {
    let want = expected();
    let mut encoded = Vec::new();
    write_xyz(&want, &mut encoded, &|| false).unwrap();

    // Inspect the writer without invoking the NODES parser: exactly one record
    // per sample, exactly three numbers per record, no fabricated attributes.
    let text = std::str::from_utf8(&encoded).unwrap();
    let actual: Vec<Point> = text
        .lines()
        .map(|line| {
            let fields: Vec<f64> = line
                .split_whitespace()
                .map(|field| field.parse::<f64>().unwrap())
                .collect();
            fields.try_into().expect("exactly three coordinate fields")
        })
        .collect();
    assert_points(&actual, &want);
    assert_points(&parse_xyz(&encoded, &|| false).unwrap(), &want);
}

#[test]
fn absent_attributes_are_not_silently_truncated() {
    for (name, data) in [
        ("rgb", b"1 2 3 255 0 17".as_slice()),
        ("normal", b"1 2 3 0 0 1".as_slice()),
        ("rgb_and_normal", b"1 2 3 255 0 17 0 0 1".as_slice()),
        ("intensity", b"1 2 3 42".as_slice()),
        ("mixed", b"1 2 3\n4 5 6 9 8 7".as_slice()),
    ] {
        let error = parse_xyz(data, &|| false).expect_err(name);
        assert!(error.contains("3列"), "{name}: {error}");
    }
}

#[test]
fn empty_cloud_and_single_sample_remain_distinct() {
    for data in [b"".as_slice(), b" # no samples\n\t\n".as_slice()] {
        assert!(parse_xyz(data, &|| false).unwrap().is_empty());
    }
    let mut out = Vec::new();
    write_xyz(&[], &mut out, &|| false).unwrap();
    assert!(out.is_empty());
    assert_points(
        &parse_xyz(b"0 0 0", &|| false).unwrap(),
        &[[0.0; 3]],
    );
    write_xyz(&[[0.0; 3]], &mut out, &|| false).unwrap();
    assert_points(&parse_xyz(&out, &|| false).unwrap(), &[[0.0; 3]]);
}

#[test]
fn bad_rows_reject_instead_of_returning_partial_cloud() {
    for data in [
        b"1 2 3\n4 5".as_slice(),
        b"1 2 3\nNaN 0 0".as_slice(),
        b"1 2 3\n0 inf 0".as_slice(),
        b"1 2 3\n0 0 -1000000000.5".as_slice(),
        b"1 2 3\n\xff".as_slice(),
    ] {
        assert!(parse_xyz(data, &|| false).is_err());
    }
    for bad in [[f64::NAN, 0.0, 0.0], [0.0, 1.0e9 + 1.0, 0.0]] {
        let mut out = Vec::new();
        assert!(write_xyz(&[[1.0; 3], bad], &mut out, &|| false).is_err());
        assert!(out.is_empty(), "validate every sample before writing");
    }
    assert!(parse_xyz(SOURCE, &|| true).is_err());
    let mut out = Vec::new();
    assert!(write_xyz(&expected(), &mut out, &|| true).is_err());
    assert!(out.is_empty());
}

#[test]
fn point_count_limit_counts_samples_not_unique_positions() {
    let row = b"0 0 0\n";
    let data = row.repeat(MAX_POINTS + 1);
    let at_limit = parse_xyz(&data[..MAX_POINTS * row.len()], &|| false).unwrap();
    assert_eq!(at_limit.len(), MAX_POINTS);
    assert_eq!(at_limit.first(), Some(&[0.0; 3]));
    assert_eq!(at_limit.last(), Some(&[0.0; 3]));
    drop(at_limit);
    assert!(parse_xyz(&data, &|| false).is_err());

    let too_many = vec![[0.0; 3]; MAX_POINTS + 1];
    let mut out = Vec::new();
    assert!(write_xyz(&too_many, &mut out, &|| false).is_err());
    assert!(out.is_empty());
}
