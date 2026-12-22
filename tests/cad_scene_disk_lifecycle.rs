//! Independent on-disk Bake/edit/reference lifecycle fixtures for #1062/#403.
//! Uses public document APIs only; the desktop viewport is not exercised.
use nodes::cad_scene::{CadDiagnostic, CadMetadata, SourceSlot};
use nodes::curve_geometry::CurveGeometry;
use nodes::engine::Evaluator;
use nodes::kernel_bridge;
use nodes::model::{Graph, Mesh, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{self, History, Project};
use nodes::subd::Cage;
use nodes::surface_kernel::{ExactSurface, Surface, SurfaceValue};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = format!(
            "{nonce}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let path =
            std::env::temp_dir().join(format!("nodes-cad-{label}-{}-{nonce}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn metadata(label: &str, edited: bool) -> CadMetadata {
    CadMetadata {
        name: format!("部品/{label}/{edited}"),
        layer: "製品/独立形状".into(),
        color: if edited {
            [12, 34, 56, 78]
        } else {
            [91, 82, 73, 64]
        },
        attributes: BTreeMap::from([
            ("part".into(), label.into()),
            ("状態".into(), if edited { "編集済" } else { "原形" }.into()),
        ]),
    }
}

fn bounds(mesh: &Mesh) -> ([f64; 3], [f64; 3]) {
    assert!(!mesh.vertices.is_empty());
    let mut low = mesh.vertices[0];
    let mut high = low;
    for point in &mesh.vertices {
        for ((lo, hi), x) in low.iter_mut().zip(&mut high).zip(point) {
            *lo = lo.min(*x);
            *hi = hi.max(*x);
        }
    }
    (low, high)
}

fn assert_geometry(actual: &Value, expected: &Value) {
    assert_eq!(actual.kind(), expected.kind());
    match (actual, expected) {
        (Value::Curve(a), Value::Curve(b)) => {
            assert!(a.geometry.is_some());
            assert_eq!(a.geometry, b.geometry);
        }
        (Value::Surface(a), Value::Surface(b)) => {
            assert_eq!(
                a.geometry().exact_form().unwrap(),
                b.geometry().exact_form().unwrap()
            );
        }
        (Value::Brep(a), Value::Brep(b)) => {
            assert!(!a.body().is_mesh());
            assert!(a.native_is_closed());
            assert_eq!(a.face_count(), b.face_count());
            assert_eq!(a.edge_count(), b.edge_count());
            assert!((a.volume().unwrap() - b.volume().unwrap()).abs() < 1e-6);
            let (lo_a, hi_a) = bounds(a.preview());
            let (lo_b, hi_b) = bounds(b.preview());
            for (x, y) in lo_a
                .into_iter()
                .chain(hi_a)
                .zip(lo_b.into_iter().chain(hi_b))
            {
                assert!((x - y).abs() < 1e-6);
            }
        }
        (Value::Cage(a), Value::Cage(b)) => {
            assert_eq!(a.vertices(), b.vertices());
            assert_eq!(a.faces(), b.faces());
            assert_eq!(a.creases(), b.creases());
            assert_eq!(a.semi_sharp_edges(), b.semi_sharp_edges());
        }
        (a, b) => assert_eq!(a, b),
    }
}

fn assert_outputs(project: &Project, expected: &[(NodeId, &Value)]) {
    let evaluation = Evaluator::default().evaluate(&project.graph, &|| false);
    for &(node, value) in expected {
        let tree = evaluation.outputs[&node].as_ref().unwrap();
        assert_eq!(tree.branches.len(), 1);
        assert_eq!(tree.item_count(), 1);
        assert_geometry(&tree.branches[&vec![0]][0], value);
    }
}

fn lifecycle(label: &str, initial: Value, edited: Value) {
    let scratch = Scratch::new(label);
    let file = scratch.0.join("独立形状.morph");
    let mut project = Project::new(label, Graph::default());
    let source = project.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    project
        .graph
        .bake_node(source, &Tree::single(initial.clone()))
        .unwrap();
    let slot = SourceSlot {
        node: source,
        path: vec![0],
        index: 0,
    };
    let before_bake = project.graph.clone();
    let id = project
        .cad_bake(slot.clone(), metadata(label, false), &|| false)
        .unwrap();
    assert_eq!(project.graph, before_bake);
    let a = project.cad_reference(id, [100., 0.], &|| false).unwrap();
    let b = project.cad_reference(id, [100., 100.], &|| false).unwrap();
    let sink = project.graph.add(NodeKind::Reroute, [200., 0.]).unwrap();
    project.cad_connect(a, sink, "value").unwrap();
    persistence::save(&file, &project).unwrap();
    let initial_bytes = fs::read(&file).unwrap();
    let mut project = persistence::load(&file).unwrap();
    let original = project.clone();
    let mut history = History::default();
    history.checkpoint(&project);

    project
        .cad_replace_geometry(id, &edited, &|| false)
        .unwrap();
    project.cad_set_metadata(id, metadata(label, true)).unwrap();
    assert_eq!(project.graph, original.graph);
    assert_eq!(project.cad_scene.get(id).unwrap().revision(), 1);
    let changed = project.clone();
    assert!(history.undo(&mut project));
    assert_eq!(project, original);
    assert!(history.redo(&mut project));
    assert_eq!(project, changed);

    persistence::save_with_backup(&file, &project).unwrap();
    let backup = scratch
        .0
        .join(".nodes-backups")
        .join("独立形状.morph")
        .join("previous.morph");
    assert_eq!(fs::read(backup).unwrap(), initial_bytes);
    let mut project = persistence::load(&file).unwrap();
    let object = project.cad_scene.get(id).unwrap();
    assert_eq!(object.id(), id);
    assert_eq!(object.source(), Some(&slot));
    assert_eq!(object.metadata(), &metadata(label, true));
    assert_eq!(object.revision(), 1);
    assert_geometry(&object.local_value(&|| false).unwrap(), &edited);
    assert_outputs(
        &project,
        &[
            (source, &initial),
            (a, &initial),
            (b, &initial),
            (sink, &initial),
        ],
    );
    let stale_a = CadDiagnostic::StaleReference {
        object: id,
        node: a,
    };
    let stale_b = CadDiagnostic::StaleReference {
        object: id,
        node: b,
    };
    let diagnostics = project.cad_scene.diagnostics(&project.graph);
    assert_eq!(diagnostics.len(), 2);
    assert!(diagnostics.contains(&stale_a));
    assert!(diagnostics.contains(&stale_b));
    let before = project.clone();
    assert!(project.cad_refresh_reference(a, &|| true).is_err());
    assert_eq!(project, before);
    assert!(project.cad_remove(id).is_err());
    assert_eq!(project, before);

    // Refresh A only. B must survive a second disk round trip with its old
    // snapshot and stale marker; the existing downstream wire stays intact.
    project.cad_refresh_reference(a, &|| false).unwrap();
    persistence::save(&file, &project).unwrap();
    let mut project = persistence::load(&file).unwrap();
    assert_eq!(project.cad_scene.diagnostics(&project.graph), vec![stale_b]);
    assert_outputs(
        &project,
        &[
            (source, &initial),
            (a, &edited),
            (b, &initial),
            (sink, &edited),
        ],
    );
    project.cad_refresh_reference(b, &|| false).unwrap();
    assert!(project.cad_scene.diagnostics(&project.graph).is_empty());
    assert_outputs(
        &project,
        &[
            (source, &initial),
            (a, &edited),
            (b, &edited),
            (sink, &edited),
        ],
    );

    // Refresh from the original node explicitly, keeping metadata and ID.
    // Both references remain edited snapshots until individually refreshed.
    project.cad_refresh_source(id, &|| false).unwrap();
    let object = project.cad_scene.get(id).unwrap();
    assert_eq!(object.id(), id);
    assert_eq!(object.revision(), 2);
    assert_eq!(object.metadata(), &metadata(label, true));
    assert_geometry(&object.local_value(&|| false).unwrap(), &initial);
    project.cad_detach_source(id).unwrap();
    let before = project.clone();
    assert!(project.cad_refresh_source(id, &|| false).is_err());
    assert_eq!(project, before);

    // Detaching one of two references must not permit premature deletion.
    project.cad_detach_reference(a).unwrap();
    let before = project.clone();
    assert!(project.cad_remove(id).is_err());
    assert_eq!(project, before);
    project.cad_detach_reference(b).unwrap();
    project.cad_remove(id).unwrap();
    persistence::save(&file, &project).unwrap();
    let project = persistence::load(&file).unwrap();
    assert!(project.cad_scene.get(id).is_none());
    assert!(project.cad_scene.references().is_empty());
    assert_outputs(
        &project,
        &[
            (source, &initial),
            (a, &edited),
            (b, &edited),
            (sink, &edited),
        ],
    );
}

fn curve(radius: f64) -> Value {
    Value::Curve(Arc::new(
        kernel_bridge::curve_value(
            CurveGeometry::circle([0., 0., 0.], [0., 0., 1.], radius).unwrap(),
            &|| false,
        )
        .unwrap(),
    ))
}

fn surface(z: f64) -> Value {
    let surface = Surface::from_exact_form(ExactSurface::Nurbs {
        nu: 2,
        nv: 2,
        pu: 1,
        pv: 1,
        ku: vec![0., 0., 1., 1.],
        kv: vec![0., 0., 1., 1.],
        points: vec![[0., 0., 0.], [0., 2., 0.], [3., 0., 0.], [3., 2., z]],
        weights: vec![1., 2., 1., 1.],
    })
    .unwrap();
    Value::Surface(Arc::new(SurfaceValue::new(surface, &|| false).unwrap()))
}

fn brep(width: f64) -> Value {
    let body = kernel_bridge::box_solid(width, 3., 4., &|| false).unwrap();
    assert_eq!(body.face_count(), 6);
    assert!((body.volume().unwrap() - width * 12.).abs() < 1e-6);
    Value::Brep(Arc::new(body))
}

fn mesh(x: f64) -> Value {
    Value::Mesh(Arc::new(Mesh {
        vertices: vec![[0., 0., 0.], [x, 0., 0.], [0., 3., 0.]],
        triangles: vec![[0, 1, 2]],
    }))
}

fn cage(width: f64) -> Value {
    let base = Cage::box_cage(width, 4., 5., &|| false).unwrap();
    let face = &base.faces()[0];
    let soft = (face[0].min(face[1]), face[0].max(face[1]));
    let hard = (face[1].min(face[2]), face[1].max(face[2]));
    Value::Cage(Arc::new(
        Cage::from_stored(
            base.vertices().to_vec(),
            base.faces().to_vec(),
            BTreeSet::from([hard]),
            BTreeMap::from([(soft, 1.5)]),
            &|| false,
        )
        .unwrap(),
    ))
}

#[test]
fn curve_disk_lifecycle() {
    lifecycle("curve", curve(2.), curve(4.));
}

#[test]
fn nurbs_surface_disk_lifecycle() {
    lifecycle("surface", surface(1.), surface(3.));
}

#[test]
fn brep_disk_lifecycle() {
    lifecycle("brep", brep(2.), brep(5.));
}

#[test]
fn mesh_disk_lifecycle() {
    lifecycle("mesh", mesh(2.), mesh(5.));
}

#[test]
fn subd_disk_lifecycle() {
    lifecycle("subd", cage(3.), cage(6.));
}
