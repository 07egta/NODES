use nodes::gcode_job::{GcodeJob, Op, PathKind, PathSeg, Preset, Printer, Slice};
use nodes::mesh_fabrication::{audit, signed_volume};
use nodes::mesh_geometry_checks::mesh_exact_contacts;
use nodes::model::Mesh;
use nodes::print_info::bridge_paths::inspect_bridges;
use nodes::print_info::support_columns::{ColumnReport, ColumnSettings, propose_columns};

fn block(lo: [f64; 3], hi: [f64; 3]) -> Mesh {
    let [x, y, z] = lo;
    let [a, b, c] = hi;
    Mesh {
        vertices: vec![
            [x, y, z],
            [a, y, z],
            [a, b, z],
            [x, b, z],
            [x, y, c],
            [a, y, c],
            [a, b, c],
            [x, b, c],
        ],
        triangles: vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 4],
            [1, 5, 4],
            [1, 2, 5],
            [2, 6, 5],
            [2, 3, 6],
            [3, 7, 6],
            [3, 0, 7],
            [0, 4, 7],
        ],
    }
}

fn append(a: &mut Mesh, b: &Mesh) {
    let offset = a.vertices.len() as u32;
    a.vertices.extend(&b.vertices);
    a.triangles
        .extend(b.triangles.iter().map(|t| t.map(|i| i + offset)));
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-7, "{a} != {b}");
}

#[test]
fn floating_slab_columns_reach_explicit_bed_and_keep_top_gap() {
    let slab = block([0., 0., 5.], [10., 8., 7.]);
    let cfg = ColumnSettings::default();
    let report = propose_columns(&slab, cfg, &|| false).unwrap();
    assert_eq!(report.candidate_faces, 2);
    assert_eq!(report.columns.len(), 2);
    assert_eq!(report.rejected_faces, 0);
    assert!(!report.truncated);
    for c in &report.columns {
        near(c.start_mm[2], 0.);
        near(c.end_mm[2], 4.8);
        assert_eq!(c.start_mm[..2], c.end_mm[..2]);
        let t = slab.triangles[c.face].map(|v| slab.vertices[v as usize]);
        let centre = [0, 1].map(|k| (t[0][k] + t[1][k] + t[2][k]) / 3.);
        for (actual, want) in c.start_mm.iter().zip(centre) {
            near(*actual, want);
        }
        assert!(audit(&c.mesh, &|| false).unwrap().closed_oriented());
        let area = 16. * 0.5 * cfg.radius_mm.powi(2) * (std::f64::consts::TAU / 16.).sin();
        near(
            signed_volume(&c.mesh, &|| false).unwrap(),
            area * (c.end_mm[2] - c.start_mm[2]),
        );
        assert_eq!(mesh_exact_contacts(&slab, &c.mesh, &|| false).unwrap(), 0);
    }
    assert!(ColumnReport::NOTICE.contains("実機で未検証"));
    let on_bed = block([0., 0., 0.], [10., 8., 2.]);
    assert!(
        propose_columns(&on_bed, cfg, &|| false)
            .unwrap()
            .columns
            .is_empty()
    );
}

#[test]
fn highest_underlying_surface_and_off_axis_obstruction() {
    let mut slab = block([0., 0., 5.], [10., 8., 7.]);
    append(&mut slab, &block([5., 1., 0.], [8., 4., 2.]));
    let report = propose_columns(&slab, ColumnSettings::default(), &|| false).unwrap();
    let over_pier = report.columns.iter().find(|c| c.face == 0).unwrap();
    near(over_pier.start_mm[2], 2.2);
    near(over_pier.end_mm[2], 4.8);
    let other = report.columns.iter().find(|c| c.face == 1).unwrap();
    near(other.start_mm[2], 0.);

    // The axis x=20/3 misses this obstacle, but the finite-radius column
    // overlaps it. Checking only the centroid ray would accept it.
    let mut blocked = block([0., 0., 5.], [10., 8., 7.]);
    append(&mut blocked, &block([6.95, 2.5, 0.], [7.2, 2.8, 3.]));
    let report = propose_columns(&blocked, ColumnSettings::default(), &|| false).unwrap();
    assert!(report.columns.iter().all(|c| c.face != 0));
    assert!(report.columns.iter().any(|c| c.face == 1));
    assert!(report.rejected_faces >= 1);
}

