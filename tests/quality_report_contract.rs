//! Analytic report fixtures: test the reporting contract, not a printer.
use nodes::model::{Mesh, Value};
use nodes::quality_report::{Check, Finding, Report, Settings, Severity, Source, Status, inspect};
use serde_json::Value as Json;
use std::sync::Arc;

fn box_mesh(x: f64, y: f64, z: f64) -> Mesh {
    Mesh {
        vertices: vec![
            [0., 0., 0.],
            [x, 0., 0.],
            [x, y, 0.],
            [0., y, 0.],
            [0., 0., z],
            [x, 0., z],
            [x, y, z],
            [0., y, z],
        ],
        triangles: vec![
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
        ],
    }
}

fn report(mesh: Mesh) -> Report {
    inspect(&Value::Mesh(Arc::new(mesh)), Settings::default(), &|| false).unwrap()
}

fn finding(r: &Report, check: Check) -> &Finding {
    r.findings.iter().find(|f| f.check == check).unwrap()
}

fn near(r: &Report, check: Check, field: &str, expected: f64) {
    let actual = finding(r, check).metrics[field].as_f64().unwrap();
    assert!((actual - expected).abs() <= 1e-9, "{actual} != {expected}");
}

#[test]
fn box_and_roundtrip() {
    let mesh = box_mesh(10., 5., 2.);
    let value = Value::Mesh(Arc::new(mesh.clone()));
    let r = inspect(&value, Settings::default(), &|| false).unwrap();
    assert_eq!(value, Value::Mesh(Arc::new(mesh)));
    assert_eq!(r.source, Source::Mesh);
    assert_eq!(r.findings.len(), Check::ALL.len());
    for c in Check::ALL {
        assert_eq!(r.findings.iter().filter(|f| f.check == c).count(), 1);
    }
    assert_eq!(finding(&r, Check::MeshClosure).status, Status::Checked);
    assert_eq!(finding(&r, Check::SelfContact).status, Status::Approximate);
    near(&r, Check::Thickness, "sampled_minimum_mm", 2.);
    near(&r, Check::Volume, "estimated_volume_mm3", 100.);
    near(&r, Check::Weight, "estimated_solid_pla_g", 0.124);
    near(&r, Check::Overhang, "area_percent", 0.);
    assert_eq!(finding(&r, Check::BedFit).metrics["fits_aabb"], true);
    assert_eq!(finding(&r, Check::Manufacturing).status, Status::Unchecked);
    assert_eq!(finding(&r, Check::Colors).status, Status::Unchecked);
    assert!(!r.printability_verified);
    let json = r.to_json().unwrap();
    let decoded: Report = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, r);
    assert_eq!(decoded.to_text(), r.to_text());
    assert_eq!(
        inspect(&value, Settings::default(), &|| false)
            .unwrap()
            .to_json()
            .unwrap(),
        json
    );
    assert!(
        r.findings
            .windows(2)
            .all(|p| p[0].severity <= p[1].severity)
    );
}

#[test]
fn broken_open_and_empty() {
    let mut m = box_mesh(10., 5., 2.);
    m.triangles.pop();
    let r = report(m);
    assert_eq!(finding(&r, Check::MeshClosure).status, Status::Defect);
    assert_eq!(finding(&r, Check::MeshClosure).metrics["boundary_edges"], 3);
    assert_eq!(finding(&r, Check::Thickness).metrics, Json::Null);
    assert_eq!(r.findings[0].severity, Severity::Error);
    let text = r.to_text();
    assert!(text.find("【エラー】").unwrap() < text.find("【警告】").unwrap());
    let r = report(Mesh::default());
    assert_eq!(finding(&r, Check::MeshClosure).status, Status::Defect);
    let mut m = box_mesh(1., 1., 1.);
    m.triangles[0][0] = u32::MAX;
    let r = report(m);
    assert_eq!(finding(&r, Check::MeshValidity).status, Status::Failed);
    assert_eq!(finding(&r, Check::MeshClosure).status, Status::Unchecked);
    let mut m = box_mesh(1., 1., 1.);
    m.triangles[0][1] = 0;
    let r = report(m);
    assert_eq!(finding(&r, Check::MeshValidity).status, Status::Defect);
    assert_eq!(finding(&r, Check::Thickness).status, Status::Unchecked);
}

