//! Cross-boundary regression fixtures; no GPU or printer is required.
use nodes::parameters::{Unit, parse_numeric_input};
use nodes::raster::{Frame, Vertex, sample_key};

#[test]
fn typed_numeric_input_rejects_nonfinite_and_zero_division() {
    for input in ["NaN", "inf", "-inf", "1e309", "1/0", "0/0", "1e308*1e308"] {
        assert!(parse_numeric_input(input, Unit::Scalar).is_err(), "{input}");
    }
    assert_eq!(
        parse_numeric_input("-0", Unit::Scalar).unwrap().to_bits(),
        (-0.0f64).to_bits()
    );
    assert_eq!(parse_numeric_input("6/2", Unit::Scalar).unwrap(), 3.0);
}

#[test]
fn invalid_raster_vertices_cannot_overwrite_valid_color_or_pick() {
    let face = [
        Vertex {
            x: 0.0,
            y: 0.0,
            key: 1.0,
            rgb: [100.0, 120.0, 140.0],
        },
        Vertex {
            x: 4.0,
            y: 0.0,
            key: 1.0,
            rgb: [100.0, 120.0, 140.0],
        },
        Vertex {
            x: 0.0,
            y: 4.0,
            key: 1.0,
            rgb: [100.0, 120.0, 140.0],
        },
    ];
    let mut expected = Frame::with_picking(4, 4);
    expected.triangle_with_owner(face, 1);
    let expected = expected.into_rgba_and_owners();
    assert_eq!(expected.1.as_ref().unwrap()[0], 1);

    let mut actual = Frame::with_picking(4, 4);
    actual.triangle_with_owner(face, 1);
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for component in 0..6 {
            let mut invalid = face;
            let v = &mut invalid[0];
            match component {
                0 => v.x = bad,
                1 => v.y = bad,
                2 => v.key = bad,
                _ => v.rgb[component - 3] = bad,
            }
            assert!(sample_key(invalid, 0.5, 0.5).is_none());
            actual.triangle_with_owner(invalid, 2);
        }
    }
    // Finite coordinates whose edge arithmetic overflows are also discarded.
    let mut extreme = face;
    extreme[0].x = -f32::MAX;
    extreme[1].x = f32::MAX;
    assert!(sample_key(extreme, 0.5, 0.5).is_none());
    actual.triangle_with_owner(extreme, 3);
    actual.triangle_with_owner([face[0]; 3], 4);
    assert_eq!(actual.into_rgba_and_owners(), expected);
}
