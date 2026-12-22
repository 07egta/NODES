use super::*;
use crate::{Body, BoolOp, ExportBody, StepHeader, boolean, box_solid, cylinder, fillet, iges_export_bodies, measure, sphere, torus};
use solidcraft_geom::Vec3;

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs().max(1e-9)
}

fn conic_ellipse_fixture(conic: &str, from: [f64; 2], to: [f64; 2], full: bool) -> String {
    let plane = (108, 0, "0.,0.,1.,0.,0,0.,0.,0.,0.".into());
    let ellipse = (104, 1, format!("{conic},0.,{},{},{},{}", from[0], from[1], to[0], to[1]));
    let mut items = vec![plane, ellipse];
    let boundary = if full {
        3
    } else {
        items.push((110, 0, format!("{},{},0.,{},{},0.", to[0], to[1], from[0], from[1])));
        items.push((102, 0, "2,3,5".into()));
        7
    };
    let cos = 2 * items.len() + 1;
    items.push((142, 0, format!("0,1,0,{boundary},2")));
    items.push((144, 0, format!("1,1,0,{cos}")));
    iges_file(&items)
}

#[test]
fn rotated_and_translated_conic_coefficients_make_an_exact_iges_ellipse() {
    const ROTATED: &str = "52.,-72.,73.,-240.,-3680.,76300.";
    const NEGATED: &str = "-52.,72.,-73.,240.,3680.,-76300.";
    let major = [34.8, 43.6];
    let minor = [28.2, 42.4];
    let cases = [
        ("canonical full", "1.,0.,4.,0.,0.,-36.", [6., 0.], [6., 0.], true, 18.0 * std::f64::consts::PI),
        ("oblique full", ROTATED, major, major, true, 18.0 * std::f64::consts::PI),
        ("oblique half", ROTATED, major, [25.2, 36.4], false, 9.0 * std::f64::consts::PI),
        ("oblique quarter (counterclockwise)", ROTATED, major, minor, false, 9.0 * (std::f64::consts::FRAC_PI_2 - 1.0)),
        ("negated coefficients, same quarter", NEGATED, major, minor, false, 9.0 * (std::f64::consts::FRAC_PI_2 - 1.0)),
    ];
    for (label, co, start, end, full, want) in cases {
        let source = conic_ellipse_fixture(co, start, end, full);
        let parsed = iges_import(&source).unwrap_or_else(|e| panic!("{label}: {e}"));
        let [body] = parsed.bodies.as_slice() else { panic!("{label}: {:?}", parsed.warnings) };
        assert!(!body.closed && body.file_faces == 1);
        let m = measure(&body.body).unwrap();
        assert!(rel(m.area, want) < 1e-3, "{label}: {} vs {want}", m.area);
        if label == "oblique full" {
            let x = 5.126402247;
            let y = 4.326661531;
            assert!((m.bbox.min.x - (30.0 - x)).abs() < 0.015);
            assert!((m.bbox.max.y - (40.0 + y)).abs() < 0.015);
        }
        eprintln!("{label}: area={:.8}, analytic={want:.8}; bounds={:?}", m.area, m.bbox);
    }
}

#[test]
fn conic_ellipse_does_not_invent_geometry_for_nonelliptical_coefficients() {
    for co in ["1.,0.,-1.,0.,0.,-1.", "1.,2.,1.,0.,0.,-1.", "1.,0.,1.,0.,0.,1."] {
        let input = conic_ellipse_fixture(co, [1., 0.], [1., 0.], true);
        assert!(iges_import(&input).is_err(), "{co}");
    }
}

/// Export a body to IGES and read it back: same volume and area, its name and colour.
fn round_trip(b: &Body) -> crate::StepImport {
    let body = ExportBody { name: "Bracket left 1".into(), body: b, color: Some([1.0, 0.5, 0.0]) };
    let text = iges_export_bodies(&[body], &StepHeader { file_name: "t.igs".into(), ..Default::default() }).unwrap();
    for l in text.lines() {
        assert_eq!(l.chars().count(), 80, "{l}");
    }
    let imp = iges_import(&text).unwrap();
    assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
    assert_eq!(imp.bodies.len(), 1);
    let (m0, m1) = (measure(b).unwrap(), measure(&imp.bodies[0].body).unwrap());
    assert!(rel(m1.volume, m0.volume) < 1e-3, "volume {} vs {}", m1.volume, m0.volume);
    assert!(rel(m1.area, m0.area) < 1e-3, "area {} vs {}", m1.area, m0.area);
    assert!(imp.bodies[0].closed);
    assert_eq!(imp.bodies[0].name, "Bracket left 1");
    assert_eq!(imp.bodies[0].color, Some([1.0, 0.5, 0.0]));
    imp
}

#[test]
fn primitives_round_trip_through_iges() {
    round_trip(&box_solid(Vec3::ZERO, Vec3::new(10.0, 20.0, 30.0)).unwrap());
    round_trip(&cylinder(Vec3::new(1.0, 2.0, 3.0), Vec3::new(0.0, 1.0, 1.0), 5.0, 12.0).unwrap());
    round_trip(&sphere(Vec3::new(1.0, 2.0, 3.0), 10.0).unwrap());
    round_trip(&torus(Vec3::ZERO, 20.0, 4.0).unwrap());
}

#[test]
fn features_round_trip_through_iges() {
    let plate = box_solid(Vec3::ZERO, Vec3::new(40.0, 30.0, 10.0)).unwrap();
    let pin = cylinder(Vec3::new(20.0, 15.0, -1.0), Vec3::Z, 5.0, 12.0).unwrap();
    let holed = boolean(&plate, &pin, BoolOp::Cut).unwrap().unwrap();
    round_trip(&holed);
    round_trip(&fillet(&plate, &[Vec3::new(20.0, 0.0, 10.0)], 3.0).unwrap());
}

/// Hostile files fail cleanly: garbage, truncation, missing and circular references, huge
/// counts.
#[test]
fn hostile_iges_never_panics() {
    let good = iges_export_bodies(
        &[ExportBody { name: "B".into(), body: &box_solid(Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0)).unwrap(), color: None }],
        &StepHeader::default(),
    )
    .unwrap();
    let mut cases: Vec<String> = vec![String::new(), "garbage".into(), "\u{0}\u{ff}".into(), good[..good.len() / 2].to_string()];
    // Every parameter line with its numbers bumped, scrambled or blown up.
    for (k, f) in [|s: &str| s.replace('1', "9"), |s: &str| s.replace(',', ";"), |s: &str| s.replace("0,", "999999999,")].iter().enumerate() {
        let t: String = good
            .lines()
            .map(|l| if l.as_bytes().get(72) == Some(&b'P') && l.len() >= 64 { format!("{}{}", f(&l[..64]), &l[64..]) } else { l.to_string() })
            .collect::<Vec<_>>()
            .join("\n");
        let _ = k;
        cases.push(t);
    }
    // A transformation and a composite curve that refer to themselves.
    cases.push(
        [
            format!("{:<72}S{:>7}", "", 1),
            format!("{:<72}G{:>7}", "1H,,1H;;", 1),
            format!("{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}D{:>7}", 124, 1, 0, 0, 0, 0, 1, 0, "00000000", 1),
            format!("{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}D{:>7}", 124, 0, 0, 1, 0, 0, 0, "", 0, 2),
            format!("{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}D{:>7}", 102, 2, 0, 0, 0, 0, 1, 0, "00000000", 3),
            format!("{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}D{:>7}", 102, 0, 0, 1, 0, 0, 0, "", 0, 4),
            format!("{:<64}{:>8}P{:>7}", "124,1.,0.,0.,0.,0.,1.,0.,0.,0.,0.,1.,0.;", 1, 1),
            format!("{:<64}{:>8}P{:>7}", "102,1,3;", 3, 2),
            format!("{:<72}T{:>7}", "S      1G      1D      4P      2", 1),
        ]
        .join("\n"),
    );
    for c in cases {
        let r = std::panic::catch_unwind(|| iges_import(&c).map(|i| i.bodies.len()));
        assert!(r.is_ok(), "panicked on a hostile file");
    }
}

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

