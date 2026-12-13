use nodes::manufacturing_report::{Finding, Report, Settings, Severity, Status, inspect};
use nodes::model::Mesh;

fn block(size: [f64; 3], origin: [f64; 3]) -> Mesh {
    let [x, y, z] = size;
    let vertices = [
        [0., 0., 0.],
        [x, 0., 0.],
        [x, y, 0.],
        [0., y, 0.],
        [0., 0., z],
        [x, 0., z],
        [x, y, z],
        [0., y, z],
    ]
    .into_iter()
    .map(|p| std::array::from_fn(|i| p[i] + origin[i]))
    .collect();
    Mesh {
        vertices,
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

fn append(a: &mut Mesh, b: &Mesh, reverse: bool) {
    let offset = a.vertices.len() as u32;
    a.vertices.extend(&b.vertices);
    a.triangles.extend(b.triangles.iter().map(|t| {
        let mut t = t.map(|i| i + offset);
        if reverse {
            t.swap(1, 2);
        }
        t
    }));
}

fn get<'a>(report: &'a Report, code: &str) -> &'a Finding {
    report.findings.iter().find(|r| r.code == code).unwrap()
}

fn run(parts: &[&Mesh]) -> Report {
    inspect(parts, Settings::default(), &|| false).unwrap()
}

#[test]
fn analytic_wall_bed_and_volume() {
    for (height, thin) in [(2., false), (0.6, true)] {
        let mesh = block([10., 8., height], [1., 2., 3.]);
        let report = run(&[&mesh]);
        let wall = get(&report, "wall_sample");
        assert_eq!(wall.status, Status::Approximate);
        assert!((wall.metrics["minimum_sample_mm"].as_f64().unwrap() - height).abs() < 0.01);
        assert_eq!(wall.severity == Severity::Warning, thin);
        assert_eq!(wall.metrics["sample_count"], 12);
        assert_eq!(
            wall.metrics["sample_mm_by_face"].as_array().unwrap().len(),
            12
        );
        assert_eq!(wall.metrics["thin_faces"], if thin { 4 } else { 0 });
        assert!(
            (get(&report, "warp_hint").metrics["projected_bed_area_mm2"]
                .as_f64()
                .unwrap()
                - 80.)
                .abs()
                < 1e-9
        );
        assert!(
            (get(&report, "volume").metrics["signed_volume_mm3"]
                .as_f64()
                .unwrap()
                - 80. * height)
                .abs()
                < 1e-9
        );
        assert_eq!(get(&report, "warp_hint").metrics["corner_count"], 4);
        assert_eq!(
            get(&report, "orientation").metrics["ranked"]
                .as_array()
                .unwrap()
                .len(),
            266
        );
        assert!(!report.printability_verified);
    }
}

#[test]
fn contact_confusion_matrix_and_point_policy() {
    let a = block([2.; 3], [0.; 3]);
    let mut matrix = [0; 4]; // TP, TN, FP, FN
    for (origin, expected) in [
        ([0.5, 0.5, 0.5], true),
        ([2., 2., 2.], true),
        ([3., 0., 0.], false),
        ([0., 0., 3.], false),
    ] {
        let b = block([2.; 3], origin);
        let report = run(&[&a, &b]);
        let contact = get(&report, "part_contact");
        let detected = contact.metrics["contact_pairs"].as_u64().unwrap() > 0;
        matrix[match (expected, detected) {
            (true, true) => 0,
            (false, false) => 1,
            (false, true) => 2,
            (true, false) => 3,
        }] += 1;
        if detected {
            assert_eq!(contact.locations.len(), 2);
            assert_eq!(contact.locations[0].part, 0);
            assert_eq!(contact.locations[1].part, 1);
        }
    }
    eprintln!("contact fixture TP/TN/FP/FN = {matrix:?}");
    assert_eq!(matrix, [2, 2, 0, 0]);
    let mut merged = a.clone();
    append(&mut merged, &block([2.; 3], [0.5; 3]), false);
    assert!(
        get(&run(&[&merged]), "self_contact").metrics["contact_pairs"]
            .as_u64()
            .unwrap()
            > 0
    );
}

