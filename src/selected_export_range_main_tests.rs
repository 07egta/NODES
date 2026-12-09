//! Main-only source boundary; this is not a new export mode or CAD scene.
use super::*;
use nodes::model::{Mesh, Value};
use nodes::stl_export::{ExportOptions, OutputFormat, gather_meshes, prepare_bodies, write_bodies};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nodes-selected-range-{}-{stamp}-{serial}",
            std::process::id()
        ));
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// Inject distinguishable, already-evaluated meshes at the real app boundary.
// Geometry generation and mesh codecs are intentionally not under test.
fn triangle(x: f64) -> Tree {
    Tree::single(Value::Mesh(Arc::new(Mesh {
        vertices: vec![[x, 0., 0.], [x + 2., 0., 0.], [x, 3., 0.]],
        triangles: vec![[0, 1, 2]],
    })))
}

struct Fixture {
    app: NodesApp,
    scratch: Scratch,
    visible: NodeId,
    hidden: NodeId,
    output: NodeId,
    unrelated: NodeId,
}

impl Fixture {
    fn new() -> Self {
        let scratch = Scratch::new();
        let mut graph = Graph::default();
        let visible = graph.add(NodeKind::Vase, [0., 0.]).unwrap();
        let hidden = graph.add(NodeKind::Vase, [200., 0.]).unwrap();
        let output = graph.add(NodeKind::Output, [400., 0.]).unwrap();
        let unrelated = graph.add(NodeKind::Vase, [600., 0.]).unwrap();
        graph.node_mut(visible).unwrap().preview = true;
        graph.node_mut(hidden).unwrap().preview = false;
        graph.node_mut(output).unwrap().preview = false;
        graph.node_mut(unrelated).unwrap().preview = true;
        let project = Project::new("Selection range fixture", graph);
        let path = scratch.0.join("range.morph");
        persistence::save(&path, &project).unwrap();
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = NodesApp::new(&cc, Some(path), Some(scratch.0.join("unused.png")));
        app.edits = EditTracker::new(&app.project);
        app.canvas.selected.clear();
        app.evaluation = Some(Evaluation {
            outputs: [
                (visible, Ok(triangle(10.))),
                (hidden, Ok(triangle(30.))),
                (output, Ok(triangle(50.))),
                (unrelated, Ok(triangle(70.))),
            ]
            .into(),
            ..Default::default()
        });
        app.result_revision = app.revision;
        app.pending_compute = false;
        app.worker_failed = false;
        assert!(!app.stale());
        Self {
            app,
            scratch,
            visible,
            hidden,
            output,
            unrelated,
        }
    }

    fn select(&mut self, ids: &[NodeId]) {
        self.app.canvas.selected = ids.iter().copied().collect();
    }

    fn export(&self, trees: Result<Vec<Tree>, String>, path: &Path) -> Result<(), String> {
        let trees = trees?;
        let (meshes, skipped) = gather_meshes(&trees)?;
        assert_eq!(skipped, 0);
        let options = ExportOptions {
            place_on_bed: false,
            center_xy: false,
            ..Default::default()
        };
        let bodies = prepare_bodies(&meshes, &options)?;
        write_bodies(OutputFormat::StlBinary, path, &bodies, false)?;
        Ok(())
    }
}

// Independent binary STL oracle: exact triangle count, per-triangle coordinates.
// Integer coordinates are exactly representable as f32.
fn facet_x_minima(path: &Path) -> Vec<i32> {
    let bytes = std::fs::read(path).unwrap();
    let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
    assert_eq!(bytes.len(), 84 + count * 50);
    let mut xs = Vec::new();
    let (facets, remainder) = bytes[84..].as_chunks::<50>();
    assert!(remainder.is_empty());
    for facet in facets {
        let mut points = [[0.0_f32; 3]; 3];
        for (i, point) in points.iter_mut().enumerate() {
            for (axis, coordinate) in point.iter_mut().enumerate() {
                let offset = 12 + i * 12 + axis * 4;
                *coordinate = f32::from_le_bytes(facet[offset..offset + 4].try_into().unwrap());
            }
        }
        let x = points[0][0];
        assert_eq!(points, [[x, 0., 0.], [x + 2., 0., 0.], [x, 3., 0.]]);
        assert_eq!(x.fract(), 0.);
        xs.push(x as i32);
    }
    xs.sort_unstable();
    xs
}

#[test]
fn selected_binary_stl_excludes_unselected_and_explicit_outputs() {
    let mut f = Fixture::new();
    let before = f.app.project.clone();
    let path = f.scratch.0.join("selected.stl");

    f.select(&[f.visible]);
    f.export(f.app.stl_sources().selected, &path).unwrap();
    assert_eq!(facet_x_minima(&path), vec![10]);

    // Preview visibility is a presentation flag, not an export filter.
    // An explicitly selected non-preview node remains an export source.
    f.select(&[f.hidden, f.visible]);
    f.export(f.app.stl_sources().selected, &path).unwrap();
    assert_eq!(facet_x_minima(&path), vec![10, 30]);

    f.select(&[f.hidden]);
    f.export(f.app.stl_sources().selected, &path).unwrap();
    assert_eq!(facet_x_minima(&path), vec![30]);
    assert_eq!(f.app.project, before);
}

#[test]
fn normal_output_is_distinct_from_selected_mode() {
    let mut f = Fixture::new();
    let path = f.scratch.0.join("normal.stl");
    f.select(&[f.visible, f.hidden]);
    let sources = f.app.stl_sources();
    assert!(!sources.output_follows_selection);
    f.export(sources.output, &path).unwrap();
    assert_eq!(facet_x_minima(&path), vec![50]);

    // Once no Output node exists, ordinary output follows the canvas selection.
    f.app.project.graph.remove(f.output);
    f.app.edits = EditTracker::new(&f.app.project);
    f.app.evaluation.as_mut().unwrap().outputs.remove(&f.output);
    let sources = f.app.stl_sources();
    assert!(sources.output_follows_selection);
    f.export(sources.output, &path).unwrap();
    assert_eq!(facet_x_minima(&path), vec![10, 30]);

    f.select(&[]);
    let sources = f.app.stl_sources();
    assert!(sources.output.is_err());
    assert!(sources.selected.is_err());
}

#[test]
fn empty_failed_missing_and_stale_selection_never_replace_destination() {
    let mut f = Fixture::new();
    let path = f.scratch.0.join("preserve.stl");
    let absent = f.scratch.0.join("absent.stl");
    f.select(&[f.visible]);
    f.export(f.app.stl_sources().selected, &path).unwrap();
    let before = std::fs::read(&path).unwrap();

    f.select(&[]);
    let sources = f.app.stl_sources();
    assert!(sources.output.is_ok());
    assert!(f.export(sources.selected, &path).is_err());
    assert!(f.export(f.app.stl_sources().selected, &absent).is_err());
    assert!(!absent.exists());
    assert_eq!(std::fs::read(&path).unwrap(), before);

    f.app
        .evaluation
        .as_mut()
        .unwrap()
        .outputs
        .insert(f.unrelated, Err("fixture failure".into()));
    f.select(&[f.visible, f.unrelated]);
    assert!(f.export(f.app.stl_sources().selected, &path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);

    f.app
        .evaluation
        .as_mut()
        .unwrap()
        .outputs
        .remove(&f.unrelated);
    assert!(f.export(f.app.stl_sources().selected, &path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);

    f.select(&[f.visible]);
    f.app.pending_compute = true;
    assert!(f.export(f.app.stl_sources().selected, &path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}