fn transformed_circular_sector(matrices: &[(i64, &str, i64)], start: [f64; 2], end: [f64; 2]) -> String {
    let mut ents: Vec<(i64, i64, String, i64)> = matrices.iter().map(|(form, p, xf)| (124, *form, (*p).into(), *xf)).collect();
    let plane = 2 * ents.len() + 1;
    let arc = plane + 2;
    let last = arc + 2;
    let first = last + 2;
    let loop_id = first + 2;
    let cos = loop_id + 2;
    ents.extend([
        (108, 0, "0.,0.,1.,0.,0,0.,0.,0.,0.".into(), 0),
        (100, 0, "0.,0.,0.,10.,0.,0.,10.".into(), 2 * matrices.len() as i64 - 1),
        (110, 0, format!("{},{},0.,30.,40.,0.", end[0], end[1]), 0),
        (110, 0, format!("30.,40.,0.,{},{},0.", start[0], start[1]), 0),
        (102, 0, format!("3,{arc},{last},{first}"), 0),
        (142, 0, format!("0,{plane},0,{loop_id},2"), 0),
        (144, 0, format!("{plane},1,0,{cos}"), 0),
    ]);
    let file = iges_file_placed(&ents);
    let lines = file.lines().collect::<Vec<_>>();
    let p = lines.iter().filter(|l| l.as_bytes().get(72) == Some(&b'P')).count();
    let term = format!("S{:>7}G{:>7}D{:>7}P{:>7}", 1, 1, ents.len() * 2, p);
    format!("{}\n{term:<72}T{:>7}\n", lines[..lines.len() - 1].join("\n"), 1)
}

#[test]
fn mirror_circular_sector_keeps_iges_arc_interval() {
    // IGES 124 form 0 is right-handed; form 1 is left-handed.
    // The local arc keeps its +X→+Y interval despite either matrix's handedness.
    let rotation = (0, "0.,-1.,0.,30.,1.,0.,0.,40.,0.,0.,1.,0.", 0);
    let reflection = (1, "1.,0.,0.,30.,0.,-1.,0.,40.,0.,0.,1.,0.", 0);
    let child_reflection = (1, "1.,0.,0.,0.,0.,-1.,0.,0.,0.,0.,1.,0.", 1);
    for (case, matrices, start, end, min, max) in [
        ("proper rotation", vec![rotation], [30.0, 50.0], [20.0, 40.0], [20.0, 40.0], [30.0, 50.0]),
        ("one reflection", vec![reflection], [40.0, 40.0], [30.0, 30.0], [30.0, 30.0], [40.0, 40.0]),
        ("two reflections", vec![reflection, child_reflection], [40.0, 40.0], [30.0, 50.0], [30.0, 40.0], [40.0, 50.0]),
    ] {
        let input = transformed_circular_sector(&matrices, start, end);
        let imp = iges_import(&input).unwrap_or_else(|e| panic!("{case}: {e}"));
        let [body] = imp.bodies.as_slice() else {
            panic!("{case}: {:?}", imp.warnings);
        };
        let m = measure(&body.body).unwrap();
        eprintln!("{case}: area={:.8}, bounds={:?}, warnings={:?}", m.area, m.bbox, imp.warnings);
        assert!(!body.closed && body.file_faces == 1, "{case}: {:?}", imp.warnings);
        assert!(rel(m.area, 25.0 * std::f64::consts::PI) < 1e-3, "{case}: area={}", m.area);
        assert!((m.bbox.min.x - min[0]).abs() < 1e-4 && (m.bbox.min.y - min[1]).abs() < 1e-4, "{case}");
        assert!((m.bbox.max.x - max[0]).abs() < 1e-4 && (m.bbox.max.y - max[1]).abs() < 1e-4, "{case}");
    }
}

#[test]
fn mirror_circular_sector_solid_keeps_volume() {
    for (case, input) in
        [("control", include_str!("fixtures/control-quarter-solid.igs")), ("reflected", include_str!("fixtures/mirrored-quarter-solid.igs"))]
    {
        let imp = iges_import(input).unwrap_or_else(|e| panic!("{case}: {e}"));
        let [body] = imp.bodies.as_slice() else {
            panic!("{case}: {:?}", imp.warnings);
        };
        let m = measure(&body.body).unwrap();
        eprintln!("{case}: volume={}, closed={}, faces={}, warnings={:?}", m.volume, body.closed, body.file_faces, imp.warnings);
        assert!(body.closed && body.file_faces == 5 && imp.warnings.is_empty(), "{case}: {:?}", imp.warnings);
        assert!(rel(m.volume, 125.0 * std::f64::consts::PI) < 2e-3, "{case}: volume={}", m.volume);
    }
}

/// A spherical cap written the way analytic IGES exports write one: a surface of revolution
/// (120) whose generatrix is a short circular arc (100) centred on the axis, turned into the
/// meridian plane by its transformation matrix (124), trimmed by a circle round the axis. The arc
/// is only the part of the circle the cap needs; read as the whole circle, the revolution was a
/// whole sphere twice over and the cap meshed as the full ball.
#[test]
fn an_arc_revolved_about_its_centre_is_a_cap_not_a_ball() {
    let (r, polar) = (50.0f64, 30f64.to_radians());
    let (rim_r, rim_z) = (r * polar.sin(), r * polar.cos());
    let ents: Vec<(i64, i64, String, i64)> = vec![
        // 1: the meridian plane: local x stays x, local y becomes z.
        (124, 0, "1.,0.,0.,0.,0.,0.,-1.,0.,0.,1.,0.,0.".into(), 0),
        // 3: the axis, 5: the arc from the rim (60° in its plane) to the pole (90°).
        (110, 0, "0.,0.,0.,0.,0.,1.".into(), 0),
        (100, 0, format!("0.,0.,0.,{:?},{:?},0.,{r:?}", rim_r, rim_z), 1),
        // 7: the surface, 9: the rim (a full circle at the cap's height), 11: on the surface.
        (120, 0, format!("3,5,0.,{:?}", std::f64::consts::TAU), 0),
        (100, 0, format!("{rim_z:?},0.,0.,{rim_r:?},0.,{rim_r:?},0."), 0),
        (142, 0, "0,7,0,9,2".into(), 0),
        // 13: the cap.
        (144, 0, "7,1,0,11".into(), 0),
    ];
    let imp = iges_import(&iges_file_placed(&ents)).unwrap();
    assert_eq!(imp.bodies.len(), 1, "{:?}", imp.warnings);
    let mesh = imp.bodies[0].body.tessellate(0.01).unwrap();
    let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
    for p in &mesh.positions {
        for (k, x) in [p.x, p.y, p.z].into_iter().enumerate() {
            lo[k] = lo[k].min(x);
            hi[k] = hi[k].max(x);
        }
    }
    for k in 0..2 {
        assert!((lo[k] + rim_r).abs() < 0.1 && (hi[k] - rim_r).abs() < 0.1, "cap is {lo:?} .. {hi:?}");
    }
    assert!((lo[2] - rim_z).abs() < 0.1 && (hi[2] - r).abs() < 0.1, "cap is {lo:?} .. {hi:?}");
    // Area of a cap: 2π r h.
    let area = measure(&imp.bodies[0].body).unwrap().area;
    let cap = std::f64::consts::TAU * r * (r - rim_z);
    assert!(rel(area, cap) < 1e-3, "area {area} vs {cap}");
}

/// An exported box inside a named group and nested subfigures, placed twice. The second
/// placement composes its translation and scale with a directory transformation.
fn assembly_file(form: i64, scale: f64) -> String {
    assembly_file_with(form, scale, "0.,-1.,0.,100.,1.,0.,0.,0.,0.,0.,1.,0.", false)
}

