use solidcraft_kernel::{iges_import, measure};

/// An IGES file from (type, form, parameters) entities, in order (pointers are 2k + 1).
fn iges_file(ents: &[(i64, i64, String)]) -> String {
    let placed: Vec<(i64, i64, String, i64)> = ents.iter().map(|(t, f, p)| (*t, *f, p.clone(), 0)).collect();
    iges_file_placed(&placed)
}

/// Like [`iges_file`], with each entity's transformation matrix pointer (0 for none).
fn iges_file_placed(ents: &[(i64, i64, String, i64)]) -> String {
    let mut out = vec![format!("{:<72}S{:>7}", "test", 1), format!("{:<72}G{:>7}", "1H,,1H;,,,,,,,,,,,1.,2,2HMM,,,,1.E-6;", 1)];
    let mut p_lines: Vec<(usize, String)> = Vec::new();
    let mut starts = Vec::new();
    for (k, (t, _, p, _)) in ents.iter().enumerate() {
        starts.push(p_lines.len() + 1);
        let text = format!("{t},{p};");
        let chars: Vec<char> = text.chars().collect();
        for c in chars.chunks(64) {
            p_lines.push((2 * k + 1, c.iter().collect()));
        }
    }
    for (k, (t, form, _, xf)) in ents.iter().enumerate() {
        let count = p_lines.iter().filter(|(d, _)| *d == 2 * k + 1).count();
        out.push(format!("{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}D{:>7}", t, starts[k], 0, 0, 0, 0, xf, 0, "00000000", 2 * k + 1));
        out.push(format!("{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}D{:>7}", t, 0, 0, count, form, 0, 0, "", 0, 2 * k + 2));
    }
    for (i, (d, l)) in p_lines.iter().enumerate() {
        out.push(format!("{l:<64}{d:>8}P{:>7}", i + 1));
    }
    out.push(format!("{:<72}T{:>7}", "", 1));
    out.join("\n")
}

/// Six independent, full-domain Type 128 patches sharing the boundaries of one box.
/// Adding a separate point changes only DE numbering. Wrapping each with Type 144
/// controls for preserving genuine references to the six carrier surfaces.
fn bare_spline_box(reserve_first_de: bool, wrap: bool) -> String {
    let c = |i: usize| [if i & 1 == 0 { 0.0 } else { 10.0 }, if i & 2 == 0 { 0.0 } else { 20.0 }, if i & 4 == 0 { 0.0 } else { 30.0 }];
    let f = |p: [f64; 3]| format!("{:?},{:?},{:?}", p[0], p[1], p[2]);
    let mut ents = Vec::new();
    if reserve_first_de {
        ents.push((116, 0, "0.0,0.0,0.0,0".into()));
    }
    for [a, b, d, e] in [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]] {
        let p = format!("1,1,1,1,0,0,1,0,0,0.,0.,1.,1.,0.,0.,1.,1.,1.,1.,1.,1.,{},{},{},{},0.,1.,0.,1.", f(c(a)), f(c(b)), f(c(e)), f(c(d)));
        ents.push((128, 0, p));
    }
    if wrap {
        let start = if reserve_first_de { 3 } else { 1 };
        for seq in (start..start + 12).step_by(2) {
            ents.push((144, 0, format!("{seq},0,0,0")));
        }
    }
    iges_file(&ents)
}

fn assert_complete_spline_box(text: &str) {
    let parsed = iges_import(text).unwrap();
    assert_eq!(parsed.bodies.len(), 1, "{:?}", parsed.warnings);
    let body = &parsed.bodies[0];
    let m = measure(&body.body).unwrap();
    eprintln!("shell {} faces, closed={}, volume={}, warning={:?}", body.file_faces, body.closed, m.volume, parsed.warnings);
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    assert!(body.closed);
    assert_eq!(body.file_faces, 6);
    assert!((m.volume - 6000.0).abs() < 1e-7);
    assert!((m.area - 2200.0).abs() < 1e-7);
}

#[test]
fn spline_surface_de_numbers_do_not_alias_spline_degrees() {
    assert_complete_spline_box(&bare_spline_box(true, false));
    assert_complete_spline_box(&bare_spline_box(false, false));
}

#[test]
fn genuine_iges_trim_carrier_is_not_imported_as_a_second_face() {
    assert_complete_spline_box(&bare_spline_box(false, true));
}

#[test]
fn unsupported_offset_does_not_silently_import_its_base_surface() {
    let carrier = "1,1,1,1,0,0,1,0,0,0.,0.,1.,1.,0.,0.,1.,1.,1.,1.,1.,1.,0.,0.,0.,10.,0.,0.,0.,20.,0.,10.,20.,0.,0.,1.,0.,1.";
    let text = iges_file(&[(128, 0, carrier.into()), (140, 0, "0.0,0.0,1.0,2.0,1".into())]);
    assert!(iges_import(&text).is_err());
}
