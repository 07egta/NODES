//! Part 21 wrapping is distinct from accepting spaces within a number.
use solidcraft_geom::Vec3;
use solidcraft_kernel::{box_solid, measure, step_export, step_import, step_validate};

#[test]
fn wrapped_step_radius_keeps_native_open_cylinder_topology() {
    let input = include_str!("fixtures/step/foreign-full-cylinder.step");
    let marker = "#32 = CYLINDRICAL_SURFACE('',#33,3.);";
    assert_eq!(input.matches(marker).count(), 1);
    let change = |radius: &str| {
        input.replacen(
            marker,
            &format!("#32 = CYLINDRICAL_SURFACE('',#33,{radius});"),
            1,
        )
    };
    let canonical = change("3.00E+0");
    let baseline = step_import(&canonical).expect("canonical radius imports");
    assert_eq!(baseline.bodies.len(), 1);
    let body = &baseline.bodies[0];
    // This fixture contains only the side wall: do not manufacture end caps.
    assert!(!body.closed);
    assert_eq!(body.file_faces, 1);
    let entities = step_validate(&canonical).unwrap();

    for radius in ["3.\r\n00E+0", "3.\t00E+0", "3.00E+\n0"] {
        let wrapped = change(radius);
        assert_eq!(step_validate(&wrapped).unwrap(), entities);
        let actual = step_import(&wrapped).expect("wrapped STEP number imports");
        assert_eq!(actual.bodies.len(), 1);
        let result = &actual.bodies[0];
        assert!(!result.closed);
        assert_eq!(result.face_origin, body.face_origin);
        assert_eq!(result.file_faces, body.file_faces);
        assert_eq!(result.body.face_count(), body.body.face_count());
    }
    let actual_space = change("3. 00E+0");
    assert!(step_validate(&actual_space).is_err());
    assert!(step_import(&actual_space).is_err());
}

#[test]
fn wrapped_step_coordinate_preserves_closed_box_volume() {
    let model = box_solid(Vec3::ZERO, Vec3::new(2., 3., 5.)).unwrap();
    let canonical = step_export(&[&model], "wrapped STEP box").unwrap();
    let (line, begin, end) = canonical
        .lines()
        .filter(|line| line.contains("CARTESIAN_POINT"))
        .find_map(|line| {
            let start = line.rfind('(')? + 1;
            let list = line.get(start..)?.split(')').next()?;
            let mut offset = start;
            for part in list.split(',') {
                if part.trim().parse::<f64>() == Ok(2.0) {
                    return Some((line, offset, offset + part.len()));
                }
                offset += part.len() + 1;
            }
            None
        })
        .expect("box STEP has a point with coordinate 2 mm");
    let line_with_wrap = format!("{}2.\r\n00E+0{}", &line[..begin], &line[end..]);
    let wrapped = canonical.replacen(line, &line_with_wrap, 1);
    assert_eq!(
        step_validate(&wrapped).unwrap(),
        step_validate(&canonical).unwrap()
    );

    for document in [&canonical, &wrapped] {
        let imported = step_import(document).unwrap();
        assert_eq!(imported.bodies.len(), 1);
        let native = &imported.bodies[0];
        assert!(native.closed);
        assert_eq!(native.file_faces, 6);
        assert!((measure(&native.body).unwrap().volume - 30.0).abs() < 1e-8);
    }
}