/// Like [`assembly_file`], with the Type 124 matrix chosen per test and attached either to the
/// second Type 408 instance or to the Type 308 definition it instantiates.
fn assembly_file_with(form: i64, scale: f64, matrix: &str, on_definition: bool) -> String {
    let body = box_solid(Vec3::ZERO, Vec3::new(2.0, 3.0, 4.0)).unwrap();
    let text = iges_export_bodies(&[ExportBody { name: "Body1".into(), body: &body, color: None }], &StepHeader::default()).unwrap();
    let f = parse(&text).unwrap();
    let mut ids: Vec<_> = f.des.keys().copied().collect();
    ids.sort_unstable();
    let solid = *ids.iter().find(|&&s| f.des[&s].typ == 186).unwrap();
    let mut transforms: HashMap<_, _> = f.des.iter().map(|(seq, d)| (*seq, d.xform)).collect();
    let mut ents: Vec<_> = ids
        .iter()
        .enumerate()
        .map(|(k, seq)| {
            assert_eq!(*seq, 2 * k + 1);
            let d = &f.des[seq];
            let p = f.params[seq]
                .iter()
                .skip(1)
                .map(|s| if s.is_empty() || num(s).is_some() { s.clone() } else { format!("{}H{s}", s.chars().count()) })
                .collect::<Vec<_>>()
                .join(",");
            (d.typ, d.form, p)
        })
        .collect();
    let definition = 2 * ents.len() + 1;
    ents.push((308, 0, format!("0,8HLead rod,1,{solid}")));
    let first = 2 * ents.len() + 1;
    ents.push((408, 0, format!("{definition},10.,0.,0.,1.")));
    let rotation = 2 * ents.len() + 1;
    ents.push((124, 0, matrix.into()));
    let second = 2 * ents.len() + 1;
    ents.push((408, 0, format!("{definition},0.,20.,0.,{scale}")));
    transforms.insert(second, rotation as i64);
    if on_definition {
        transforms.insert(definition, rotation as i64);
    }
    let frame = 2 * ents.len() + 1;
    ents.push((308, 0, format!("1,5HFrame,2,{first},{second}")));
    let property = 2 * ents.len() + 1;
    ents.push((406, 15, "1,6HMotion".into()));
    ents.push((402, form, format!("1,{frame},0,1,{property}")));
    iges_file(&ents)
        .lines()
        .map(|line| {
            if line.as_bytes()[72] != b'D' {
                return line.to_string();
            }
            let seq: usize = line[73..80].trim().parse().unwrap();
            match transforms.get(&seq) {
                Some(xf) => format!("{}{:>8}{}", &line[..48], xf, &line[56..]),
                None => line.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn groups_and_subfigure_instances_keep_names_structure_and_placements() {
    for (form, scale) in [(1, 1.0), (7, 2.0), (14, 1.0), (15, 2.0)] {
        let imp = iges_import(&assembly_file(form, scale)).unwrap();
        assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
        assert_eq!(imp.bodies.len(), 2);
        assert_eq!(imp.tree.len(), 1);
        let motion = &imp.tree[0].children[0];
        assert_eq!(motion.name, "Motion");
        let frame = &motion.children[0];
        assert_eq!(frame.name, "Frame");
        assert_eq!(frame.children.len(), 2);
        assert!(frame.children.iter().all(|n| n.name == "Lead rod"));
        assert!(imp.bodies.iter().all(|b| b.path == ["Import", "Motion", "Frame", "Lead rod"]));
        assert_eq!(imp.bodies[0].source_item, imp.bodies[1].source_item);
        let a = measure(&imp.bodies[0].body).unwrap();
        let b = measure(&imp.bodies[1].body).unwrap();
        assert!(rel(a.volume, 24.0) < 1e-6 && rel(b.volume, 24.0 * scale.powi(3)) < 1e-6);
        assert!(a.bbox.min.dist(Vec3::new(10.0, 0.0, 0.0)) < 1e-6 && a.bbox.max.dist(Vec3::new(12.0, 3.0, 4.0)) < 1e-6);
        assert!(b.bbox.min.dist(Vec3::new(80.0 - 3.0 * scale, 0.0, 0.0)) < 1e-6);
        assert!(b.bbox.max.dist(Vec3::new(80.0, 2.0 * scale, 4.0 * scale)) < 1e-6);
    }
}

/// The six-face bilinear box from [`trimmed_box`] with one Type 124 (DE 1) attached to every
/// trimmed face (144) through its directory transformation pointer.
fn box_with_124(form: i64, matrix: &str) -> String {
    let mut ents: Vec<(i64, i64, String)> = vec![(124, form, matrix.into())];
    let faces = trimmed_box(&mut ents, 0.0);
    assert_eq!(faces.len(), 6);
    let placed: Vec<_> = ents
        .into_iter()
        .map(|(t, f, p)| {
            let xf = if t == 144 { 1 } else { 0 };
            (t, f, p, xf)
        })
        .collect();
    iges_file_placed(&placed)
}

#[test]
fn iges_type124_shear_and_singular_matrices_are_rejected() {
    // Columns (1,0,0), (1,1,0), (0,0,1): right-handed determinant 1, but axes are not
    // perpendicular, so the matrix contains a shear.
    let shear = "1.,1.,0.,0.,0.,1.,0.,0.,0.,0.,1.,0.";
    for on_definition in [false, true] {
        let error = iges_import(&assembly_file_with(1, 1.0, shear, on_definition)).unwrap_err().to_string();
        assert!(error.contains("Type 124") && error.contains("非直交") && error.contains("せん断"), "{error}");
    }
    let error = iges_import(&box_with_124(0, shear)).unwrap_err().to_string();
    assert!(error.contains("Type 124") && error.contains("非直交") && error.contains("せん断"), "{error}");

    for singular in ["0.,0.,0.,0.,0.,1.,0.,0.,0.,0.,1.,0.", "1.,0.,0.,0.,0.,0.,0.,0.,0.,0.,1.,0."] {
        let error = iges_import(&box_with_124(0, singular)).unwrap_err().to_string();
        assert!(error.contains("Type 124") && error.contains("特異"), "{error}");
        let error = iges_import(&assembly_file_with(1, 1.0, singular, false)).unwrap_err().to_string();
        assert!(error.contains("Type 124") && error.contains("特異"), "{error}");
    }
}

#[test]
fn iges_type124_non_finite_values_are_rejected() {
    for bad in ["NaN,0.,0.,0.,0.,1.,0.,0.,0.,0.,1.,0.", "1.,0.,0.,0.,0.,Inf,0.,0.,0.,0.,1.,0.", "1e999,0.,0.,0.,0.,1.,0.,0.,0.,0.,1.,0."] {
        let error = iges_import(&box_with_124(0, bad)).unwrap_err().to_string();
        assert!(error.contains("Type 124") && error.contains("非有限"), "{error}");
    }
}

#[test]
fn iges_type124_forms_and_handedness_are_validated() {
    let rotation = "0.,-1.,0.,0.,1.,0.,0.,0.,0.,0.,1.,0."; // right-handed, det +1
    let reflection = "1.,0.,0.,0.,0.,-1.,0.,0.,0.,0.,1.,0."; // left-handed, det -1
    for form in [10, 11, 12] {
        let error = iges_import(&box_with_124(form, rotation)).unwrap_err().to_string();
        assert!(error.contains("Type 124") && error.contains(&format!("Form {form}")), "{error}");
        assert!(error.contains("未対応") && error.contains("特殊"), "{error}");
    }
    let error = iges_import(&box_with_124(2, rotation)).unwrap_err().to_string();
    assert!(error.contains("Type 124") && error.contains("Form 2") && error.contains("未対応"), "{error}");
    let error = iges_import(&box_with_124(0, reflection)).unwrap_err().to_string();
    assert!(error.contains("Type 124") && error.contains("向き") && error.contains("右手系"), "{error}");
    let error = iges_import(&box_with_124(1, rotation)).unwrap_err().to_string();
    assert!(error.contains("Type 124") && error.contains("向き") && error.contains("左手系"), "{error}");
    // Matching form and handedness stay accepted.
    assert!(iges_import(&box_with_124(0, rotation)).is_ok());
    assert!(iges_import(&box_with_124(1, reflection)).is_ok());
}

#[test]
fn iges_type124_uniform_and_non_uniform_scales_preserve_representable_geometry() {
    for (label, matrix, scale) in
        [("uniform", "2.,0.,0.,0.,0.,2.,0.,0.,0.,0.,2.,0.", [2.0, 2.0, 2.0]), ("non-uniform", "2.,0.,0.,0.,0.,3.,0.,0.,0.,0.,4.,0.", [2.0, 3.0, 4.0])]
    {
        let imp = iges_import(&box_with_124(0, matrix)).unwrap_or_else(|e| panic!("{label}: {e}"));
        assert!(imp.warnings.is_empty(), "{label}: {:?}", imp.warnings);
        let [body] = imp.bodies.as_slice() else { panic!("{label}: expected one body") };
        assert!(body.closed && body.file_faces == 6, "{label}");
        let m = measure(&body.body).unwrap();
        let (w, d, h) = (10.0 * scale[0], 20.0 * scale[1], 30.0 * scale[2]);
        let area = 2.0 * (w * d + w * h + d * h);
        assert!(rel(m.volume, w * d * h) < 1e-6, "{label}: volume {} vs {}", m.volume, w * d * h);
        assert!(rel(m.area, area) < 1e-6, "{label}: area {} vs {area}", m.area);
        assert!(m.bbox.min.dist(Vec3::ZERO) < 1e-6, "{label}: min {:?}", m.bbox.min);
        assert!(m.bbox.max.dist(Vec3::new(w, d, h)) < 1e-6, "{label}: max {:?}", m.bbox.max);
    }
}

#[test]
fn iges_assembly_non_uniform_scale_is_exact() {
    let matrix = "2.,0.,0.,0.,0.,3.,0.,0.,0.,0.,4.,0.";
    let imp = iges_import(&assembly_file_with(1, 1.0, matrix, false)).unwrap();
    assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
    assert_eq!(imp.bodies.len(), 2);
    let a = measure(&imp.bodies[0].body).unwrap();
    let b = measure(&imp.bodies[1].body).unwrap();
    assert!(rel(a.volume, 24.0) < 1e-6, "first volume {}", a.volume);
    assert!(rel(b.volume, 24.0 * 2.0 * 3.0 * 4.0) < 1e-6, "second volume {}", b.volume);
    // The local translation (0, 20, 0) is applied before the 124 scale diag(2, 3, 4).
    assert!(b.bbox.min.dist(Vec3::new(0.0, 60.0, 0.0)) < 1e-6, "min {:?}", b.bbox.min);
    assert!(b.bbox.max.dist(Vec3::new(4.0, 69.0, 16.0)) < 1e-6, "max {:?}", b.bbox.max);
}

#[test]
fn iges_type124_non_uniform_scale_is_rejected_for_analytic_conics() {
    // An anisotropic scale turns the Type 100 circle into an ellipse; the analytic carrier
    // cannot represent it, so the geometry is rejected rather than approximated.
    let non_uniform = (0, "2.,0.,0.,0.,0.,3.,0.,0.,0.,0.,1.,0.", 0);
    let input = transformed_circular_sector(&[non_uniform], [30.0, 50.0], [20.0, 40.0]);
    let error = iges_import(&input).unwrap_err().to_string();
    assert!(error.contains("非一様") || error.contains("非等方"), "{error}");
    assert!(error.contains("Type 124") && error.contains("Type 100"), "{error}");
}

#[test]
fn invalid_assembly_references_and_counts_fail_before_geometry() {
    for (params, message) in [
        ("0,4HLoop,1,1".into(), "cyclic"),
        ("0,4HPart,1,999".into(), "missing entity"),
        ("0,4HPart,-1".into(), "negative IGES group size"),
        (format!("0,4HPart,{}", MAX_LIST + 1), "work limit"),
    ] {
        let error = iges_import(&iges_file(&[(308, 0, params)])).unwrap_err();
        assert!(matches!(&error, crate::KernelError::Invalid(text) if text.contains(message)), "{error}");
    }
    let mut chain = Vec::new();
    for k in 0..=MAX_DEPTH {
        chain.push((308, 0, if k == MAX_DEPTH { "0,4HPart,0".into() } else { format!("0,4HPart,1,{}", 2 * k + 3) }));
    }
    let error = iges_import(&iges_file(&chain)).unwrap_err();
    assert!(matches!(&error, crate::KernelError::Invalid(text) if text.contains("nesting is too deep")), "{error}");
    let members = "1,".repeat(100_000);
    let many = [(308, 0, "0,4HPart,0".into()), (308, 0, format!("1,5HFrame,100001,{members}1"))];
    let error = iges_import(&iges_file(&many)).unwrap_err();
    assert!(matches!(&error, crate::KernelError::Invalid(text) if text.contains("too many IGES assembly placements")), "{error}");
}

/// Six trimmed bilinear patches with line boundaries, forming a 10 × 20 × 30 box.
fn trimmed_box(ents: &mut Vec<(i64, i64, String)>, x: f64) -> Vec<usize> {
    let c = |i: usize| -> [f64; 3] {
        [x + if i & 1 != 0 { 10.0 } else { 0.0 }, if i & 2 != 0 { 20.0 } else { 0.0 }, if i & 4 != 0 { 30.0 } else { 0.0 }]
    };
    // Faces as corner quads (counter-clockwise seen from outside).
    let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    let mut faces = Vec::new();
    let fmt = |p: [f64; 3]| format!("{:?},{:?},{:?}", p[0], p[1], p[2]);
    for q in quads {
        let (a, b, cc, d) = (c(q[0]), c(q[1]), c(q[2]), c(q[3]));
        // Patch: u from a to b, v from a to d (normal (b - a) × (d - a) outward).
        let surf = format!("1,1,1,1,0,0,1,0,0,0.,0.,1.,1.,0.,0.,1.,1.,1.,1.,1.,1.,{},{},{},{},0.,1.,0.,1.", fmt(a), fmt(b), fmt(d), fmt(cc));
        ents.push((128, 0, surf));
        let s_de = 2 * ents.len() - 1;
        let mut lines = Vec::new();
        for (p0, p1) in [(a, b), (b, cc), (cc, d), (d, a)] {
            ents.push((110, 0, format!("{},{}", fmt(p0), fmt(p1))));
            lines.push(2 * ents.len() - 1);
        }
        ents.push((102, 0, format!("4,{}", lines.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","))));
        let comp = 2 * ents.len() - 1;
        ents.push((142, 0, format!("0,{s_de},0,{comp},2")));
        let cos = 2 * ents.len() - 1;
        ents.push((144, 0, format!("{s_de},1,0,{cos}")));
        faces.push(2 * ents.len() - 1);
    }
    faces
}

#[test]
fn trimmed_surfaces_sew_into_a_solid() {
    let mut ents = Vec::new();
    trimmed_box(&mut ents, 0.0);
    let imp = iges_import(&iges_file(&ents)).unwrap();
    assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
    assert!(imp.bodies[0].closed);
    let m = measure(&imp.bodies[0].body).unwrap();
    assert!(rel(m.volume, 6000.0) < 1e-6 && rel(m.area, 2200.0) < 1e-6, "{} {}", m.volume, m.area);
}

/// One part whose surfaces make two separate boxes: two solids, not one shell of two lumps
/// (closed edge by edge, but not connected, so it was read as an open body).
#[test]
fn separate_lumps_of_one_part_are_separate_solids() {
    let mut ents = Vec::new();
    let mut faces = trimmed_box(&mut ents, 0.0);
    faces.extend(trimmed_box(&mut ents, 100.0));
    let members = faces.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(",");
    ents.push((308, 0, format!("0,5HFrame,{},{members}", faces.len())));
    let imp = iges_import(&iges_file(&ents)).unwrap();
    assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
    assert_eq!(imp.bodies.len(), 2);
    for (body, x) in imp.bodies.iter().zip([0.0, 100.0]) {
        let m = measure(&body.body).unwrap();
        assert!(body.closed && rel(m.volume, 6000.0) < 1e-6, "{} {}", body.name, m.volume);
        assert!(m.bbox.min.dist(Vec3::new(x, 0.0, 0.0)) < 1e-6, "{} at {:?}", body.name, m.bbox.min);
    }
}

/// Trim pieces whose ends miss each other by a hundredth of a millimetre, far past the file's
/// stated resolution: the loop is closed and the box sews into a solid. A gap of half a
/// millimetre is no corner written loosely, and stays open.
#[test]
fn linear_iges_paths_charge_all_attempted_segments_without_double_counting() {
    for (payload, expected) in [("1,5,0.,0.,0.,1.,0.,2.,0.,3.,0.,4.,0.", 4), ("1,5,0.,0.,0.,0.,0.,0.,0.,0.,0.,0.,0.", 0)] {
        let text = iges_file(&[(106, 11, payload.into())]);
        let f = parse(&text).unwrap();
        let mut tr = Tr {
            f: &f,
            o: Out { lines: Vec::new() },
            warnings: Vec::new(),
            tol: 1e-6,
            surf_cache: HashMap::new(),
            curve_work: MAX_CURVE_WORK - 5,
            composites: Vec::new(),
            snapped: 0.0,
        };
        assert_eq!(tr.curve(1, &Xf::ID, 0).unwrap().len(), expected);
        assert_eq!(tr.curve_work, MAX_CURVE_WORK); // one visit, four potential segments
        assert!(tr.curve(1, &Xf::ID, 0).err().unwrap().contains("too complex"));
    }
}

#[test]
fn trim_loops_with_small_gaps_still_close() {
    let with_gap = |gap: f64| {
        let mut ents = Vec::new();
        trimmed_box(&mut ents, 0.0);
        // The edge from (0, 0, 0) towards (0, 20, 0) stops `gap` short of that corner, in both
        // faces that run along it (the first face's first line, the fifth face's last).
        ents[1].2 = format!("0.,0.,0.,0.,{:?},0.", 20.0 - gap);
        ents[36].2 = format!("0.,{:?},0.,0.,0.,0.", 20.0 - gap);
        iges_import(&iges_file(&ents))
    };
    let imp = with_gap(0.01).unwrap();
    assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
    assert!(imp.bodies[0].closed);
    let m = measure(&imp.bodies[0].body).unwrap();
    assert!(rel(m.volume, 6000.0) < 1e-3 && rel(m.area, 2200.0) < 1e-3, "{} {}", m.volume, m.area);
    if let Ok(imp) = with_gap(0.5) {
        assert!(imp.bodies.iter().all(|b| !b.closed), "a 0.5 mm gap was closed");
    }
}

#[test]
fn surfaces_in_separate_groups_remain_separate_parts() {
    let mut ents = Vec::new();
    for (name, x) in [("Left", 0.0), ("Right", 100.0)] {
        let faces = trimmed_box(&mut ents, x);
        let members = faces.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(",");
        ents.push((308, 0, format!("0,{}H{name},{},{members}", name.len(), faces.len())));
    }
    let imp = iges_import(&iges_file(&ents)).unwrap();
    assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
    assert_eq!(imp.bodies.len(), 2);
    assert_eq!(imp.tree[0].children.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["Left", "Right"]);
    for (body, x) in imp.bodies.iter().zip([0.0, 100.0]) {
        let m = measure(&body.body).unwrap();
        assert!(body.closed && rel(m.volume, 6000.0) < 1e-6 && rel(m.area, 2200.0) < 1e-6);
        assert!(m.bbox.min.dist(Vec3::new(x, 0.0, 0.0)) < 1e-6 && m.bbox.max.dist(Vec3::new(x + 10.0, 20.0, 30.0)) < 1e-6);
    }
}

#[test]
fn a_drill_point_round_trips_through_iges() {
    // A blind hole with a cone tip: the tip's face closes at its apex (its seam runs out to the
    // apex and straight back).
    use solidcraft_geom::{Loop2, Plane, Region2, Vec2};
    let plate = box_solid(Vec3::new(-20.0, -15.0, 0.0), Vec3::new(20.0, 15.0, 10.0)).unwrap();
    let profile =
        Region2 { outer: Loop2::polygon(&[Vec2::new(0.0, 2.0), Vec2::new(4.0, 5.0), Vec2::new(4.0, 11.0), Vec2::new(0.0, 11.0)]), holes: vec![] };
    let plane = Plane { y: Vec3::Z, ..Plane::XZ }; // Positive profile heights are world +Z.
    let hole = crate::revolve(&plane, &[profile], Vec2::ZERO, Vec2::new(0.0, 1.0), std::f64::consts::TAU).unwrap().pop().unwrap();
    let drilled = boolean(&plate, &hole, BoolOp::Cut).unwrap().unwrap();
    let v = 12000.0 - std::f64::consts::PI * 16.0 * (5.0 + 1.0);
    assert!(rel(measure(&drilled).unwrap().volume, v) < 1e-3);
    round_trip(&drilled);
}

/// A composite curve (102) names its children by pointer, and nothing stops a tree whose every
/// node names the same child twice. Twenty levels under the depth cap is a million leaf visits
/// and thirty is 2^30; only counting the work sees that, because the depth never grows past the
/// cap and a node that yields no segment trips no bound on the output.
#[test]
fn composite_curve_fan_out_is_bounded() {
    let quad = |z: f64| {
        let c = [[0.0, 0.0, z], [10.0, 0.0, z], [10.0, 20.0, z], [0.0, 20.0, z]];
        let fmt = |p: [f64; 3]| format!("{:?},{:?},{:?}", p[0], p[1], p[2]);
        format!("1,1,1,1,0,0,1,0,0,0.,0.,1.,1.,0.,0.,1.,1.,1.,1.,1.,1.,{},{},{},{},0.,1.,0.,1.", fmt(c[0]), fmt(c[1]), fmt(c[3]), fmt(c[2]))
    };
    let mut ents: Vec<(i64, i64, String)> = vec![(128, 0, quad(0.0)), (110, 0, "0.,0.,0.,10.,0.,0.".into())];
    let (surface, mut child) = (1, 3);
    // Twenty composites, each naming the one below it twice.
    for _ in 0..20 {
        ents.push((102, 0, format!("2,{child},{child}")));
        child = 2 * ents.len() - 1;
    }
    ents.push((142, 0, format!("0,{surface},0,{child},2")));
    let cos = 2 * ents.len() - 1;
    ents.push((144, 0, format!("{surface},1,0,{cos}")));

    let reported = match iges_to_step(&iges_file(&ents)) {
        Ok((_, warnings)) => warnings.join(" "),
        Err(error) => error,
    };
    // Check the work-budget rejection, not elapsed time: CI runs test binaries concurrently.
    assert!(reported.contains("too complex") || reported.contains("too many segments"), "{reported}");
}

/// Nothing stops directory entries from all naming the same parameter range, and each one
/// materialises it as its own string and token list. Ten thousand entries over a million
/// shared lines retained about a gigabyte each.
#[test]
fn directory_entries_cannot_share_their_way_past_the_file_size() {
    let mut out = vec![format!("{:<72}S{:>7}", "test", 1), format!("{:<72}G{:>7}", "1H,,1H;,,,,,,,,,,,1.,2,2HMM,,,,1.E-6;", 1)];
    // 1,000 entries, each claiming the same 2,000 parameter lines.
    for k in 0..1_000 {
        out.push(format!("{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}D{:>7}", 110, 1, 0, 0, 0, 0, 0, 0, "00000000", 2 * k + 1));
        out.push(format!("{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}D{:>7}", 110, 0, 0, 2_000, 0, 0, 0, "", 0, 2 * k + 2));
    }
    for i in 0..2_000 {
        out.push(format!("{:<64}{:>8}P{:>7}", "0.,0.,0.,1.,0.,0.;", 1, i + 1));
    }
    out.push(format!("{:<72}T{:>7}", "", 1));

    let t = std::time::Instant::now();
    let error = iges_to_step(&out.join("\n")).unwrap_err();
    assert!(error.contains("parameter data is too large"), "{error}");
    assert!(t.elapsed() < std::time::Duration::from_secs(10), "took {:?}", t.elapsed());
}

/// A curve on a surface (142) for a trimmed patch: model-space lines through `corners` with the
/// pieces `reversed` written end to start (as some exporters write composite trim curves), and
/// the same loop in the patch's parameter space through `uv`. Returns the 142's pointer.
fn trim_loop(ents: &mut Vec<(i64, i64, String)>, surface: usize, corners: &[[f64; 3]], uv: &[[f64; 2]], reversed: &[usize]) -> usize {
    let fmt = |p: [f64; 3]| format!("{:?},{:?},{:?}", p[0], p[1], p[2]);
    let mut model = Vec::new();
    let mut param = Vec::new();
    for k in 0..corners.len() {
        let (p0, p1) = (corners[k], corners[(k + 1) % corners.len()]);
        let (p0, p1) = if reversed.contains(&k) { (p1, p0) } else { (p0, p1) };
        ents.push((110, 0, format!("{},{}", fmt(p0), fmt(p1))));
        model.push(2 * ents.len() - 1);
        let (q0, q1) = (uv[k], uv[(k + 1) % uv.len()]);
        ents.push((110, 0, format!("{},{}", fmt([q0[0], q0[1], 0.0]), fmt([q1[0], q1[1], 0.0]))));
        param.push(2 * ents.len() - 1);
    }
    let list = |v: &[usize]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",");
    ents.push((102, 0, format!("{},{}", model.len(), list(&model))));
    let c = 2 * ents.len() - 1;
    ents.push((102, 0, format!("{},{}", param.len(), list(&param))));
    let b = 2 * ents.len() - 1;
    // Created by projection, preferring the parameter-space curve (PREF 1).
    ents.push((142, 0, format!("0,{surface},{b},{c},1")));
    2 * ents.len() - 1
}

/// A bilinear B-spline patch through corners `a` (u, v = 0), `b` (u = 1), `c` (u, v = 1) and
/// `d` (v = 1).
fn bilinear_patch(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]) -> (i64, i64, String) {
    let fmt = |p: [f64; 3]| format!("{:?},{:?},{:?}", p[0], p[1], p[2]);
    (128, 0, format!("1,1,1,1,0,0,1,0,0,0.,0.,1.,1.,0.,0.,1.,1.,1.,1.,1.,1.,{},{},{},{},0.,1.,0.,1.", fmt(a), fmt(b), fmt(d), fmt(c)))
}

/// The box of `trimmed_surfaces_sew_into_a_solid` with some pieces of every trim curve written
/// end to start (the first piece on half the faces): each face's loop still closes and the box
/// is a solid.
#[test]
fn trim_curves_with_reversed_pieces_still_close_their_faces() {
    let c =
        |i: usize| -> [f64; 3] { [if i & 1 != 0 { 10.0 } else { 0.0 }, if i & 2 != 0 { 20.0 } else { 0.0 }, if i & 4 != 0 { 30.0 } else { 0.0 }] };
    let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    let mut ents: Vec<(i64, i64, String)> = Vec::new();
    for (fi, q) in quads.iter().enumerate() {
        let corners = q.map(c);
        ents.push(bilinear_patch(corners[0], corners[1], corners[2], corners[3]));
        let surface = 2 * ents.len() - 1;
        let reversed: &[usize] = if fi % 2 == 0 { &[0, 2] } else { &[1, 3] };
        let cos = trim_loop(&mut ents, surface, &corners, &[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], reversed);
        ents.push((144, 0, format!("{surface},1,0,{cos}")));
    }
    let imp = iges_import(&iges_file(&ents)).unwrap();
    assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
    assert!(imp.bodies[0].closed);
    let m = measure(&imp.bodies[0].body).unwrap();
    assert!(rel(m.volume, 6000.0) < 1e-6 && rel(m.area, 2200.0) < 1e-6, "{} {}", m.volume, m.area);
}

/// A plate with a square hole whose trim curve starts with a reversed piece: where the
/// parameter-space curve starts decides which way the hole runs, so it stays a hole.
#[test]
fn a_hole_whose_first_trim_piece_is_reversed_stays_a_hole() {
    let mut ents: Vec<(i64, i64, String)> = vec![bilinear_patch([0.0; 3], [10.0, 0.0, 0.0], [10.0, 10.0, 0.0], [0.0, 10.0, 0.0])];
    let outer = trim_loop(
        &mut ents,
        1,
        &[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 10.0, 0.0], [0.0, 10.0, 0.0]],
        &[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        &[],
    );
    // Clockwise about the patch's normal, as a hole runs.
    let hole = trim_loop(
        &mut ents,
        1,
        &[[3.0, 3.0, 0.0], [3.0, 7.0, 0.0], [7.0, 7.0, 0.0], [7.0, 3.0, 0.0]],
        &[[0.3, 0.3], [0.3, 0.7], [0.7, 0.7], [0.7, 0.3]],
        &[0],
    );
    ents.push((144, 0, format!("1,1,1,{outer},{hole}")));
    let imp = iges_import(&iges_file(&ents)).unwrap();
    assert_eq!(imp.bodies.len(), 1);
    assert!(!imp.warnings.iter().any(|w| w.contains("not read") || w.contains("face #")), "{:?}", imp.warnings);
    let m = measure(&imp.bodies[0].body).unwrap();
    assert!(rel(m.area, 84.0) < 1e-6, "area {}", m.area);
}

/// The box of `trimmed_surfaces_sew_into_a_solid` with one edge written as a B-spline (126)
/// over a knot span of 1e-7 or less, as some exporters write short curves: the STEP side read
/// that span as a single value and refused the curve, and both faces it bounds were lost.
#[test]
fn a_curve_over_a_tiny_knot_span_still_bounds_its_faces() {
    let c =
        |i: usize| -> [f64; 3] { [if i & 1 != 0 { 10.0 } else { 0.0 }, if i & 2 != 0 { 20.0 } else { 0.0 }, if i & 4 != 0 { 30.0 } else { 0.0 }] };
    let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    let fmt = |p: [f64; 3]| format!("{:?},{:?},{:?}", p[0], p[1], p[2]);
    for span in [1e-7f64, 1e-9, 1e-13] {
        let mut ents: Vec<(i64, i64, String)> = Vec::new();
        for (fi, q) in quads.iter().enumerate() {
            let (a, b, cc, d) = (c(q[0]), c(q[1]), c(q[2]), c(q[3]));
            let surf = format!("1,1,1,1,0,0,1,0,0,0.,0.,1.,1.,0.,0.,1.,1.,1.,1.,1.,1.,{},{},{},{},0.,1.,0.,1.", fmt(a), fmt(b), fmt(d), fmt(cc));
            ents.push((128, 0, surf));
            let s_de = 2 * ents.len() - 1;
            let mut lines = Vec::new();
            for (k, (p0, p1)) in [(a, b), (b, cc), (cc, d), (d, a)].into_iter().enumerate() {
                if fi == 0 && k == 0 {
                    ents.push((126, 0, format!("1,1,0,0,1,0,0.,0.,{span:E},{span:E},1.,1.,{},{},0.,{span:E},0.,0.,1.", fmt(p0), fmt(p1))));
                } else {
                    ents.push((110, 0, format!("{},{}", fmt(p0), fmt(p1))));
                }
                lines.push(2 * ents.len() - 1);
            }
            ents.push((102, 0, format!("4,{}", lines.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","))));
            let comp = 2 * ents.len() - 1;
            ents.push((142, 0, format!("0,{s_de},0,{comp},2")));
            let cos = 2 * ents.len() - 1;
            ents.push((144, 0, format!("{s_de},1,0,{cos}")));
        }
        let imp = iges_import(&iges_file(&ents)).unwrap();
        assert!(imp.warnings.is_empty(), "span {span}: {:?}", imp.warnings);
        assert!(imp.bodies[0].closed, "span {span}");
        let m = measure(&imp.bodies[0].body).unwrap();
        assert!(rel(m.volume, 6000.0) < 1e-6 && rel(m.area, 2200.0) < 1e-6, "span {span}: {} {}", m.volume, m.area);
    }
}

