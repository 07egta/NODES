use solidcraft_geom::Vec3;
use solidcraft_kernel::{ExportBody, StepHeader, box_solid, measure, step_export_bodies, step_import};
#[test]
fn legacy_alphabet_names_round_trip_through_the_native_step_kernel() {
    let b = box_solid(Vec3::ZERO, Vec3::new(2., 3., 5.)).unwrap();
    let id = "ROOT_ALPHABET_6451";
    let source = step_export_bodies(&[ExportBody { body: &b, name: id.into(), color: None }], &StepHeader::default()).unwrap();
    let needle = format!("'{id}'");
    assert!(source.contains(&needle));
    let cases = [
        (r"\PA\\S\D", "Ä"),
        (r"\PB\\S\!", "Ą"),
        (r"\PC\\S\!", "Ħ"),
        (r"\PD\\S\!", "Ą"),
        (r"\PE\\S\*\S\U\S\b", "Њет"),
        (r"\PF\\S\,", "،"),
        (r"\PG\\S\!", "‘"),
        (r"\PH\\S\*", "×"),
        (r"\PI\\S\P", "Ğ"),
        (r"\PE\\S\*\X\A7\X2\65E5\X0\日本\X4\0001F600\X0\", "Њ§日日本😀"),
        (r"\PA\\S\\", "Ü"),
        (r"\PA\\S\''", "§"),
        (r"\X2\040A04350442\X0\", "Њет"),
        (r"ABC\\PE", "ABC\\PE"),
    ];
    for (encoded, result) in cases {
        let input = source.replace(&needle, &format!("'{encoded}'"));
        let out = step_import(&input).unwrap();
        assert_eq!(out.bodies.len(), 1);
        assert!(out.warnings.is_empty());
        let own = &out.bodies[0];
        assert!(own.closed);
        assert_eq!(own.name, result, "{encoded:?}");
        let vol = measure(&own.body).unwrap().volume;
        assert!((vol - 30.).abs() < 1e-6, "{vol}");
        println!("{encoded:?} -> {result:?}: one closed body, {vol:.6} mm³");
    }
}