#[test]
fn column_caps_cancel_and_open_mesh_fail_closed() {
    let slab = block([0., 0., 5.], [10., 8., 7.]);
    let cfg = ColumnSettings {
        max_columns: 1,
        ..ColumnSettings::default()
    };
    let r = propose_columns(&slab, cfg, &|| false).unwrap();
    assert_eq!(r.candidate_faces, 2);
    assert_eq!(r.examined_faces, 1);
    assert!(r.truncated);
    assert!(propose_columns(&slab, cfg, &|| true).is_err());
    let mut open = slab.clone();
    open.triangles.pop();
    assert!(propose_columns(&open, cfg, &|| false).is_err());
    assert!(
        propose_columns(
            &slab,
            ColumnSettings {
                gap_mm: f64::NAN,
                ..cfg
            },
            &|| false,
        )
        .is_err()
    );
}

#[test]
fn forty_five_degree_plate_compared_to_flat_on_same_angle_rule() {
    let flat = block([0.; 3], [20., 10., 2.]);
    let mut inclined = flat.clone();
    let s = std::f64::consts::FRAC_1_SQRT_2;
    for p in &mut inclined.vertices {
        *p = [s * (p[0] + p[2]), p[1], s * (p[2] - p[0])];
    }
    let floor = inclined
        .vertices
        .iter()
        .map(|p| p[2])
        .fold(f64::INFINITY, f64::min);
    for p in &mut inclined.vertices {
        p[2] -= floor;
    }
    let height = inclined.vertices.iter().map(|p| p[2]).fold(0., f64::max);
    near(height, 22. * s);
    // Threshold is strictly greater than 45 degrees, not >=.
    near(
        nodes::gh_nodes::overhang(&inclined, 45., &|| false).unwrap()[1],
        0.,
    );
    let tilted = nodes::gh_nodes::overhang(&inclined, 30., &|| false).unwrap();
    near(tilted[1], 4.);
    near(tilted[0], 100. * 220. / 520.);
    let horizontal = nodes::gh_nodes::overhang(&flat, 30., &|| false).unwrap();
    near(horizontal[0], 0.);
    near(horizontal[1], 0.);
    // Verify that the new candidate generator agrees on candidate count
    // even when the finite radius/clearance causes some to be rejected.
    let cfg = ColumnSettings {
        limit_deg: 30.,
        max_columns: 1,
        ..ColumnSettings::default()
    };
    let r = propose_columns(&inclined, cfg, &|| false).unwrap();
    assert_eq!(r.candidate_faces, 4);
    assert!(r.truncated);
}