#[test]
fn the_global_sections_native_system_becomes_the_originating_system() {
    let imp = round_trip(&box_solid(Vec3::ZERO, Vec3::new(10.0, 20.0, 30.0)).unwrap());
    assert_eq!(imp.system, "SolidCraft");
    assert_eq!(imp.preprocessor, "SolidCraft IGES");
}

fn bounded_curve_box(start: f64, end: f64, span: f64) -> String {
    let mut ents = Vec::new();
    trimmed_box(&mut ents, 0.0);
    assert_eq!(ents[1].0, 110);
    // First trim segment runs from (0,0,0) to (0,20,0); its base NURBS line
    // goes from (0,-20,0) to (0,40,0) with a domain of 3 * span.
    ents[1] =
        (126, 0, format!("1,1,0,0,1,0,0.,0.,{:.14e},{:.14e},1.,1.,0.,-20.,0.,0.,40.,0.,{start:.14e},{end:.14e},0.,0.,1.", 3. * span, 3. * span));
    iges_file(&ents)
}
#[test]
fn type_126_declared_interval_keeps_an_iges_box_closed() {
    for span in [1.0, 1e-10] {
        let text = bounded_curve_box(span, 2.0 * span, span);
        let doc = iges_import(&text).unwrap();
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        let [body] = doc.bodies.as_slice() else {
            panic!("expected one box");
        };
        assert!(body.closed);
        assert_eq!(body.file_faces, 6);
        let m = measure(&body.body).unwrap();
        assert!(rel(m.volume, 6000.0) < 1e-6 && rel(m.area, 2200.0) < 1e-6);
    }
}

