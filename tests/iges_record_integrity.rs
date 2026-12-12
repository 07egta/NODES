//! IGES fixed-record integrity and freeform round-trip regressions.
use solidcraft_geom::{Loop2, Plane, Region2, Vec2};
use solidcraft_kernel::{
    ExportBody, StepHeader, iges_export_bodies, iges_import, iges_to_step, loft_regions, measure,
};

// Independently authored rational biquadratic patches, with unequal positive weights
// and an off-plane interior pole. The first index varies fastest in IGES Type 128.
fn patch(offset: f64) -> String {
    let mut fields: Vec<String> = ["128", "2", "2", "2", "2", "0", "0", "0", "0", "0"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    for _ in 0..2 {
        fields.extend(["0.", "0.", "0.", "1.", "1.", "1."].map(str::to_owned));
    }
    fields.extend(["1.", "1.", "1.", "1.", "0.75", "1.", "1.", "1.", "1."].map(str::to_owned));
    for j in 0..3 {
        for i in 0..3 {
            let z = if i == 1 && j == 1 { 6.0 } else { 0.0 };
            fields.extend([
                format!("{:.1}", offset + 5.0 * f64::from(i)),
                format!("{:.1}", 5.0 * f64::from(j)),
                format!("{z:.1}"),
            ]);
        }
    }
    fields.extend(["0.", "1.", "0.", "1."].map(str::to_owned));
    fields.join(",") + ";"
}

fn fixture() -> Vec<String> {
    let mut lines = vec![
        format!("{:<72}S{:>7}", "Rational patch record integrity", 1),
        format!("{:<72}G{:>7}", "1H,,1H;,,,,,,,,,,,1.,2,2HMM,,,,1.E-6;", 1),
    ];
    let mut parameter = Vec::new();
    for (k, offset) in [0.0, 50.0].into_iter().enumerate() {
        let seq = 2 * k + 1;
        let start = parameter.len() + 1;
        let record = patch(offset);
        for chunk in record.as_bytes().chunks(64) {
            let data = std::str::from_utf8(chunk).unwrap();
            parameter.push(format!("{data:<64}{seq:>8}P{:>7}", parameter.len() + 1));
        }
        let count = parameter.len() + 1 - start;
        lines.push(format!(
            "{:>8}{start:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}00000000D{seq:>7}",
            128, 0, 0, 0, 0, 0, 0
        ));
        lines.push(format!(
            "{:>8}{:>8}{:>8}{count:>8}{:>8}{:>8}{:>8}{:>8}{:>8}D{:>7}",
            128,
            0,
            0,
            0,
            0,
            0,
            "",
            0,
            seq + 1
        ));
    }
    let p_count = parameter.len();
    lines.extend(parameter);
    lines.push(format!(
        "{:<72}T{:>7}",
        format!("S{:>7}G{:>7}D{:>7}P{p_count:>7}", 1, 1, 4),
        1
    ));
    assert!(lines.iter().all(|line| line.len() == 80));
    lines
}

fn reject(lines: &[String], reason: &str) {
    let error = iges_to_step(&lines.join("\n")).unwrap_err();
    assert!(error.contains(reason), "{reason}: {error}");
}

#[test]
fn valid_multiline_rational_surface_records_survive_translation() {
    let (step, warnings) = iges_to_step(&fixture().join("\n")).unwrap();
    assert_eq!(step.matches("RATIONAL_B_SPLINE_SURFACE((").count(), 2);
    assert_eq!(step.matches("SHELL_BASED_SURFACE_MODEL(").count(), 2);
    // These fixtures are intentionally open sheets.
    assert!(
        warnings.iter().all(|w| w.contains("open body")),
        "{warnings:?}"
    );
}

#[test]
fn malformed_fixed_records_do_not_substitute_another_freeform_surface() {
    let good = fixture();
    let d = good.iter().position(|l| l.as_bytes()[72] == b'D').unwrap();
    let p = good.iter().position(|l| l.as_bytes()[72] == b'P').unwrap();
    let p2 = good
        .iter()
        .position(|l| l.as_bytes()[72] == b'P' && l[64..72].trim() == "3")
        .unwrap();
    assert!(p2 > p + 1);

    // A different Type 128 has compatible field counts but different geometry.
    let mut bad = good.clone();
    bad[d].replace_range(8..16, &format!("{:>8}", p2 - p + 1));
    reject(&bad, "parameter owner mismatch");

    let mut bad = good.clone();
    bad[p + 1].replace_range(64..72, &format!("{:>8}", 3));
    reject(&bad, "parameter owner mismatch");

    let mut bad = good.clone();
    bad.insert(p + 1, good[p].clone());
    reject(&bad, "duplicate IGES parameter sequence");

    let mut bad = good.clone();
    bad.remove(p + 1);
    reject(&bad, "missing parameter line");

    let mut bad = good.clone();
    bad[d + 1].replace_range(0..8, &format!("{:>8}", 126));
    reject(&bad, "directory entity type mismatch");

    let mut bad = good.clone();
    bad[d + 1].replace_range(73..80, &format!("{:>7}", 1));
    reject(&bad, "directory sequence mismatch");

    let mut bad = good.clone();
    bad[p].replace_range(..3, "126");
    reject(&bad, "parameter entity type mismatch");

    let mut bad = good.clone();
    bad[p2 - 1] = bad[p2 - 1].replace(';', " ");
    reject(&bad, "missing parameter record terminator");

    let mut bad = good;
    bad[d + 1].replace_range(24..32, &format!("{:>8}", 0));
    reject(&bad, "invalid parameter line count");
}

fn square(half: f64) -> Loop2 {
    Loop2::polygon(&[
        Vec2::new(-half, -half),
        Vec2::new(half, -half),
        Vec2::new(half, half),
        Vec2::new(-half, half),
    ])
}

#[test]
fn lofted_freeform_passage_iges_round_trip_keeps_volume_and_hole() {
    let ring = |r| Region2 {
        outer: square(r),
        holes: vec![square(r * 0.5)],
    };
    let sections = [
        (Plane::XY, ring(20.0)),
        (Plane::XY.offset(20.0), ring(10.0)),
        (Plane::XY.offset(40.0), ring(20.0)),
    ];
    let mut body = loft_regions(&sections).unwrap();
    // Integral of 3 * (10 + 10(2t-1)^2)^2 over a 40 mm height.
    let expected_volume = 22_400.0;
    let expected_area = measure(&body).unwrap().area;
    for _ in 0..2 {
        let text = iges_export_bodies(
            &[ExportBody {
                name: "Lofted passage".into(),
                body: &body,
                color: Some([0.25, 0.5, 0.75]),
            }],
            &StepHeader::default(),
        )
        .unwrap();
        assert!(
            text.lines().any(|line| {
                line.as_bytes().get(72) == Some(&b'D') && line[..8].trim() == "128"
            })
        );
        let imported = iges_import(&text).unwrap();
        assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
        assert_eq!(imported.bodies.len(), 1);
        let item = imported.bodies.into_iter().next().unwrap();
        assert!(item.closed);
        assert_eq!(item.name, "Lofted passage");
        assert_eq!(item.color, Some([0.25, 0.5, 0.75]));
        body = item.body;
        let m = measure(&body).unwrap();
        assert!(
            (m.volume - expected_volume).abs() / expected_volume < 1e-3,
            "volume {} vs {expected_volume}",
            m.volume
        );
        assert!(
            (m.area - expected_area).abs() / expected_area < 1e-3,
            "area {} vs {expected_area}",
            m.area
        );
        assert_eq!(body.shell_count(), 1);
        assert!(
            !body
                .tessellate(0.001)
                .unwrap()
                .contains(solidcraft_geom::Vec3::new(0.0, 0.0, 10.0)),
            "the passage was filled"
        );
    }
}
