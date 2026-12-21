use nodes::model::{Mesh, NodeKind, Value};
use nodes::print_preflight::{REPORT_FIELDS, Settings, analyze, risk_faces};
use std::sync::Arc;

fn no() -> bool {
    false
}

fn cube(o: [f64; 3], d: [f64; 3]) -> Mesh {
    let vertices = [
        [0., 0., 0.],
        [1., 0., 0.],
        [1., 1., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [1., 0., 1.],
        [1., 1., 1.],
        [0., 1., 1.],
    ]
    .map(|p| std::array::from_fn(|i| o[i] + p[i] * d[i]))
    .to_vec();
    let triangles = vec![
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ];
    Mesh {
        vertices,
        triangles,
    }
}

fn join(mut a: Mesh, b: Mesh) -> Mesh {
    let offset = a.vertices.len() as u32;
    a.vertices.extend(b.vertices);
    a.triangles
        .extend(b.triangles.into_iter().map(|t| t.map(|v| v + offset)));
    a
}

fn value(mesh: Mesh) -> Value {
    Value::Mesh(Arc::new(mesh))
}

fn report(mesh: Mesh, settings: Settings) -> [f64; REPORT_FIELDS.len()] {
    analyze(&value(mesh), settings, &no).unwrap().values
}

#[test]
fn normal_box_and_floor_exclusion() {
    let mesh = cube([0.; 3], [10.; 3]);
    let r = report(mesh.clone(), Settings::default());
    assert_eq!(r[0], 0.);
    assert_eq!(r[2], 1.);
    assert_eq!(r[11], 0.);
    assert_eq!(r[12], 1.);
    assert!((r[15] - 10.).abs() < 1e-8);
    assert_eq!(r[18], 0.);
    assert_eq!(&r[20..23], &[10.; 3]);
    assert_eq!(r[23], 1.);
    assert!((r[24] - 1000.).abs() < 1e-8);
    assert!(
        risk_faces(&value(mesh), Settings::default(), &no)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn open_reversed_and_nonmanifold_are_not_passes() {
    let mut open = cube([0.; 3], [10.; 3]);
    open.triangles.pop();
    let r = report(open, Settings::default());
    assert_eq!(r[0], 2.);
    assert!(r[3] > 0.);
    assert_eq!(r[24], -1.);
    let mut reversed = cube([0.; 3], [10.; 3]);
    for t in &mut reversed.triangles {
        t.swap(1, 2);
    }
    let r = report(reversed, Settings::default());
    assert_eq!(r[0], 2.);
    assert_eq!(r[13], 1.);
    assert_eq!(r[15], -1.);
    let mut one = cube([0.; 3], [10.; 3]);
    one.triangles[0].swap(1, 2);
    assert!(report(one, Settings::default())[6] > 0.);
    let mut duplicate = cube([0.; 3], [10.; 3]);
    duplicate.triangles.push(duplicate.triangles[0]);
    let r = report(duplicate, Settings::default());
    assert_eq!(r[0], 2.);
    assert!(r[4] > 0.);
    assert!(r[7] > 0.);
}

#[test]
fn thin_layer_and_direction_change_warnings() {
    let thin = report(cube([0.; 3], [10., 10., 0.3]), Settings::default());
    assert_eq!(thin[0], 1.);
    assert_eq!(thin[27], 1.);
    assert!((thin[15] - 0.3).abs() < 1e-8);
    let settings = Settings {
        tilt_deg: 45.,
        overhang_deg: 30.,
        bed_mm: [12.; 3],
        ..Settings::default()
    };
    let mesh = cube([0.; 3], [10.; 3]);
    let r = report(mesh.clone(), settings);
    let ids = risk_faces(&value(mesh), settings, &no).unwrap();
    assert_eq!(r[18], ids.len() as f64);
    assert!(!ids.is_empty());
    assert!(ids.windows(2).all(|w| w[0] < w[1]));
    assert!((r[20] - 10. * 2f64.sqrt()).abs() < 1e-8);
    assert_eq!(r[23], 0.);
    let r = report(
        cube([0.; 3], [10.; 3]),
        Settings {
            layer_mm: 0.35,
            ..Settings::default()
        },
    );
    assert_eq!(r[26], 1.);
    assert_eq!(r[0], 1.);
}

#[test]
fn separated_small_shells_contacts_and_nesting() {
    let a = cube([0.; 3], [10.; 3]);
    let tiny = cube([20., 0., 5.], [0.2, 0.2, 0.1]);
    let r = report(join(a.clone(), tiny), Settings::default());
    assert_eq!(r[12], 2.);
    assert_eq!(r[14], 1.);
    assert_eq!(r[28], 1.);
    assert!((r[24] - 1000.004).abs() < 1e-7);
    let r = report(
        join(a.clone(), cube([5.; 3], [10.; 3])),
        Settings::default(),
    );
    assert!(r[11] > 0.);
    assert_eq!(r[0], 2.);
    assert_eq!(r[24], -1.);
    let r = report(join(a, cube([2.; 3], [2.; 3])), Settings::default());
    assert_eq!(r[11], 0.);
    assert_eq!(r[0], 3.);
    assert_eq!(r[24], -1.);
}

#[test]
fn bad_inputs_cancellation_and_solid_preview() {
    let mesh = value(cube([0.; 3], [10.; 3]));
    assert!(
        analyze(
            &mesh,
            Settings {
                nozzle_mm: f64::NAN,
                ..Settings::default()
            },
            &no
        )
        .is_err()
    );
    assert!(analyze(&mesh, Settings::default(), &|| true).is_err());
    assert!(risk_faces(&mesh, Settings::default(), &|| true).is_err());
    let mut broken = cube([0.; 3], [10.; 3]);
    broken.triangles[0][0] = u32::MAX;
    assert!(analyze(&value(broken), Settings::default(), &no).is_err());
    let solid = nodes::surface_kernel::ClosedSolid::centered_box(10., 10., 10.).unwrap();
    let r = analyze(&Value::Solid(Arc::new(solid)), Settings::default(), &no).unwrap();
    assert_eq!(r.values[1], 1.);
    assert_eq!(r.values[25], 1.);
    assert!((r.values[24] - 1000.).abs() < 1e-8);
}

#[test]
fn example_catalog_serialization_and_evaluation() {
    for kind in [NodeKind::PrintPreflight, NodeKind::PrintRiskFaces] {
        assert!(NodeKind::all().contains(&kind));
        assert!(nodes::graph_api::permitted(kind));
        assert_eq!(
            serde_json::from_str::<NodeKind>(&serde_json::to_string(&kind).unwrap()).unwrap(),
            kind
        );
    }
    let project: nodes::persistence::Project = serde_json::from_str(include_str!(
        "../examples/mesh-fabrication/print-preflight.morph"
    ))
    .unwrap();
    project.validate().unwrap();
    let evaluation = nodes::engine::Evaluator::default().evaluate(&project.graph, &no);
    for id in [1, 3, 4] {
        assert!(
            evaluation.outputs[&id].is_ok(),
            "{:?}",
            evaluation.outputs[&id]
        );
    }
    for id in [1, 3] {
        let output = evaluation.outputs[&id].as_ref().unwrap();
        assert_eq!(output.item_count(), REPORT_FIELDS.len());
    }
}

#[test]
fn exact_brep_preview_and_json_unknowns() {
    let body = nodes::kernel_bridge::box_solid(10., 10., 10., &no).unwrap();
    let r = analyze(&Value::Brep(Arc::new(body)), Settings::default(), &no).unwrap();
    assert_eq!(r.values[1], 2.);
    assert_eq!(r.values[25], 1.);
    assert!((r.values[24] - 1000.).abs() < 1e-7);
    let mut open = cube([0.; 3], [10.; 3]);
    open.triangles.pop();
    let r = analyze(&value(open), Settings::default(), &no).unwrap();
    let encoded = serde_json::to_string(&r.to_json()).unwrap();
    let json: serde_json::Value = serde_json::from_str(&encoded).unwrap();
    assert_eq!(json["schema_version"], 1);
    assert_eq!(
        json["fields"].as_object().unwrap().len(),
        REPORT_FIELDS.len()
    );
    assert!(json["fields"]["estimated_volume_mm3"].is_null());
    assert_eq!(json["fields"]["status"], 2.);
    assert!(!json["notes"].as_array().unwrap().is_empty());
}