fn arc_carrier(start: f64, end: f64) -> R<Nurbs> {
    let w = std::f64::consts::FRAC_1_SQRT_2;
    let archive = iges_file(&[(126, 2, format!("2,2,1,0,0,0,0.,0.,0.,1.,1.,1.,1.,{w},1.,1.,0.,0.,1.,1.,0.,0.,1.,0.,{start},{end},0.,0.,1."))]);
    let f = parse(&archive)?;
    let reader = Tr {
        f: &f,
        o: Out { lines: Vec::new() },
        warnings: Vec::new(),
        tol: 1e-6,
        surf_cache: HashMap::new(),
        curve_work: 0,
        composites: Vec::new(),
        snapped: 0.0,
    };
    reader.nurbs_curve(1, &Xf::ID)
}

#[test]
fn exact_rational_type_126_trim_retains_shape() {
    let trimmed = arc_carrier(0.25, 0.75).unwrap();
    assert_eq!(trimmed.range(), (0.25, 0.75));
    for t in [0.25, 0.37, 0.5, 0.63, 0.75] {
        let a = (1.0_f64 - t).powi(2);
        let b = 2.0 * t * (1.0 - t) * std::f64::consts::FRAC_1_SQRT_2;
        let c = t * t;
        let expected = [(a + b) / (a + b + c), (b + c) / (a + b + c), 0.0];
        let p = trimmed.eval(t).unwrap();
        assert!(norm(sub(p, expected)) < 1e-12, "{p:?} vs {expected:?}");
    }
}

