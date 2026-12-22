use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn choose_part(app: &mut NodesApp, ctx: &egui::Context, root: &Path) {
    app.file_picker = Some(FilePicker::new(
        FileTask::LoadPart,
        root.to_owned(),
        "部品.morphpart".into(),
    ));
    for enter in [false, true] {
        let events = if enter {
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: Some(egui::Key::Enter),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]
        } else {
            vec![]
        };
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200., 800.),
                )),
                events,
                ..Default::default()
            },
            |ctx| app.file_dialog(ctx),
        );
    }
    assert!(
        app.file_picker.is_none(),
        "the picker must dispatch the file"
    );
}

fn part_placement_is_atomic(full: bool) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let root = Scratch(std::env::temp_dir().join(format!(
        "nodes-atomic-part-{}-{}",
        std::process::id(),
        now.as_nanos()
    )));
    std::fs::create_dir(&root.0).unwrap();
    let file = root.0.join("部品.morphpart");
    let mut part_graph = Graph::default();
    let output = part_graph.add(NodeKind::Add, [0., 0.]).unwrap();
    let def = cluster::ClusterDef {
        id: 1,
        name: "部品の例".into(),
        graph: part_graph,
        inputs: vec![],
        output,
    };
    let library = Graph {
        clusters: vec![def],
        ..Graph::default()
    };
    cluster::save_part(&file, &library, 1).unwrap();
    let part_bytes = std::fs::read(&file).unwrap();

    let mut original = Graph::default();
    let selected = original.add(NodeKind::Add, [0., 0.]).unwrap();
    if full {
        for _ in 1..nodes::model::MAX_NODES {
            original.add(NodeKind::Reroute, [0., 0.]).unwrap();
        }
    }
    let available_id = original.next_id;
    if !full {
        original.next_id = u64::MAX;
    }
    let source = root.0.join("作品.morph");
    persistence::save(&source, &Project::new("作品", original.clone())).unwrap();
    let source_bytes = std::fs::read(&source).unwrap();
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(&cc, Some(source.clone()), Some(root.0.join("unused.png")));
    assert_eq!(app.project.graph, original);
    app.canvas.select_only(selected);
    assert!(!app.dirty);

    choose_part(&mut app, &ctx, &root.0);

    assert!(
        app.project.graph.clusters.is_empty(),
        "a placement failure must not keep imported definitions"
    );
    assert_eq!(app.project.graph, original);
    assert!(app.canvas.selected.contains(&selected));
    assert!(!app.dirty);
    assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
    assert_eq!(std::fs::read(&file).unwrap(), part_bytes);

    // A fresh picker conversation has a fresh keyboard state.
    let retry_ctx = egui::Context::default();
    if full {
        app.project.graph.nodes.pop().unwrap();
    } else {
        app.project.graph.next_id = available_id;
    }
    choose_part(&mut app, &retry_ctx, &root.0);
    assert_eq!(app.project.graph.clusters.len(), 1);
    let new_node = app.project.graph.node(available_id).unwrap();
    assert_eq!(new_node.name, "部品の例");
    assert_eq!(new_node.cluster, Some(app.project.graph.clusters[0].id));
    assert!(app.canvas.selected.contains(&available_id));
    assert!(app.save(false));
    assert_eq!(persistence::load(&source).unwrap().graph, app.project.graph);
    assert_eq!(std::fs::read(&file).unwrap(), part_bytes);
}

#[test]
fn failed_part_placement_does_not_leave_imported_definitions() {
    part_placement_is_atomic(false);
}

#[test]
fn capacity_failure_does_not_leave_imported_definitions() {
    part_placement_is_atomic(true);
}
