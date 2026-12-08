//! IGES-only analytic boundary, output and partial-import regressions.
use nodes::kernel_bridge as kb;
use solidcraft_geom::{Loop2, Plane, Region2, Seg2, Vec2, Vec3};
use solidcraft_kernel::{ExportBody, StepHeader, box_solid, iges_export_bodies, iges_import, measure};
use std::f64::consts::{FRAC_PI_2, PI};
use std::fmt::Write as _;

const MM: &str = include_str!("fixtures/iges_mixed_boundary/sector-mm.igs");
const CM: &str = include_str!("fixtures/iges_mixed_boundary/sector-cm.igs");
const RULED: &str = include_str!("fixtures/iges_mixed_boundary/ruled-unsupported.igs");

fn go() -> bool {
    false
}

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} != {expected} (tolerance {tolerance})"
    );
}

#[test]
fn authored_annular_sector_keeps_arc_line_rational_curve_and_scale() {
    for (fixture, scale) in [(MM, 1.0_f64), (CM, 10.0_f64)] {
        let (translated, warnings) = solidcraft_kernel::iges_to_step(fixture).unwrap();
        assert!(translated.contains("CIRCLE("));
        assert!(translated.contains("LINE("));
        assert!(translated.contains("RATIONAL_B_SPLINE_CURVE("));
        assert!(translated.contains("PLANE("));
        assert!(
            warnings.iter().any(|w| w.contains("open body")),
            "{warnings:?}"
        );
        assert!(
            warnings.iter().all(|w| w.contains("open body")),
            "{warnings:?}"
        );
        let import = iges_import(fixture).unwrap();
        assert_eq!(import.bodies.len(), 1, "{:?}", import.warnings);
        let sheet = &import.bodies[0];
        assert!(!sheet.closed);
        assert_eq!(sheet.file_faces, 1);
        let m = measure(&sheet.body).unwrap();
        // Area of a quarter annulus: pi/4 * (4^2 - 2^2).
        close(m.area, 3.0 * PI * scale.powi(2), 0.03 * scale.powi(2));
        assert!(m.bbox.min.dist(Vec3::ZERO) < 0.02 * scale);
        assert!(
            m.bbox
                .max
                .dist(Vec3::new(4.0 * scale, 4.0 * scale, 0.0))
                < 0.02 * scale
        );
        // The strict NODES entry point rejects even a deliberately open body
        // when the underlying reader reports a warning.
        let error = kb::iges_import_document(fixture, &go).err().unwrap();
        assert!(error.contains("open body"), "{error}");
    }
}

#[test]
fn unsupported_ruled_surface_alone_cannot_report_success() {
    let error = iges_import(RULED).err().unwrap().to_string();
    assert!(error.contains("ruled surfaces are not read"), "{error}");
    assert!(kb::iges_import_document(RULED, &go).is_err());
}

// Append an independently authored ruled surface to a clean exported solid.
// The two directrices and the wrapper are new DEs; no existing pointer changes.
fn append_ruled(source: &str) -> String {
    let lines: Vec<_> = source.lines().collect();
    let count = |section: u8| lines.iter().filter(|l| l.as_bytes()[72] == section).count();
    let (s, g, d, p) = (count(b'S'), count(b'G'), count(b'D'), count(b'P'));
    let de = |index: usize| d + 2 * index + 1;
    let entities = [
        (110, "20,0,0,22,0,0".to_owned()),
        (110, "20,3,0,22,3,0".to_owned()),
        (118, format!("{},{},0,1", de(0), de(1))),
        (144, format!("{},0,0,0", de(2))),
    ];
    let mut out = String::new();
    for l in &lines {
        if matches!(l.as_bytes()[72], b'S' | b'G' | b'D') {
            writeln!(out, "{l}").unwrap();
        }
    }
    for (i, (typ, _)) in entities.iter().enumerate() {
        let status = if i == 3 { "00000000" } else { "00010000" };
        writeln!(
            out,
            "{typ:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{status}D{:>7}",
            p + i + 1,
            0,
            0,
            0,
            0,
            0,
            0,
            de(i)
        )
        .unwrap();
        writeln!(
            out,
            "{typ:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}D{:>7}",
            0,
            0,
            1,
            0,
            0,
            0,
            "",
            0,
            de(i) + 1
        )
        .unwrap();
    }
    for l in &lines {
        if l.as_bytes()[72] == b'P' {
            writeln!(out, "{l}").unwrap();
        }
    }
    for (i, (typ, params)) in entities.iter().enumerate() {
        let data = format!("{typ},{params};");
        assert!(data.len() <= 64);
        writeln!(out, "{data:<64}{:>8}P{:>7}", de(i), p + i + 1).unwrap();
    }
    let counts = format!("S{s:>7}G{g:>7}D{:>7}P{:>7}", d + 8, p + 4);
    writeln!(out, "{counts:<72}T{:>7}", 1).unwrap();
    assert!(out.lines().all(|l| l.len() == 80));
    out
}