#[test]
fn type_126_does_not_guess_out_of_range_or_reversed_limits() {
    for (start, end) in [(-0.1, 0.5), (0.75, 0.25), (0.1, 1.25), (0.5, 0.5)] {
        assert!(arc_carrier(start, end).is_err());
    }
}

#[cfg(test)]
mod iges_surface_pointer {
    use crate::{iges_import, measure};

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
}

/// The natural surfaces share real geometry, but their directory numbers are not
/// referenced by unrelated integer fields. The wrapper is a genuine typed reference.
fn natural_spline_box(reserve_first_de: bool, wrap: bool) -> String {
    let point = |i: usize| [(i & 1) as f64 * 10.0, ((i >> 1) & 1) as f64 * 20.0, ((i >> 2) & 1) as f64 * 30.0];
    let mut entities = Vec::new();
    if reserve_first_de {
        entities.push((116, 0, "0.0,0.0,0.0,0".into()));
    }
    for [a, b, d, e] in [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]] {
        entities.push(bilinear_patch(point(a), point(b), point(d), point(e)));
    }
    if wrap {
        let start = if reserve_first_de { 3 } else { 1 };
        for seq in (start..start + 12).step_by(2) {
            entities.push((144, 0, format!("{seq},0,0,0")));
        }
    }
    iges_file(&entities)
}

