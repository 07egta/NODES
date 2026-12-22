use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn key(key: egui::Key, pressed: bool, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers,
    }
}

#[test]
fn geometry_drop_does_not_edit_the_document_behind_save_as() {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "nodes-save-as-geometry-drop-{}-{}",
        std::process::id(),
        nonce.as_nanos(),
    )));
    std::fs::create_dir(&scratch.0).unwrap();
    let source = scratch.0.join("元の作品.morph");
    let target = scratch.0.join("別名の作品.morph");
    let mesh = scratch.0.join("三角形.stl");
    let mut graph = Graph::default();
    let selected = graph.add(NodeKind::Number, [5., 10.]).unwrap();
    persistence::save(&source, &Project::new("別名の作品", graph.clone())).unwrap();
    std::fs::write(
        &mesh,
        b"solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid t\n",
    )
    .unwrap();
    let source_bytes = std::fs::read(&source).unwrap();
    let mesh_bytes = std::fs::read(&mesh).unwrap();
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(
        &cc,
        Some(source.clone()),
        Some(scratch.0.join("unused.png")),
    );
    assert_eq!(app.project.graph, graph);
    app.recovery.clear();
    app.workspace_mode = WorkspaceMode::Mixed;
    app.canvas.select_only(selected);
    let selection = app.canvas.selected.clone();
    let mut app_frame = eframe::Frame::_new_kittest();
    let mut draw = |app: &mut NodesApp,
                    events: Vec<egui::Event>,
                    modifiers: egui::Modifiers,
                    drop_mesh: bool| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1800., 900.),
                )),
                events,
                modifiers,
                dropped_files: if drop_mesh {
                    vec![egui::DroppedFile {
                        path: Some(mesh.clone()),
                        ..Default::default()
                    }]
                } else {
                    Vec::new()
                },
                ..Default::default()
            },
            |ctx| eframe::App::update(app, ctx, &mut app_frame),
        );
    };

    let none = egui::Modifiers::NONE;
    draw(&mut app, vec![], none, false);
    assert!(!app.dirty && !app.history.can_undo());
    assert!(!ctx.wants_keyboard_input());
    let save_as = egui::Modifiers {
        shift: true,
        ..egui::Modifiers::COMMAND
    };
    draw(
        &mut app,
        vec![key(egui::Key::S, true, save_as)],
        save_as,
        false,
    );
    draw(&mut app, vec![key(egui::Key::S, false, none)], none, false);
    assert!(matches!(
        app.file_picker.as_ref().map(|picker| picker.task),
        Some(FileTask::Save)
    ));
    assert!(app.departure_modal_active() && ctx.wants_keyboard_input());

    draw(&mut app, vec![], none, true);
    assert!(matches!(
        app.file_picker.as_ref().map(|picker| picker.task),
        Some(FileTask::Save)
    ));
    assert_eq!(app.file_path.as_deref(), Some(source.as_path()));
    assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
    assert_eq!(std::fs::read(&mesh).unwrap(), mesh_bytes);
    assert!(!target.exists());
    if app.project.graph != graph {
        let [original, injected] = app.project.graph.nodes.as_slice() else {
            panic!("geometry drop did not produce one authentic import node");
        };
        assert_eq!(original.id, selected);
        assert_eq!(injected.kind, NodeKind::ImportMesh);
        assert_eq!(injected.script, mesh.to_str().unwrap());
        assert!(app.dirty && app.history.can_undo());
        panic!("geometry drop edited the document behind the Save As picker");
    }
    assert_eq!(app.canvas.selected, selection);
    assert!(!app.dirty && !app.history.can_undo());

    draw(
        &mut app,
        vec![key(egui::Key::Enter, true, none)],
        none,
        false,
    );
    assert!(app.file_picker.is_none(), "Save As did not accept Enter");
    assert_eq!(app.file_path.as_deref(), Some(target.as_path()));
    assert_eq!(persistence::load(&target).unwrap().graph, graph);
    let target_bytes = std::fs::read(&target).unwrap();

    draw(
        &mut app,
        vec![key(egui::Key::Enter, false, none)],
        none,
        false,
    );
    draw(&mut app, vec![], none, true);
    assert_eq!(app.project.graph.nodes.len(), 2);
    let imported = &app.project.graph.nodes[1];
    assert_eq!(imported.kind, NodeKind::ImportMesh);
    assert_eq!(imported.script, mesh.to_str().unwrap());
    assert!(app.dirty && app.history.can_undo());
    assert_eq!(std::fs::read(&target).unwrap(), target_bytes);

    let undo = egui::Modifiers::COMMAND;
    draw(&mut app, vec![key(egui::Key::Z, true, undo)], undo, false);
    assert_eq!(app.project.graph, graph);
    assert!(!app.dirty);
    assert!(app.history.can_redo() && !app.history.can_undo());
    assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
    assert_eq!(std::fs::read(&target).unwrap(), target_bytes);
    assert_eq!(std::fs::read(&mesh).unwrap(), mesh_bytes);
}

