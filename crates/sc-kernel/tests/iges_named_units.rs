use solidcraft_geom::Vec3;
use solidcraft_kernel::{ExportBody, StepHeader, box_solid, iges_export_bodies, iges_import, measure};

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs().max(1e-9)
}

#[test]
fn named_iges_length_units_are_equivalent_to_numeric_flags() {
    fn classify(input: &str) -> (f64, f64, f64) {
        let i = iges_import(input).unwrap();
        let [body] = i.bodies.as_slice() else {
            panic!("{:?}", i.warnings);
        };
        assert!(body.closed && body.file_faces == 6 && i.warnings.is_empty(), "{:?}", i.warnings);
        let m = measure(&body.body).unwrap();
        (m.bbox.max.x - m.bbox.min.x, m.area, m.volume)
    }
    for (flag, name, mm) in [(5, "MI", 1_609_344.0f64), (7, "KM", 1e6), (8, "MIL", 0.0254), (11, "UIN", 2.54e-5)] {
        // Big small-unit numbers still form an ordinary closed box in canonical mm.
        let factor = if flag == 11 { 1000.0 } else { 1.0 };
        let b = box_solid(Vec3::ZERO, Vec3::new(factor, 2.0 * factor, 3.0 * factor)).unwrap();
        let out = iges_export_bodies(&[ExportBody { name: "Unit QA".into(), body: &b, color: None }], &StepHeader::default()).unwrap();
        let control = classify(&set_iges_global_units(&out, flag, name));
        let named = classify(&set_iges_global_units(&out, 3, name));
        eprintln!("{name}: nominal named width/area/volume={named:?}, numeric control={control:?}");
        assert!(rel(control.0, factor * mm) < 1e-8, "{name} numeric control not valid");
        assert!(rel(named.0, control.0) < 1e-8, "{name} width mismatch");
        assert!(rel(named.1, control.1) < 1e-8, "{name} area mismatch");
        assert!(rel(named.2, control.2) < 1e-8, "{name} volume mismatch");
    }
}

fn set_iges_global_units(source: &str, flag: i64, unit: &str) -> String {
    use std::fmt::Write as _;
    let fields = [
        "1H,".to_string(),
        "1H;".into(),
        "4HNOBS".into(),
        "8Hunit.igs".into(),
        "4HNOBS".into(),
        "4HNOBS".into(),
        "32".into(),
        "38".into(),
        "6".into(),
        "308".into(),
        "15".into(),
        "4HNOBS".into(),
        "1.".into(),
        flag.to_string(),
        format!("{}H{unit}", unit.len()),
        "1".into(),
        "1.".into(),
        "15H20261201.000000".into(),
        "1.E-6".into(),
        "1.E6".into(),
        "".into(),
        "".into(),
        "11".into(),
        "0".into(),
        "15H20261201.000000".into(),
    ];
    let g = fields.join(",") + ";";
    let mut out = String::new();
    let mut records = 0;
    for l in source.lines() {
        match l.as_bytes()[72] {
            b'S' => {
                writeln!(out, "{l}").unwrap();
                for (i, c) in g.as_bytes().chunks(72).enumerate() {
                    let chunk = std::str::from_utf8(c).unwrap();
                    records = i + 1;
                    writeln!(out, "{chunk:<72}G{records:>7}").unwrap();
                }
            }
            b'G' => {}
            b'T' => writeln!(out, "{:<72}T{:>7}", format!("{}G{records:>7}{}", &l[..8], &l[16..32]), 1).unwrap(),
            _ => writeln!(out, "{l}").unwrap(),
        }
    }
    out
}