#[test]
fn thin_oversize_and_reversed() {
    let r = report(box_mesh(200., 10., 0.25));
    assert_eq!(finding(&r, Check::BedFit).status, Status::Defect);
    assert_eq!(finding(&r, Check::Thickness).status, Status::Approximate);
    assert_eq!(finding(&r, Check::Thickness).severity, Severity::Warning);
    near(&r, Check::Thickness, "sampled_minimum_mm", 0.25);
    let mut m = box_mesh(10., 5., 2.);
    for t in &mut m.triangles {
        t.swap(1, 2);
    }
    let r = report(m);
    assert_eq!(finding(&r, Check::LocalNormals).status, Status::Checked);
    assert_eq!(
        finding(&r, Check::OutwardOrientation).metrics["positive_signed_integral"],
        false
    );
    assert_eq!(finding(&r, Check::Weight).metrics, Json::Null);
}

#[test]
fn multiple_shells_do_not_get_physical_weight() {
    let mut m = box_mesh(2., 2., 2.);
    let other = box_mesh(2., 2., 2.);
    m.vertices
        .extend(other.vertices.iter().map(|p| [p[0] + 10., p[1], p[2]]));
    m.triangles
        .extend(other.triangles.iter().map(|t| t.map(|v| v + 8)));
    let r = report(m);
    assert_eq!(finding(&r, Check::Volume).status, Status::Unchecked);
    near(&r, Check::Volume, "signed_surface_integral_mm3", 16.);
    assert_eq!(finding(&r, Check::Weight).metrics, Json::Null);
}

#[test]
fn crossing_is_a_candidate_not_exact() {
    let r = report(Mesh {
        vertices: vec![
            [0., 0., 0.],
            [2., 0., 0.],
            [0., 2., 0.],
            [0.5, 0.5, -1.],
            [0.5, 0.5, 1.],
            [1., 1., 0.],
        ],
        triangles: vec![[0, 1, 2], [3, 4, 5]],
    });
    let f = finding(&r, Check::SelfContact);
    assert_eq!(f.status, Status::Approximate);
    assert_eq!(f.severity, Severity::Warning);
    assert_eq!(f.metrics["candidate_pairs"], 1);
}

#[test]
fn cancellation_invalid_settings_and_unsupported() {
    let v = Value::Mesh(Arc::new(box_mesh(10., 5., 2.)));
    let r = inspect(&v, Settings::default(), &|| true).unwrap();
    assert!(r.cancelled);
    assert_eq!(finding(&r, Check::MeshValidity).status, Status::Cancelled);
    assert_eq!(finding(&r, Check::Thickness).metrics, Json::Null);
    let settings = Settings {
        min_wall_mm: f64::NAN,
        ..Settings::default()
    };
    assert!(inspect(&v, settings, &|| false).is_err());
    let r = inspect(&Value::Number(3.), Settings::default(), &|| false).unwrap();
    assert_eq!(r.source, Source::Unsupported);
    assert_eq!(finding(&r, Check::MeshValidity).status, Status::Unchecked);
    assert!(!r.printability_verified);
}

#[test]
fn native_brep_is_distinct_from_preview() {
    use nodes::kernel_bridge::BrepValue;
    use solidcraft_geom::Vec3;
    use solidcraft_kernel::box_solid;

    let body = box_solid(Vec3::ZERO, Vec3::new(10., 5., 2.)).unwrap();
    let v = Value::Brep(Arc::new(BrepValue::new(body, &|| false).unwrap()));
    let r = inspect(&v, Settings::default(), &|| false).unwrap();
    assert_eq!(r.source, Source::NativeBrep);
    assert_eq!(
        finding(&r, Check::NativeClosure).metrics["cached_native_closed"],
        true
    );
    assert_eq!(finding(&r, Check::Tolerance).status, Status::Unchecked);
    assert_ne!(finding(&r, Check::SelfContact).status, Status::Checked);
    assert!(!r.printability_verified);
}

