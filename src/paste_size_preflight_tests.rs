use super::*;

fn near_limit_project() -> (Project, BTreeSet<NodeId>) {
    let mut payload = "// linked worksheet revision\n".repeat(265);
    payload.push('1');
    let mut project = Project::new("paste near limit", Graph::default());
    let mut selected = BTreeSet::new();
    for _ in 0..900 {
        let id = project.graph.add(NodeKind::Script, [0., 0.]).unwrap();
        project.graph.node_mut(id).unwrap().script = payload.clone();
        selected.insert(id);
    }
    project.validate().unwrap();
    assert!(persistence::encode_normal_copy(&project).is_ok());
    (project, selected)
}

fn small_project() -> (Project, BTreeSet<NodeId>) {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let add = graph.add(NodeKind::Add, [220., 0.]).unwrap();
    graph.connect(number, add, "a").unwrap();
    (
        Project::new("paste small", graph),
        BTreeSet::from([number, add]),
    )
}

fn app_for(project: Project) -> (NodesApp, egui::Context) {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(
        &cc,
        None,
        Some(std::env::temp_dir().join("nodes-paste-size-preflight.png")),
    );
    app.project = project;
    app.file_path = Some(PathBuf::from("source-paste-size.morph"));
    app.file_source_bytes = Some(b"source bytes".to_vec());
    app.dirty = true;
    app.history = History::default();
    app.history.checkpoint(&app.project);
    app.toast = Default::default();
    (app, ctx)
}

fn assert_valid_but_too_large(candidate: &Project) {
    assert!(candidate.validate().is_ok());
    assert!(persistence::encode_normal_copy(candidate).is_err());
}

fn error_message(app: &NodesApp) -> &str {
    let (message, is_error) = app
        .toast
        .active()
        .map(|toast| (&toast.message, &toast.error))
        .expect("preflight notification");
    assert!(*is_error, "preflight reported as success: {message}");
    message
}

#[test]
fn paste_rejected_over_limit_preserves_document_selection_dirty_history_clipboard_and_source() {
    let (project, selected) = near_limit_project();
    let (mut app, ctx) = app_for(project);
    app.canvas.selected = selected.clone();
    let _ = ctx.run(egui::RawInput::default(), |ctx| app.copy_selected(ctx));
    assert_eq!(app.clipboard.len(), selected.len());

    let before = app.project.clone();
    let clipboard_len = app.clipboard.len();
    let marker = app.clipboard_marker.clone();
    let source_path = app.file_path.clone();
    let source_bytes = app.file_source_bytes.clone();
    let dirty = app.dirty;
    let undo = app.history.can_undo();
    let redo = app.history.can_redo();

    let mut candidate = app.project.clone();
    app.clipboard.paste(&mut candidate.graph, [0., 0.]).unwrap();
    assert_valid_but_too_large(&candidate);

    app.paste_selected();

    assert_eq!(app.project, before);
    assert_eq!(app.canvas.selected, selected);
    assert_eq!(app.dirty, dirty);
    assert_eq!(app.history.can_undo(), undo);
    assert_eq!(app.history.can_redo(), redo);
    assert_eq!(app.clipboard.len(), clipboard_len);
    assert_eq!(app.clipboard_marker, marker);
    assert_eq!(app.file_path, source_path);
    assert_eq!(app.file_source_bytes, source_bytes);
    let message = error_message(&app);
    assert!(message.contains("8 MB"), "{message}");
    assert!(message.contains("追加できません"), "{message}");
}

#[test]
fn duplicate_rejected_over_limit_preserves_document_selection_dirty_history_clipboard_and_source() {
    let (project, selected) = near_limit_project();
    let (mut app, _ctx) = app_for(project);
    app.canvas.selected = selected.clone();
    app.clipboard = GraphClipboard::capture(&app.project.graph, &selected).unwrap();
    let clipboard_len = app.clipboard.len();
    let marker = app.clipboard_marker.clone();

    let before = app.project.clone();
    let source_path = app.file_path.clone();
    let source_bytes = app.file_source_bytes.clone();
    let dirty = app.dirty;
    let undo = app.history.can_undo();
    let redo = app.history.can_redo();

    let mut candidate = app.project.clone();
    duplicate_selection(&mut candidate.graph, &selected, [35., 40.]).unwrap();
    assert_valid_but_too_large(&candidate);

    app.duplicate_selected();

    assert_eq!(app.project, before);
    assert_eq!(app.canvas.selected, selected);
    assert_eq!(app.dirty, dirty);
    assert_eq!(app.history.can_undo(), undo);
    assert_eq!(app.history.can_redo(), redo);
    assert_eq!(app.clipboard.len(), clipboard_len);
    assert_eq!(app.clipboard_marker, marker);
    assert_eq!(app.file_path, source_path);
    assert_eq!(app.file_source_bytes, source_bytes);
    let message = error_message(&app);
    assert!(message.contains("8 MB"), "{message}");
    assert!(message.contains("追加できません"), "{message}");
}

#[test]
fn paste_below_limit_still_succeeds_and_selects_the_new_nodes() {
    let (project, selected) = small_project();
    let (mut app, ctx) = app_for(project);
    app.canvas.selected = selected.clone();
    let _ = ctx.run(egui::RawInput::default(), |ctx| app.copy_selected(ctx));
    let source_path = app.file_path.clone();
    let source_bytes = app.file_source_bytes.clone();
    let clipboard_len = app.clipboard.len();

    app.paste_selected();

    assert_eq!(app.project.graph.nodes.len(), 4);
    assert_eq!(app.canvas.selected.len(), 2);
    assert!(persistence::encode_normal_copy(&app.project).is_ok());
    assert_eq!(app.clipboard.len(), clipboard_len);
    assert_eq!(app.file_path, source_path);
    assert_eq!(app.file_source_bytes, source_bytes);
    let (message, is_error) = app
        .toast
        .active()
        .map(|toast| (&toast.message, &toast.error))
        .expect("paste success notification");
    assert!(!*is_error, "successful paste reported as error: {message}");
    assert!(message.contains("貼り付けました"), "{message}");
}

#[test]
fn duplicate_below_limit_still_succeeds_and_selects_the_new_nodes() {
    let (project, selected) = small_project();
    let (mut app, _ctx) = app_for(project);
    app.canvas.selected = selected.clone();
    app.clipboard = GraphClipboard::capture(&app.project.graph, &selected).unwrap();
    let clipboard_len = app.clipboard.len();
    let source_path = app.file_path.clone();
    let source_bytes = app.file_source_bytes.clone();

    app.duplicate_selected();

    assert_eq!(app.project.graph.nodes.len(), 4);
    assert_eq!(app.canvas.selected.len(), 2);
    assert!(persistence::encode_normal_copy(&app.project).is_ok());
    assert_eq!(app.clipboard.len(), clipboard_len);
    assert_eq!(app.file_path, source_path);
    assert_eq!(app.file_source_bytes, source_bytes);
}