#[test]
fn nested_negative_shell_is_candidate_not_certificate() {
    let mut hollow = block([8.; 3], [0.; 3]);
    append(&mut hollow, &block([4.; 3], [2.; 3]), true);
    let report = run(&[&hollow]);
    let row = get(&report, "cavity_candidates");
    let candidates = row.metrics["negative_shell_candidates"].as_array().unwrap();
    assert_eq!(candidates.len(), 1);
    assert!((candidates[0]["unsigned_volume_mm3"].as_f64().unwrap() - 64.).abs() < 1e-9);
    assert_eq!(candidates[0]["inside_positive_shell_aabb"], true);
    assert_eq!(row.metrics["drain_connectivity_verified"], false);
    assert!(candidates[0]["drain_centerline_mm"].is_array());
    assert_eq!(row.locations.len(), 1);
    assert_eq!(row.status, Status::Approximate);
}

#[test]
fn open_shell_unknown_report_order_and_json_round_trip() {
    let mut open = block([2.; 3], [0.; 3]);
    open.triangles.pop();
    let report = run(&[&open]);
    assert_eq!(report.findings[0].severity, Severity::Error);
    assert_eq!(get(&report, "wall_sample").status, Status::NotEvaluated);
    assert_eq!(get(&report, "warp_hint").status, Status::NotEvaluated);
    assert_eq!(get(&report, "bridge").status, Status::NotEvaluated);
    assert_eq!(get(&report, "curved_layer").status, Status::NotEvaluated);
    let json = report.to_json().unwrap();
    let decoded: Report = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded.findings.len(), report.findings.len());
    assert_eq!(decoded.to_text(), report.to_text());
}

#[test]
fn nesting_clearance_and_cancelled_or_invalid_input() {
    let a = block([10.; 3], [12., 24., 8.]);
    let b = block([10.; 3], [0.; 3]);
    let report = run(&[&a, &b]);
    let row = get(&report, "nesting");
    let placements = row.metrics["placements"].as_array().unwrap();
    assert_eq!(placements.len(), 2);
    assert_eq!(placements[0]["translation_mm"][0], -12.);
    assert_eq!(placements[1]["translation_mm"][0], 12.);
    assert!(inspect(&[&a], Settings::default(), &|| true).is_err());
    assert!(
        inspect(
            &[&a],
            Settings {
                min_wall_mm: f64::NAN,
                ..Settings::default()
            },
            &|| false
        )
        .is_err()
    );
    assert!(inspect(&[], Settings::default(), &|| false).is_err());
    assert!(inspect(&[&a; 17], Settings::default(), &|| false).is_err());
}

fn arch() -> Mesh {
    let profile = [
        [0., 0.],
        [5., 0.],
        [5., 10.],
        [25., 10.],
        [25., 0.],
        [30., 0.],
        [30., 10.],
        [30., 12.],
        [25., 12.],
        [5., 12.],
        [0., 12.],
        [0., 10.],
    ];
    let mut mesh = Mesh::default();
    for y in [0., 4.] {
        mesh.vertices
            .extend(profile.iter().map(|p| [p[0], y, p[1]]));
    }
    let n = profile.len() as u32;
    for [a, b, c, d] in [
        [0, 1, 2, 11],
        [4, 5, 6, 3],
        [11, 2, 9, 10],
        [2, 3, 8, 9],
        [3, 6, 7, 8],
    ] {
        mesh.triangles.extend([
            [a, b, c],
            [a, c, d],
            [a + n, c + n, b + n],
            [a + n, d + n, c + n],
        ]);
    }
    for i in 0..n {
        let j = (i + 1) % n;
        mesh.triangles.extend([[i, i + n, j], [j, i + n, j + n]]);
    }
    mesh
}

