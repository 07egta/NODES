//! Focused CAD/node mode transition regressions, stacked on the existing CAD workspace shell.
//! No new document, scene, reference or Bake behavior is implemented here.
use super::*;

fn test_app() -> NodesApp {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx);
    // A screenshot context bypasses persisted user preferences.
    NodesApp::new(
        &cc,
        None,
        Some(PathBuf::from("mode-transition-fixture.png")),
    )
}

#[test]
fn mode_round_trip_keeps_document_pan_zoom_selection_camera_and_undo() {
    let mut app = test_app();
    app.switch_workspace(WorkspaceMode::Nodes);
    let original = app.project.clone();
    app.history.checkpoint(&original);
    let selected = app.project.graph.add(NodeKind::Box, [150., -70.]).unwrap();
    let second = app.project.graph.add(NodeKind::Move, [490., 120.]).unwrap();
    app.canvas.selected = BTreeSet::from([selected, second]);
    app.project.pan = [157., -83.];
    app.project.zoom = 1.375;
    app.viewport.orthographic = false;
    app.viewport.wireframe = true;
    app.canvas.hide_grid = true;
    app.canvas.hide_minimap = true;
    app.dirty = true;
    let edited = app.project.clone();
    let selection = app.canvas.selected.clone();
    let revision = app.revision;
    let pending = app.pending_compute;
    let undo = app.history.can_undo();
    let redo = app.history.can_redo();

    for mode in [
        WorkspaceMode::Cad,
        WorkspaceMode::Nodes,
        WorkspaceMode::Mixed,
        WorkspaceMode::Cad,
        WorkspaceMode::Nodes,
    ] {
        app.switch_workspace(mode);
        assert_eq!(app.workspace_mode, mode);
        assert!(!document_changed(&edited, &app.project));
        assert_eq!(app.project.pan, [157., -83.]);
        assert_eq!(app.project.zoom, 1.375);
        assert_eq!(app.canvas.selected, selection);
        assert!(!app.viewport.orthographic);
        assert!(app.viewport.wireframe);
        assert!(app.canvas.hide_grid);
        assert!(app.canvas.hide_minimap);
        assert!(app.dirty);
        assert_eq!(app.revision, revision);
        assert_eq!(app.pending_compute, pending);
        assert_eq!(app.history.can_undo(), undo);
        assert_eq!(app.history.can_redo(), redo);
    }
}

#[test]
fn switching_away_from_node_editing_cancels_only_transient_wires_and_popups() {
    let mut app = test_app();
    app.switch_workspace(WorkspaceMode::Nodes);
    let id = app.project.graph.add(NodeKind::Box, [0., 0.]).unwrap();
    app.canvas.select_only(id);
    app.project.pan = [-240., 90.];
    app.project.zoom = 0.8;
    app.dirty = true;
    app.edits = EditTracker::new(&app.project);
    app.canvas.connecting = Some(id);
    app.wire_source = Some(id);
    app.palette_open = true;
    app.find_open = true;
    app.focus_mode = true;
    let before = app.project.clone();
    let selection = app.canvas.selected.clone();

    app.switch_workspace(WorkspaceMode::Cad);
    assert_eq!(app.workspace_mode, WorkspaceMode::Cad);
    assert!(app.canvas.connecting.is_none());
    assert!(app.wire_source.is_none());
    assert!(!app.palette_open);
    assert!(!app.find_open);
    assert!(!app.focus_mode);
    assert!(app.dirty);
    assert_eq!(app.canvas.selected, selection);
    assert!(!document_changed(&before, &app.project));
    assert_eq!(app.project.pan, [-240., 90.]);
    assert_eq!(app.project.zoom, 0.8);

    // Returning to Nodes must not resurrect the unfinished connection or popup.
    app.switch_workspace(WorkspaceMode::Nodes);
    assert!(app.canvas.connecting.is_none());
    assert!(app.wire_source.is_none());
    assert!(!app.palette_open);
    assert!(!app.find_open);
    assert_eq!(app.canvas.selected, selection);
    assert!(!document_changed(&before, &app.project));
}

#[test]
fn same_mode_selection_is_a_strict_noop_for_transient_editing_state() {
    let mut app = test_app();
    app.switch_workspace(WorkspaceMode::Nodes);
    let id = app.project.graph.add(NodeKind::Box, [0., 0.]).unwrap();
    app.canvas.select_only(id);
    app.canvas.connecting = Some(id);
    app.wire_source = Some(id);
    app.palette_open = true;
    app.focus_mode = true;
    let before = app.project.clone();
    app.switch_workspace(WorkspaceMode::Nodes);
    assert_eq!(app.canvas.connecting, Some(id));
    assert_eq!(app.wire_source, Some(id));
    assert!(app.palette_open);
    assert!(app.focus_mode);
    assert!(!document_changed(&before, &app.project));
}

#[test]
fn repeated_switches_do_not_commit_edits_or_change_file_identity() {
    let mut app = test_app();
    app.switch_workspace(WorkspaceMode::Nodes);
    let id = app.project.graph.add(NodeKind::Box, [12., 34.]).unwrap();
    app.canvas.select_only(id);
    app.dirty = true;
    app.file_path = Some(PathBuf::from("fixture-existing-project.morph"));
    let before = app.project.clone();
    let path = app.file_path.clone();
    let selected = app.canvas.selected.clone();

    for _ in 0..8 {
        app.switch_workspace(WorkspaceMode::Cad);
        app.switch_workspace(WorkspaceMode::Nodes);
    }
    assert_eq!(app.file_path, path);
    assert!(app.dirty);
    assert_eq!(app.canvas.selected, selected);
    assert!(!document_changed(&before, &app.project));
}