#[test]
fn isolated_low_vertex_cannot_change_print_bed_or_overhang() {
    let mut mesh = box_mesh(10., 5., 2.);
    mesh.vertices.push([0., 0., -100.]);
    let r = report(mesh);
    assert_eq!(finding(&r, Check::MeshValidity).severity, Severity::Warning);
    for check in [Check::Dimensions, Check::BedFit, Check::Overhang] {
        assert_eq!(finding(&r, check).status, Status::Unchecked);
        assert_eq!(finding(&r, check).metrics, Json::Null);
    }
    near(&r, Check::Volume, "estimated_volume_mm3", 100.);
}

#[test]
fn cooperative_partial_failure_preserves_completed_checks() {
    use std::cell::Cell;

    let v = Value::Mesh(Arc::new(box_mesh(10., 5., 2.)));
    let mut found_partial = false;
    for limit in 2..=128 {
        let calls = Cell::new(0);
        let stop = || {
            let next = calls.get() + 1;
            calls.set(next);
            next >= limit
        };
        let r = inspect(&v, Settings::default(), &stop).unwrap();
        if r.cancelled
            && finding(&r, Check::MeshValidity).status == Status::Checked
            && finding(&r, Check::Thickness).status == Status::Cancelled
        {
            assert_eq!(r.findings.len(), Check::ALL.len());
            assert_eq!(finding(&r, Check::Thickness).metrics, Json::Null);
            assert!(!r.printability_verified);
            found_partial = true;
            break;
        }
    }
    assert!(found_partial);
}

#[test]
fn console_and_library_report_identical_selected_value() {
    use nodes::graph_api;
    use nodes::model::{Graph, NodeKind};
    use nodes::persistence::{self, Project};
    use std::fs;
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    // The clock alone is too coarse on Windows: parallel tests can read the same tick.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = format!(
        "{now}-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let temp =
        Temp(std::env::temp_dir().join(format!("nodes-quality-test-{}-{now}", std::process::id())));
    fs::create_dir(&temp.0).unwrap();
    let project_path = temp.0.join("品質テスト.morph");
    let settings_path = temp.0.join("settings.json");
    let settings = Settings {
        bed_mm: [7., 7., 7.],
        samples: 12,
        ..Settings::default()
    };
    fs::write(&settings_path, serde_json::to_vec(&settings).unwrap()).unwrap();
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Box, [0., 0.]).unwrap();
    for (key, val) in [("width", 10.), ("depth", 5.), ("height", 2.)] {
        graph.node_mut(id).unwrap().params.insert(key.into(), val);
    }
    persistence::save(
        &project_path,
        &Project::new("quality fixture", graph.clone()),
    )
    .unwrap();
    let evaluated = graph_api::evaluate(&graph, &|| false).unwrap();
    let tree = evaluated.outputs[&id].as_ref().unwrap();
    let (path, items) = tree
        .branches
        .iter()
        .find(|(_, items)| !items.is_empty())
        .unwrap();
    let expected = inspect(&items[0], settings, &|| false).unwrap();
    let path = serde_json::to_string(path).unwrap();
    let id = id.to_string();
    let invoke = |index: &str| {
        Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
            .arg("quality")
            .arg(&project_path)
            .arg(&id)
            .arg(&path)
            .arg(index)
            .arg(&settings_path)
            .args(["--timeout-ms", "60000"])
            .output()
            .unwrap()
    };
    let output = invoke("0");
    let body: Json = serde_json::from_slice(&output.stdout).unwrap();
    assert!(output.status.success(), "{body}");
    assert_eq!(
        body["result"]["quality"],
        serde_json::to_value(&expected).unwrap()
    );
    assert_eq!(body["result"]["text"], expected.to_text());
    let missing = invoke("999999");
    assert!(!missing.status.success());
    let body: Json = serde_json::from_slice(&missing.stdout).unwrap();
    assert_eq!(body["error"]["code"], "missing_value");
}