#[test]
fn same_frame_save_as_shortcut_and_geometry_drop_does_not_edit_the_document() {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "nodes-save-as-shortcut-drop-{}-{}",
        std::process::id(),
        nonce.as_nanos(),
    )));
    std::fs::create_dir(&scratch.0).unwrap();
    let source = scratch.0.join("元の作品.morph");
    let target = scratch.0.join("別名の作品.morph");
    let mesh = scratch.0.join("三角形.stl");
    let mut graph = Graph::default();
    let selected = graph.add(NodeKind::Number, [5., 10.]).unwrap();
    persistence::save(&source, &Project::new("別名の作品", graph.clone())).unwrap();
    std::fs::write(
        &mesh,
        b"solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid t\n",
    )
    .unwrap();
    let source_bytes = std::fs::read(&source).unwrap();
    let mesh_bytes = std::fs::read(&mesh).unwrap();
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(
        &cc,
        Some(source.clone()),
        Some(scratch.0.join("unused.png")),
    );
    assert_eq!(app.project.graph, graph);
    app.recovery.clear();
    app.workspace_mode = WorkspaceMode::Mixed;
    app.canvas.select_only(selected);
    let selection = app.canvas.selected.clone();
    let mut app_frame = eframe::Frame::_new_kittest();
    let mut draw = |app: &mut NodesApp,
                    events: Vec<egui::Event>,
                    modifiers: egui::Modifiers,
                    drop_mesh: bool| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1800., 900.),
                )),
                events,
                modifiers,
                dropped_files: if drop_mesh {
                    vec![egui::DroppedFile {
                        path: Some(mesh.clone()),
                        ..Default::default()
                    }]
                } else {
                    Vec::new()
                },
                ..Default::default()
            },
            |ctx| eframe::App::update(app, ctx, &mut app_frame),
        );
    };

    let none = egui::Modifiers::NONE;
    draw(&mut app, vec![], none, false);
    assert!(!app.dirty && !app.history.can_undo());
    assert!(!ctx.wants_keyboard_input());
    let save_as = egui::Modifiers {
        shift: true,
        ..egui::Modifiers::COMMAND
    };
    // Deliver Ctrl+Shift+S and the STL drop in the same RawInput frame.
    draw(
        &mut app,
        vec![key(egui::Key::S, true, save_as)],
        save_as,
        true,
    );
    assert!(matches!(
        app.file_picker.as_ref().map(|picker| picker.task),
        Some(FileTask::Save)
    ));
    // Save As is created after file_dialog() has already run for this update,
    // so only its departure ownership is visible in this same frame.
    assert!(app.departure_modal_active());
    assert_eq!(app.file_path.as_deref(), Some(source.as_path()));
    assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
    assert_eq!(std::fs::read(&mesh).unwrap(), mesh_bytes);
    assert!(!target.exists());
    if app.project.graph != graph {
        let [original, injected] = app.project.graph.nodes.as_slice() else {
            panic!("geometry drop did not produce one authentic import node");
        };
        assert_eq!(original.id, selected);
        assert_eq!(injected.kind, NodeKind::ImportMesh);
        assert_eq!(injected.script, mesh.to_str().unwrap());
        assert!(app.dirty && app.history.can_undo());
        panic!("geometry drop edited the document behind a same-frame Save As shortcut");
    }
    // The picker first draws on the following frame, when its filename field
    // takes keyboard focus. The blocked drop must not return with that frame.
    draw(&mut app, vec![], none, false);
    assert!(app.departure_modal_active() && ctx.wants_keyboard_input());
    assert_eq!(app.canvas.selected, selection);
    assert!(!app.dirty && !app.history.can_undo());
}