fn rectangle(x0: f64, x1: f64, y0: f64, y1: f64) -> Vec<[f64; 2]> {
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

fn job(loops: Vec<Vec<[f64; 2]>>, points: &[[f64; 3]]) -> GcodeJob {
    let mut job = GcodeJob::new(Printer::from_preset(Preset::BambuA1MiniCorner));
    job.slices = vec![
        Slice { z_top: 0.2, loops },
        Slice {
            z_top: 0.4,
            loops: vec![rectangle(-5., 25., -3., 3.)],
        },
    ];
    job.paths.push(PathSeg {
        pts: points.to_vec(),
        kind: PathKind::Infill,
        layer: 1,
        rank: 2,
        closed: false,
    });
    job
}

fn two_piers() -> Vec<Vec<[f64; 2]>> {
    vec![rectangle(-5., 0., -3., 3.), rectangle(20., 25., -3., 3.)]
}

#[test]
fn twenty_mm_bridge_on_resampled_path_and_solid_control() {
    let points = [
        [-2., 0., 0.4],
        [3., 0., 0.4],
        [12., 0., 0.4],
        [22., 0., 0.4],
    ];
    let j = job(two_piers(), &points);
    let r = inspect_bridges(&j, &|| false).unwrap();
    assert_eq!(r.spans.len(), 1);
    let s = &r.spans[0];
    assert_eq!(
        (s.path_index, s.layer, s.first_edge, s.last_edge),
        (0, 1, 0, 2)
    );
    near(s.start_mm[0], 0.);
    near(s.end_mm[0], 20.);
    near(s.length_mm, 20.);
    assert_eq!(r.ambiguous_runs, 0);
    let solid = job(vec![rectangle(-5., 25., -3., 3.)], &points);
    assert!(inspect_bridges(&solid, &|| false).unwrap().spans.is_empty());
    assert_eq!(j.paths[0].pts, points);
}

#[test]
fn hole_reversed_path_boundary_and_cantilever() {
    let hole = vec![rectangle(-5., 25., -3., 3.), rectangle(0., 20., -1., 1.)];
    let reverse = job(hole, &[[22., 0., 0.4], [-2., 0., 0.4]]);
    let r = inspect_bridges(&reverse, &|| false).unwrap();
    assert_eq!(r.spans.len(), 1);
    near(r.spans[0].length_mm, 20.);
    near(r.spans[0].start_mm[0], 20.);
    near(r.spans[0].end_mm[0], 0.);
    for pts in [
        [[1., 0., 0.4], [22., 0., 0.4]],
        [[-2., 3., 0.4], [22., 3., 0.4]],
    ] {
        let j = job(two_piers(), &pts);
        let r = inspect_bridges(&j, &|| false).unwrap();
        assert!(r.spans.is_empty());
        assert!(r.ambiguous_runs > 0);
    }
}

#[test]
fn bridge_reports_nonplanar_cancel_and_bad_slice() {
    let mut j = job(two_piers(), &[[-2., 0., 0.4], [22., 0., 0.5]]);
    let r = inspect_bridges(&j, &|| false).unwrap();
    assert_eq!(r.skipped_nonplanar_paths, 1);
    assert!(r.spans.is_empty());
    assert!(inspect_bridges(&j, &|| true).is_err());
    j.paths[0].pts[1][2] = 0.4;
    j.slices[0].loops[0][0][0] = f64::NAN;
    assert!(inspect_bridges(&j, &|| false).is_err());
    j.slices.pop();
    assert!(inspect_bridges(&j, &|| false).is_err());
}

#[test]
fn bridge_override_changes_only_the_span_speed_and_fan() {
    let points = [
        [-2., 0., 0.4],
        [3., 0., 0.4],
        [12., 0., 0.4],
        [22., 0., 0.4],
    ];
    let mut j = job(two_piers(), &points);
    // The fixture spans X -5..25 around the design origin; render's bed check
    // needs the centre-origin A1 mini so those moves land on the 180 mm bed.
    j.printer = Printer::from_preset(Preset::BambuA1MiniCenter);
    j.profile.fan_pct = 100.;
    j.profile.fan_from_layer = 0;
    j.profile.bridge_speed = Some(20.);
    j.profile.bridge_fan_pct = Some(40.);
    let mut moves = Vec::new();
    j.walk(&|| false, &mut |m| {
        if m.op == Op::Print {
            moves.push(*m);
        }
        Ok(())
    })
    .unwrap();
    // The 20 mm span is cut out of the two edges it crosses; the rest keeps the normal speed.
    let len = |m: &nodes::gcode_job::Move| {
        ((m.to[0] - m.from[0]).powi(2) + (m.to[1] - m.from[1]).powi(2)).sqrt()
    };
    let bridged: Vec<_> = moves.iter().filter(|m| m.bridge).collect();
    near(bridged.iter().map(|m| len(m)).sum::<f64>(), 20.);
    assert!(bridged.iter().all(|m| (m.feed - 20.).abs() < 1e-9));
    let plain: Vec<_> = moves.iter().filter(|m| !m.bridge).collect();
    assert_eq!(plain.len(), 2);
    near(plain.iter().map(|m| len(m)).sum::<f64>(), 4.);
    assert!(plain.iter().all(|m| (m.feed - 60.).abs() < 1e-9));

    // Written G-code: one fan change into the bridge, one back out, and the text verifies.
    let (text, _) = j.render(&|| false).unwrap();
    assert_eq!(
        text.lines().filter(|l| l.starts_with("M106 S102")).count(),
        1
    );
    assert_eq!(
        text.lines().filter(|l| l.starts_with("M106 S255")).count(),
        2
    );
    assert!(text.contains(" F1200"));
    assert!(nodes::gcode_verify::verify_generated(&j, &text, &|| false).is_ok());

    // Without the override the walk and the output are unchanged.
    let mut plain_job = job(two_piers(), &points);
    plain_job.profile.fan_pct = 100.;
    plain_job.profile.fan_from_layer = 0;
    let mut count = 0;
    plain_job
        .walk(&|| false, &mut |m| {
            count += usize::from(m.bridge);
            Ok(())
        })
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn bridge_override_rejects_out_of_range_values() {
    let mut profile =
        nodes::gcode_job::Profile::for_printer(&Printer::from_preset(Preset::BambuA1MiniCorner));
    profile.bridge_speed = Some(0.5);
    assert!(profile.validate().is_err());
    profile.bridge_speed = Some(20.);
    profile.bridge_fan_pct = Some(120.);
    assert!(profile.validate().is_err());
    profile.bridge_fan_pct = Some(40.);
    assert!(profile.validate().is_ok());
}