fn expect_complete_natural_spline_box(text: &str) {
    let imported = iges_import(text).unwrap();
    assert_eq!(imported.bodies.len(), 1, "{:?}", imported.warnings);
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let item = &imported.bodies[0];
    let measured = measure(&item.body).unwrap();
    assert!(item.closed);
    assert_eq!(item.file_faces, 6);
    assert!((measured.volume - 6000.0).abs() < 1e-7);
    assert!((measured.area - 2200.0).abs() < 1e-7);
}

#[test]
fn spline_directory_numbers_do_not_alias_other_entities_degrees() {
    expect_complete_natural_spline_box(&natural_spline_box(true, false));
    expect_complete_natural_spline_box(&natural_spline_box(false, false));
}

#[test]
fn a_typed_trim_carrier_is_not_imported_as_an_additional_face() {
    expect_complete_natural_spline_box(&natural_spline_box(false, true));
}

#[test]
fn offset_never_imports_its_unsupported_reference_as_a_natural_surface() {
    let carrier = bilinear_patch([0., 0., 0.], [10., 0., 0.], [10., 20., 0.], [0., 20., 0.]);
    let offset = (140, 0, "0.0,0.0,1.0,2.0,1".into());
    assert!(iges_import(&iges_file(&[carrier, offset])).is_err());
}

fn translator<'a>(f: &'a Iges) -> Tr<'a> {
    Tr {
        f,
        o: Out { lines: Vec::new() },
        warnings: Vec::new(),
        tol: 1e-5,
        surf_cache: std::collections::HashMap::new(),
        curve_work: 0,
        composites: Vec::new(),
        snapped: 0.0,
    }
}

/// Hostile edge-list indices must fail without an integer-overflow panic. The
/// exact i64 values are accepted by the directory/parameter parser; only
/// checked arithmetic can keep them from wrapping a usize index.
#[test]
fn hostile_iges_edge_list_index_does_not_overflow() {
    let file = iges_file(&[
        (108, 0, "0.,0.,1.,0.".into()),
        (504, 0, "9223372036854775807".into()),
        (508, 0, "1,0,3,9223372036854775807,1,0".into()),
        (510, 0, "1,1,1,5".into()),
        (514, 0, "1,7,1".into()),
        (186, 0, "9,1,0".into()),
    ]);
    let outcome = std::panic::catch_unwind(|| translate(&file));
    assert!(outcome.is_ok(), "an edge-list index overflow must be a clean error");
}

#[test]
fn hostile_iges_vertex_list_index_does_not_overflow() {
    let file = iges_file(&[
        (108, 0, "0.,0.,1.,0.".into()),
        (502, 0, "9223372036854775807".into()),
        (504, 0, "1,1,3,9223372036854775807,3,1".into()),
        (508, 0, "1,0,5,1,1,0".into()),
        (510, 0, "1,1,1,7".into()),
        (514, 0, "1,9,1".into()),
        (186, 0, "11,1,0".into()),
    ]);
    let outcome = std::panic::catch_unwind(|| translate(&file));
    assert!(outcome.is_ok(), "a vertex-list index overflow must be a clean error");
}

