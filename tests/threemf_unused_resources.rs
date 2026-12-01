use nodes::import::parse_3mf;

const CONTROL: &[u8] = include_bytes!("fixtures/threemf_unused_resources/control.3mf");
const UNUSED: &[u8] = include_bytes!("fixtures/threemf_unused_resources/unused-auxiliaries.3mf");

#[test]
fn unused_supported_core_auxiliary_types_do_not_change_the_build() {
    let stop = || false;
    let control = parse_3mf(CONTROL, &stop).unwrap();
    let got = parse_3mf(UNUSED, &stop).unwrap();
    assert_eq!(got.vertices, control.vertices);
    assert_eq!(got.triangles, control.triangles);
    assert_eq!(got.vertices.len(), 8);
    assert_eq!(got.triangles.len(), 8);
    assert_eq!(got.vertices[1], [20., 0., 0.]);
    assert_eq!(got.vertices[5], [100., 0., 0.]);
    assert_eq!(got.triangles[4], [4, 5, 6]);
    let six_volume: f64 = got
        .triangles
        .iter()
        .map(|f| {
            let [a, b, c] = f.map(|i| got.vertices[i as usize]);
            a[0] * (b[1] * c[2] - b[2] * c[1])
                + a[1] * (b[2] * c[0] - b[0] * c[2])
                + a[2] * (b[0] * c[1] - b[1] * c[0])
        })
        .sum();
    assert_eq!(six_volume / 6., 8000.);
}

#[test]
fn referenced_or_malformed_auxiliary_resources_do_not_return_partial_output() {
    for archive in [
        include_bytes!("fixtures/threemf_unused_resources/built-other.3mf").as_slice(),
        include_bytes!("fixtures/threemf_unused_resources/built-support.3mf").as_slice(),
        include_bytes!("fixtures/threemf_unused_resources/malformed-unused.3mf").as_slice(),
        include_bytes!("fixtures/threemf_unused_resources/unknown-kind.3mf").as_slice(),
        include_bytes!("fixtures/threemf_unused_resources/missing-item.3mf").as_slice(),
    ] {
        assert!(parse_3mf(archive, &|| false).is_err());
    }
    assert!(parse_3mf(UNUSED, &|| true).is_err());
}
