use solidcraft_geom::Vec3;
use solidcraft_kernel::{
    ExportBody, StepHeader, box_solid, iges_export_bodies, iges_import, measure,
};

fn globals_for_units_fixture(source: &str, flag: &str, unit: &str) -> String {
    use std::fmt::Write as _;

    let fields = [
        "1H,",
        "1H;",
        "4HNOBS",
        "8Hunit.igs",
        "4HNOBS",
        "4HNOBS",
        "32",
        "38",
        "6",
        "308",
        "15",
        "4HNOBS",
        "1.",
        flag,
        unit,
        "1",
        "1.",
        "15H20261201.000000",
        "1.E-6",
        "3.",
        "",
        "",
        "11",
        "0",
        "15H20261201.000000",
    ];
    let text = fields.join(",") + ";";
    let mut out = String::new();
    let mut records = 0;
    for line in source.lines() {
        match line.as_bytes()[72] {
            b'S' => {
                writeln!(&mut out, "{line}").unwrap();
                for (i, bytes) in text.as_bytes().chunks(72).enumerate() {
                    let line = std::str::from_utf8(bytes).unwrap();
                    records = i + 1;
                    writeln!(&mut out, "{line:<72}G{records:>7}").unwrap();
                }
            }
            b'G' => {}
            b'T' => {
                let counts = format!("{}G{records:>7}{}", &line[..8], &line[16..32]);
                writeln!(&mut out, "{counts:<72}T{:>7}", 1).unwrap();
            }
            _ => writeln!(&mut out, "{line}").unwrap(),
        }
    }
    assert!(out.lines().all(|l| l.len() == 80));
    out
}

#[test]
fn a_defaulted_unit_flag_reads_as_inches_not_millimetres() {
    let body = box_solid(Vec3::ZERO, Vec3::new(1., 2., 3.)).unwrap();
    let header = StepHeader::default();
    let source = iges_export_bodies(
        &[ExportBody {
            name: "Unit QA".into(),
            body: &body,
            color: None,
        }],
        &header,
    )
    .unwrap();
    for (flag, unit, expected) in [
        ("2", "2HMM", 6.),
        ("1", "4HINCH", 98_322.384),
        ("", "", 98_322.384),
    ] {
        let text = globals_for_units_fixture(&source, flag, unit);
        let loaded = iges_import(&text).unwrap();
        assert!(loaded.warnings.is_empty());
        assert_eq!(loaded.bodies.len(), 1);
        assert!(loaded.bodies[0].closed);
        let volume = measure(&loaded.bodies[0].body).unwrap().volume;
        assert!(
            (volume - expected).abs() < 1e-6,
            "{flag:?}: {volume} != {expected}"
        );
    }
}