fn export(body: &solidcraft_kernel::Body) -> String {
    iges_export_bodies(
        &[ExportBody {
            name: "Boundary audit".into(),
            body,
            color: None,
        }],
        &StepHeader::default(),
    )
    .unwrap()
}

#[test]
fn mixed_solid_and_unsupported_surface_retains_only_diagnostic_partial_result() {
    let body = box_solid(Vec3::ZERO, Vec3::new(4.0, 5.0, 6.0)).unwrap();
    let source = export(&body);
    assert!(kb::iges_import_document(&source, &go).is_ok());
    let mixed = append_ruled(&source);
    let import = iges_import(&mixed).unwrap();
    assert_eq!(import.bodies.len(), 1, "{:?}", import.warnings);
    assert!(import.bodies[0].closed);
    assert!(
        import
            .warnings
            .iter()
            .any(|w| w.contains("ruled surfaces are not read")),
        "{:?}",
        import.warnings
    );
    close(measure(&import.bodies[0].body).unwrap().volume, 120.0, 1e-6);
    for error in [
        kb::iges_import_document(&mixed, &go).err().unwrap(),
        kb::iges_import(&mixed, &go).err().unwrap(),
    ] {
        assert!(error.contains("厳密読み込みを中止"), "{error}");
        assert!(error.contains("ruled surfaces are not read"), "{error}");
    }
}

#[test]
fn mixed_boundary_prism_export_preserves_curve_types_and_analytic_volume() {
    // An arc, a line and a genuine polynomial cubic (not a circular conic).
    let profile = Region2 {
        outer: Loop2 {
            segs: vec![
                Seg2::Arc {
                    center: Vec2::ZERO,
                    radius: 4.0,
                    start: 0.0,
                    sweep: FRAC_PI_2,
                },
                Seg2::Line {
                    a: Vec2::new(0.0, 4.0),
                    b: Vec2::ZERO,
                },
                Seg2::Cubic {
                    p0: Vec2::ZERO,
                    p1: Vec2::new(0.0, -2.0),
                    p2: Vec2::new(4.0, -2.0),
                    p3: Vec2::new(4.0, 0.0),
                },
            ],
        },
        holes: vec![],
    };
    let body = solidcraft_kernel::extrude(&Plane::XY, &[profile], 0.0, 5.0)
        .unwrap()
        .remove(0);
    // The cubic has x=4(3t^2-2t^3), y=-6t(1-t).
    // Integral of -y dx is 144 * integral(t^2(1-t)^2) = 4.8.
    let expected = 5.0 * (4.0 * PI + 4.8);
    close(measure(&body).unwrap().volume, expected, expected * 0.003);
    let mut text = export(&body);
    for _ in 0..2 {
        assert!(text.lines().all(|l| l.is_ascii() && l.len() == 80));
        let global = text
            .lines()
            .filter(|l| l.as_bytes()[72] == b'G')
            .map(|l| &l[..72])
            .collect::<String>();
        // G13=1 (model-space scale), G14=2 (mm), G15=MM. The
        // exporter wraps only between fields, so discard record padding.
        assert!(global.replace(' ', "").contains(",1.0,2,2HMM,"));
        let types: Vec<u32> = text
            .lines()
            .filter(|l| l.as_bytes()[72] == b'D')
            .step_by(2)
            .map(|l| l[..8].trim().parse().unwrap())
            .collect();
        for typ in [100, 110, 126, 186, 190] {
            assert!(types.contains(&typ), "missing type {typ}: {types:?}");
        }
        let doc = kb::iges_import_document(&text, &go).unwrap();
        assert_eq!(doc.bodies.len(), 1);
        assert!(doc.bodies[0].closed);
        let m = measure(&doc.bodies[0].body).unwrap();
        close(m.volume, expected, expected * 0.003);
        assert!(m.bbox.min.dist(Vec3::new(0.0, -1.5, 0.0)) < 0.05);
        assert!(m.bbox.max.dist(Vec3::new(4.0, 4.0, 5.0)) < 0.05);
        text = export(&doc.bodies[0].body);
    }
}
