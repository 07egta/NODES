//! Regression for mistaking an ordinary integer IGES value for a surface reference.
use solidcraft_kernel::{iges_import, measure};

#[test]
fn integer_point_coordinate_does_not_hide_an_independent_surface() {
    let cases = [
        include_str!("fixtures/iges_surface_point_integer.igs"),
        include_str!("fixtures/iges_surface_point_decimal.igs"),
    ];
    for text in cases {
        let imported = iges_import(text).unwrap();
        assert_eq!(imported.bodies.len(), 1, "{:?}", imported.warnings);
        let item = &imported.bodies[0];
        assert!(!item.closed);
        assert_eq!(item.file_faces, 1);
        assert!((measure(&item.body).unwrap().area - 200.0).abs() < 1e-7);
    }
}