#[test]
fn bridge_twenty_mm_and_supported_negative_control() {
    let bridge = arch();
    let report = run(&[&bridge]);
    assert_eq!(get(&report, "topology").metrics["closed_oriented"], true);
    let row = get(&report, "bridge");
    assert_eq!(row.status, Status::Approximate);
    assert!((row.metrics["longest_sample_mm"].as_f64().unwrap() - 20.).abs() < 0.5);
    assert!(row.metrics["sampled_span_count"].as_u64().unwrap() > 0);
    assert!(!row.locations.is_empty());
    let support = get(&report, "support_candidates");
    let segments = support.metrics["segments"].as_array().unwrap();
    assert!(!segments.is_empty());
    assert_eq!(support.locations.len(), segments.len());
    for (location, segment) in support.locations.iter().zip(segments) {
        assert_eq!(
            serde_json::to_value(location.position_mm).unwrap(),
            segment["end_mm"]
        );
        assert_eq!(
            location.face.unwrap() as u64,
            segment["face"].as_u64().unwrap()
        );
    }
    let filled = block([30., 4., 12.], [0.; 3]);
    let control = run(&[&filled]);
    assert_eq!(get(&control, "bridge").metrics["sampled_span_count"], 0);
    assert_eq!(get(&control, "curved_layer").metrics["steep_faces"], 0);
}

#[test]
fn containment_detects_nested_solid_but_not_empty_cavity() {
    let outer = block([10.; 3], [0.; 3]);
    let inner = block([2.; 3], [4.; 3]);
    let nested = run(&[&outer, &inner]);
    assert_eq!(get(&nested, "part_contact").metrics["contact_pairs"], 0);
    let candidate = get(&nested, "part_containment");
    assert_eq!(candidate.status, Status::Approximate);
    assert_eq!(candidate.severity, Severity::Warning);
    assert_eq!(candidate.metrics["overlap_candidate"], true);
    assert_eq!(candidate.locations[0].part, 1);
    let mut hollow = outer;
    append(&mut hollow, &block([6.; 3], [2.; 3]), true);
    let separate = run(&[&hollow, &inner]);
    assert_eq!(get(&separate, "part_contact").metrics["contact_pairs"], 0);
    assert_eq!(
        get(&separate, "part_containment").metrics["overlap_candidate"],
        false
    );
}

#[test]
fn warp_hint_merges_collinear_boundary_segments() {
    // Rotate the arch so its subdivided top becomes the bed.
    let mut mesh = arch();
    for p in &mut mesh.vertices {
        p[1] = -p[1];
        p[2] = -p[2];
    }
    let report = run(&[&mesh]);
    let warp = get(&report, "warp_hint");
    assert_eq!(warp.metrics["corner_count"], 4);
    assert!(
        (warp.metrics["longest_straight_boundary_run_mm"]
            .as_f64()
            .unwrap()
            - 30.)
            .abs()
            < 1e-9
    );
    assert!(
        (warp.metrics["longest_boundary_segment_mm"]
            .as_f64()
            .unwrap()
            - 20.)
            .abs()
            < 1e-9
    );
}

#[test]
fn orientation_grid_recovers_inclined_plate_and_reports_coarsening() {
    let mut mesh = block([20., 10., 2.], [0.; 3]);
    let s = std::f64::consts::FRAC_1_SQRT_2;
    for p in &mut mesh.vertices {
        *p = [s * (p[0] + p[2]), p[1], s * (p[2] - p[0])];
    }
    let report = run(&[&mesh]);
    let row = get(&report, "orientation");
    let best = &row.metrics["ranked"][0];
    assert!(best["overhang_area_mm2"].as_f64().unwrap().abs() < 1e-8);
    assert!((best["height_mm"].as_f64().unwrap() - 2.).abs() < 1e-8);
    let coarse = inspect(
        &[&mesh],
        Settings {
            orientation_step_deg: 5,
            ..Settings::default()
        },
        &|| false,
    )
    .unwrap();
    let row = get(&coarse, "orientation");
    assert_eq!(row.metrics["coarsened"], true);
    assert!(row.metrics["ranked"].as_array().unwrap().len() <= 384);
}