#[test]
fn natural_boundary_rejects_negative_surface_size_fields() {
    let file = iges_file(&[(128, 0, "-1,4096,1,1,0,0,0".into())]);
    let input = parse(&file).unwrap();
    let mut t = translator(&input);
    assert!(t.natural_boundary(1, &Xf::ID).is_err());
}

#[test]
fn surface_point_rejects_oversized_control_net() {
    let file = iges_file(&[(128, 0, "4096,4096,1,1,0,0,0".into())]);
    let input = parse(&file).unwrap();
    let t = translator(&input);
    let error = t.surface_point(1, &Xf::ID, 0.0, 0.0).unwrap_err();
    assert!(error.contains("too large"), "{error}");
}

/// The origin, Z and X directions of the first STEP placement among `lines`.
fn first_placement(lines: &[String]) -> ([f64; 3], [f64; 3], [f64; 3]) {
    let placement = lines.iter().find(|l| l.starts_with("AXIS2_PLACEMENT_3D")).expect("no placement");
    let field = |k: usize| -> [f64; 3] {
        let reference = placement.split('#').nth(k).expect("placement reference");
        let id: usize = reference.trim_end_matches(|c: char| !c.is_ascii_digit()).parse().expect("reference");
        let body = lines[id - 1].split('(').nth(2).expect("placement values").trim_end_matches(')');
        let v: Vec<f64> = body.split(',').map(|x| x.parse().expect("placement number")).collect();
        [v[0], v[1], v[2]]
    };
    (field(1), field(2), field(3))
}

fn close(a: [f64; 3], b: [f64; 3]) -> bool {
    norm(sub(a, b)) < 1e-12
}

/// A plane's normal is a covector: it is placed by the inverse transpose `C⁻ᵀ` of the linear
/// part, which for an invertible `C` is the cofactor matrix. A 90° rotation about +Z carries a
/// local +X normal to world +Y; applying the cofactor's transpose (`C⁻¹`) instead — the bug this
/// guards — gives -Y. The axis-swap case carries a local +Z normal to world +X. Type 108 planes
/// use the normal directly, Type 190 planes through a direction entity (123).
#[test]
fn iges_type124_plane_normals_follow_the_inverse_transpose() {
    // Right-handed rotation: local x -> world y, local y -> -world x, local z -> z;
    // the translation is (10, 20, 30).
    let rotation = "0.,-1.,0.,10.,1.,0.,0.,20.,0.,0.,1.,30.";
    // Right-handed cyclic swap: local x -> y, y -> z, z -> x.
    let swap = "0.,0.,1.,0.,1.,0.,0.,0.,0.,1.,0.,0.";
    let plane = |matrix: &str, normal: &str, typ: i64| -> ([f64; 3], [f64; 3]) {
        let mut ents: Vec<(i64, i64, String, i64)> = vec![(124, 0, matrix.into(), 0)];
        let surface = if typ == 108 {
            ents.push((108, 0, format!("{normal},0."), 1));
            3
        } else {
            ents.push((116, 0, "0.,0.,0.,0".into(), 0));
            ents.push((123, 0, normal.into(), 0));
            ents.push((190, 0, "3,5".into(), 1));
            7
        };
        let f = parse(&iges_file_placed(&ents)).unwrap();
        let mut t = translator(&f);
        t.surface(surface, &Xf::ID).unwrap();
        let (o, z, _) = first_placement(&t.o.lines);
        (o, z)
    };
    for typ in [108i64, 190i64] {
        let (o, z) = plane(rotation, "1.,0.,0.", typ);
        assert!(close(o, [10.0, 20.0, 30.0]), "Type {typ}: origin {o:?}");
        assert!(close(z, [0.0, 1.0, 0.0]), "Type {typ}: a 90° Z rotation takes +X to +Y, not {z:?}");
        let (_, z) = plane(swap, "0.,0.,1.", typ);
        assert!(close(z, [1.0, 0.0, 0.0]), "Type {typ}: the axis swap takes +Z to +X, not {z:?}");
    }
    // A per-axis scale is the documented extension: lines and planes stay exact, and the normal
    // is still the inverse transpose. C = Rz(90°)·diag(2, 3, 1) takes the normal (1, 0, 1) to
    // (0, 1, 2); the cofactor's transpose (C⁻¹) would give (0, -1, 3).
    let scaled = "0.,-3.,0.,0.,2.,0.,0.,0.,0.,0.,1.,0.";
    for typ in [108i64, 190i64] {
        let (_, z) = plane(scaled, "1.,0.,1.", typ);
        let want = unit([0.0, 1.0, 2.0]).unwrap();
        assert!(close(z, want), "Type {typ}: non-uniform inverse transpose gave {z:?}, want {want:?}");
    }
}

/// A rotation written with six or seven decimals is orthonormal only to that rounding: its axis
/// cosines are off by 1e-7 to 1e-6 and its axis lengths by a similar fraction, which the fixed
/// 1e-8 cosine and 1e-9 uniform-scale tolerances refused. The tolerance now follows the axis
/// length and the written decimals, so such a matrix imports (the NURBS patches and lines of a
/// box sew into a closed solid) and still counts as uniformly scaled for the analytic readers.
#[test]
fn iges_type124_decimal_rounded_rotations_are_accepted() {
    // A general rotation (Z 50°, Y 40°, X 30°) written to seven and to six decimals.
    let seven = "0.4924039,-0.456826,0.7408431,0.,0.5868241,0.8028723,0.1050405,0.,-0.6427876,0.3830222,0.6634139,0.";
    let six = "0.492404,-0.456826,0.740843,0.,0.586824,0.802872,0.10504,0.,-0.642788,0.383022,0.663414,0.";
    for (label, matrix) in [("seven decimals", seven), ("six decimals", six)] {
        let imp = iges_import(&box_with_124(0, matrix)).unwrap_or_else(|e| panic!("{label}: {e}"));
        assert!(imp.warnings.is_empty(), "{label}: {:?}", imp.warnings);
        let [body] = imp.bodies.as_slice() else { panic!("{label}: expected one body, warnings {:?}", imp.warnings) };
        assert!(body.closed, "{label}");
        let m = measure(&body.body).unwrap();
        assert!(rel(m.volume, 6000.0) < 1e-3, "{label}: volume {}", m.volume);
    }
    // The analytic readers apply one scale to radii and so need a uniformly scaled frame; the
    // rounding of a real rotation must not look like an anisotropic scale.
    let seven = [[0.4924039, -0.456826, 0.7408431, 0.0], [0.5868241, 0.8028723, 0.1050405, 0.0], [-0.6427876, 0.3830222, 0.6634139, 0.0]];
    let six = [[0.492404, -0.456826, 0.740843, 0.0], [0.586824, 0.802872, 0.10504, 0.0], [-0.642788, 0.383022, 0.663414, 0.0]];
    for matrix in [seven, six] {
        assert!(Xf(matrix).is_uniform_scale(), "decimal rounding was read as an anisotropic scale: {matrix:?}");
    }
}

/// The rounding tolerance is bounded: a shear an order of magnitude above it is still refused,
/// and so is a real per-axis scale on an analytic conic, which would become an ellipse.
#[test]
fn iges_type124_shear_and_anisotropy_are_still_rejected() {
    // Columns (1, 0, 0) and (0.001, 1, 0): a 1e-3 shear, far above six decimals of rounding.
    let shear = "1.,0.001,0.,0.,0.,1.,0.,0.,0.,0.,1.,0.";
    let error = iges_import(&box_with_124(0, shear)).unwrap_err().to_string();
    assert!(error.contains("非直交") && error.contains("せん断"), "{error}");
    // 1.001 per axis is not rounding either: the circle (Type 100) is refused, not distorted.
    let anisotropic = "1.,0.,0.,0.,0.,1.001,0.,0.,0.,0.,1.,0.";
    let input = transformed_circular_sector(&[(0, anisotropic, 0)], [30.0, 50.0], [20.0, 40.0]);
    let error = iges_import(&input).unwrap_err().to_string();
    assert!(error.contains("非一様") && error.contains("Type 100"), "{error}");
}
