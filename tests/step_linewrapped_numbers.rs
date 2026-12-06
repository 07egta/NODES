//! Compatibility check using the existing Open CASCADE full-cylinder STEP fixture.
use solidcraft_kernel::{measure_mass, step_import, step_validate};

#[test]
fn wrapped_step_radius_keeps_native_cylinder_and_volume() {
    let input = include_str!("fixtures/step/foreign-full-cylinder.step");
    let marker = "#32 = CYLINDRICAL_SURFACE('',#33,3.);";
    assert_eq!(input.matches(marker).count(), 1);
    let change = |radius: &str| input.replacen(marker, &format!("#32 = CYLINDRICAL_SURFACE('',#33,{radius});"), 1);
    let canonical = change("3.00E+0");
    let baseline = step_import(&canonical).expect("canonical radius imports");
    assert_eq!(baseline.bodies.len(), 1);
    let body = &baseline.bodies[0];
    assert!(body.closed);
    let baseline_volume = measure_mass(&body.body).unwrap().volume;
    let reference = 36.0 * std::f64::consts::PI;
    assert!((baseline_volume - reference).abs() < 0.02, "{baseline_volume}");
    let entities = step_validate(&canonical).unwrap();

    for radius in ["3.\r\n00E+0", "3.\t00E+0", "3.00E+\n0"] {
        let wrapped = change(radius);
        assert_eq!(step_validate(&wrapped).unwrap(), entities);
        let actual = step_import(&wrapped).expect("wrapped STEP number imports");
        assert_eq!(actual.bodies.len(), 1);
        let result = &actual.bodies[0];
        assert!(result.closed);
        assert_eq!(result.face_origin, body.face_origin);
        assert_eq!(result.file_faces, body.file_faces);
        assert_eq!(result.body.face_count(), body.body.face_count());
        assert!((measure_mass(&result.body).unwrap().volume - baseline_volume).abs() < 1e-10);
    }
    let actual_space = change("3. 00E+0");
    assert!(step_validate(&actual_space).is_err());
    assert!(step_import(&actual_space).is_err());
}
