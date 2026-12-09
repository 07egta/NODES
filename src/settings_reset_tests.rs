use super::*;

const CHILD_ROOT: &str = "NODES_SETTINGS_RESET_TEST_ROOT";

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn find_text(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
    fn find(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == label => {
                Some(t.pos + t.galley.size() * 0.5)
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, label)),
            _ => None,
        }
    }
    output
        .shapes
        .iter()
        .find_map(|shape| find(&shape.shape, label))
        .expect("confirmation button must be visible")
}

fn frame(app: &mut NodesApp, ctx: &egui::Context, events: Vec<egui::Event>) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400., 800.),
            )),
            events,
            ..Default::default()
        },
        |ctx| app.settings_reset_dialog(ctx),
    )
}

fn choose(app: &mut NodesApp, ctx: &egui::Context, label: &str) {
    app.settings_reset_open = true;
    frame(app, ctx, vec![]);
    let output = frame(app, ctx, vec![]);
    let pos = find_text(&output, label);
    frame(app, ctx, vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        frame(
            app,
            ctx,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
    assert!(!app.settings_reset_open);
}

#[test]
fn settings_reset_fixture() {
    // Run in a child so the real settings path and the global navigation/hover
    // state cannot change other tests or the developer's profile.
    if let Some(root) = std::env::var_os(CHILD_ROOT) {
        exercise(PathBuf::from(root));
        return;
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = Scratch(std::env::temp_dir().join(format!(
        "nodes-settings-reset-{}-{stamp}",
        std::process::id()
    )));
    std::fs::create_dir(&root.0).unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "app::settings_reset_tests::settings_reset_fixture",
            "--nocapture",
        ])
        .env(CHILD_ROOT, &root.0)
        .env("LOCALAPPDATA", &root.0)
        .env("XDG_DATA_HOME", &root.0)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(120) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("isolated fixture timed out");
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "isolated fixture failed: {stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn exercise(root: PathBuf) {
    let path = ui_polish::settings_path().unwrap();
    assert!(path.starts_with(&root));
    let parent = path.parent().unwrap();
    std::fs::create_dir_all(parent).unwrap();
    let project_path = root.join("作品.morph");
    persistence::save(&project_path, &Project::new("設定確認", Graph::default())).unwrap();
    let original = std::fs::read(&project_path).unwrap();
    let recovery = parent.join("recovery.morph");
    let favorites = parent.join("favorites.json");
    let auth = parent.join("fixture-credential.txt");
    for (file, bytes) in [
        (&recovery, b"recovery fixture".as_slice()),
        (&favorites, b"[]".as_slice()),
        (&auth, b"synthetic auth fixture".as_slice()),
    ] {
        std::fs::write(file, bytes).unwrap();
    }
    let preserved = [
        "unknown_key=keep=a",
        "external_auth_token=synthetic-fixture-only",
        "recent=box",
        "favorites=box",
        "tutorial=done",
        "adaptive_nodes=off;",
        "node_usage={}",
    ];
    let mut initial = String::from(
        "theme=dark\nnavigation_preset=mouse\nhover_labels=off\nui_scale=1.25\ngrid=off\nwire_focus=off\nworkspace_mode=professional\n",
    );
    for mode in WorkspaceMode::ALL {
        initial.push_str(&format!("workspace_{}=0,0,0\n", mode.key()));
    }
    for line in preserved {
        initial.push_str(line);
        initial.push('\n');
    }
    std::fs::write(&path, &initial).unwrap();

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(&cc, Some(project_path.clone()), None);
    assert_eq!(app.theme_mode, theme::Mode::Dark);
    assert_eq!(app.workspace_mode, WorkspaceMode::Expert);
    assert_eq!(app.ui_scale, 1.25);
    assert!(app.canvas.hide_grid);
    assert_eq!(app.canvas.wire_focus, crate::canvas::WireFocus::Off);
    assert_eq!(ui_polish::nav_preset(), ui_polish::NavPreset::Mouse);
    assert!(!ui_polish::hover_labels_enabled());
    assert!(!app.shelf.recommendations_enabled());
    let selected = app.project.graph.add(NodeKind::Number, [1., 2.]).unwrap();
    app.canvas.select_only(selected);
    app.dirty = true;
    app.last_autosave = Instant::now();
    let graph = app.project.graph.clone();
    let revision = app.revision;

    // Merely opening and cancelling the dialog must not change disk or state.
    choose(&mut app, &ctx, "キャンセル");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), initial);
    assert_eq!(app.theme_mode, theme::Mode::Dark);
    app.settings_reset_open = true;
    frame(&mut app, &ctx, vec![]);
    frame(&mut app, &ctx, vec![]);
    frame(
        &mut app,
        &ctx,
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: Some(egui::Key::Escape),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(!app.settings_reset_open);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), initial);
    frame(
        &mut app,
        &ctx,
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: Some(egui::Key::Escape),
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );

    // Refuse to destroy an unreadable settings file or change live preferences.
    std::fs::write(&path, [0xff, 0xfe]).unwrap();
    choose(&mut app, &ctx, "既定値に戻す");
    assert_eq!(std::fs::read(&path).unwrap(), [0xff, 0xfe]);
    assert_eq!(app.theme_mode, theme::Mode::Dark);
    assert_eq!(app.ui_scale, 1.25);
    assert!(app.toast.as_ref().is_some_and(|(_, error, _)| *error));
    std::fs::write(&path, &initial).unwrap();

    choose(&mut app, &ctx, "既定値に戻す");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.theme_mode, theme::Mode::Melt);
    assert_eq!(theme::mode(), theme::Mode::Melt);
    assert_eq!(app.ui_scale, 1.);
    assert_eq!(ctx.zoom_factor(), 1.);
    assert_eq!(ui_polish::nav_preset(), ui_polish::NavPreset::Standard);
    assert!(ui_polish::hover_labels_enabled());
    assert!(!app.canvas.hide_grid);
    assert_eq!(app.canvas.wire_focus, crate::canvas::WireFocus::Faint);
    assert_eq!(app.workspace_mode, WorkspaceMode::Easy);
    assert_eq!(
        (app.show_library, app.show_workspace, app.show_inspector),
        (false, true, true)
    );
    assert!(!app.shelf.recommendations_enabled());
    assert!(app.dirty);
    assert_eq!(app.project.graph, graph);
    assert_eq!(app.canvas.selected, BTreeSet::from([selected]));
    assert_eq!(app.file_path.as_ref(), Some(&project_path));
    assert_eq!(app.revision, revision);
    let after = std::fs::read_to_string(&path).unwrap();
    for line in preserved {
        assert!(after.lines().any(|actual| actual == line));
    }
    let snapshot = ui_polish::SettingsSnapshot::load();
    let defaults = ui_polish::SettingsSnapshot::default();
    for mode in WorkspaceMode::ALL {
        assert_eq!(
            NodesApp::workspace_layout_from(&snapshot, mode),
            NodesApp::workspace_layout_from(&defaults, mode)
        );
    }
    app.persist_workspace();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), after);
    // Second confirmation is idempotent and unrelated profile files remain intact.
    choose(&mut app, &ctx, "既定値に戻す");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), after);
    assert_eq!(std::fs::read(&project_path).unwrap(), original);
    assert_eq!(std::fs::read(&recovery).unwrap(), b"recovery fixture");
    assert_eq!(std::fs::read(&favorites).unwrap(), b"[]");
    assert_eq!(std::fs::read(&auth).unwrap(), b"synthetic auth fixture");
    drop(app);

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let reopened = NodesApp::new(&cc, Some(project_path), None);
    assert_eq!(reopened.theme_mode, theme::Mode::Melt);
    assert_eq!(reopened.workspace_mode, WorkspaceMode::Easy);
    assert_eq!(reopened.ui_scale, 1.);
    assert!(!reopened.canvas.hide_grid);
    assert_eq!(reopened.canvas.wire_focus, crate::canvas::WireFocus::Faint);
    assert_eq!(ui_polish::nav_preset(), ui_polish::NavPreset::Standard);
    assert!(ui_polish::hover_labels_enabled());
    assert!(!reopened.shelf.recommendations_enabled());
}
