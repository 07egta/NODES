//! Native egui event replay for Issue #626. No physical display is required.
use super::*;

fn palette_frame(ctx: &egui::Context, app: &mut NodesApp, events: Vec<egui::Event>) {
    let modifiers = events
        .iter()
        .find_map(|event| match event {
            egui::Event::Key { modifiers, .. } => Some(*modifiers),
            _ => None,
        })
        .unwrap_or_default();
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1440.0, 900.0),
            )),
            events,
            modifiers,
            ..Default::default()
        },
        |ctx| app.palette(ctx),
    );
}

fn press(key: egui::Key) -> egui::Event {
    press_with(key, egui::Modifiers::NONE)
}

fn release(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        modifiers: egui::Modifiers::NONE,
        pressed: false,
        repeat: false,
    }
}

fn press_with(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        modifiers,
        pressed: true,
        repeat: false,
    }
}

#[test]
fn dropped_number_wire_can_choose_second_port_then_undo_in_one_step() {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(
        &cc,
        None,
        Some(std::path::PathBuf::from("unused-wire-palette.png")),
    );
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [20.0, 40.0]).unwrap();
    app.project = Project::new("wire palette", graph);
    app.history = History::default();
    app.edits = EditTracker::new(&app.project);
    let original = app.project.clone();

    app.open_palette([350.0, 160.0], Some(source));
    app.palette_query = "足し算".into();
    palette_frame(&ctx, &mut app, vec![]);
    palette_frame(&ctx, &mut app, vec![press(egui::Key::ArrowRight)]);
    assert_eq!(
        app.palette_wire_port, 0,
        "search arrows must not switch ports"
    );
    palette_frame(
        &ctx,
        &mut app,
        vec![press_with(egui::Key::ArrowRight, egui::Modifiers::ALT)],
    );
    assert_eq!(
        app.palette_wire_port, 1,
        "Alt + right arrow should choose the next input"
    );
    palette_frame(&ctx, &mut app, vec![press(egui::Key::Enter)]);
    assert!(!app.palette_open);
    assert_eq!(app.project.graph.nodes.len(), 2);
    let added = app
        .project
        .graph
        .nodes
        .iter()
        .find(|node| node.id != source)
        .unwrap();
    assert_eq!(added.kind, NodeKind::Add);
    assert_eq!(added.position, [350.0, 160.0]);
    assert_eq!(added.inputs.get("b"), Some(&source));
    assert_eq!(added.inputs.get("a"), None);

    let (edited, recalculate) = app
        .edits
        .finish(&app.project, false, false, &mut app.history);
    assert!(edited && recalculate);
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project.graph, original.graph);
    assert!(!app.history.can_undo());
}

#[test]
fn wire_palette_escape_cancels_without_touching_graph() {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(
        &cc,
        None,
        Some(std::path::PathBuf::from("unused-wire-escape.png")),
    );
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0.0, 0.0]).unwrap();
    app.project = Project::new("wire escape", graph);
    app.history = History::default();
    app.edits = EditTracker::new(&app.project);
    let before = app.project.graph.clone();
    for events in [
        vec![press(egui::Key::Escape)],
        vec![press(egui::Key::Enter), press(egui::Key::Escape)],
    ] {
        app.open_palette([200.0, 100.0], Some(source));
        app.palette_query = "足し算".into();
        palette_frame(&ctx, &mut app, vec![]);
        app.palette_wire_port = 1;
        palette_frame(&ctx, &mut app, events);
        assert!(!app.palette_open);
        assert!(app.wire_source.is_none());
        assert_eq!(app.palette_wire_port, 0);
        assert_eq!(app.project.graph, before);
        // Release the keys: egui reports a press of a still-held key as a
        // repeat, and the IME search guard ignores repeated Enter/Escape.
        palette_frame(
            &ctx,
            &mut app,
            vec![release(egui::Key::Enter), release(egui::Key::Escape)],
        );
    }
    let (edited, _) = app
        .edits
        .finish(&app.project, false, false, &mut app.history);
    assert!(!edited);
    assert!(!app.history.can_undo());
}

#[test]
fn palette_tab_honors_focused_wire_result_and_close_buttons() {
    use egui::Key::{Enter, Tab};

    // One match: Tab to its label and then ×. With many results, the
    // scroll area itself is an extra Tab stop before the result labels.
    for (query, tabs, wire, choose) in [
        ("足し算", 2, true, false),
        ("円", 3, true, true),
        ("> キー", 2, false, false),
    ] {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, None, Some(PathBuf::from("unused-tab-palette.png")));
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        app.project = Project::new("palette focus", graph);
        app.recent = Recent::default();
        let before = app.project.graph.clone();
        app.open_palette([200., 100.], wire.then_some(source));
        app.palette_query = query.into();
        for _ in 0..3 {
            palette_frame(&ctx, &mut app, vec![]);
        }
        for _ in 0..tabs {
            palette_frame(&ctx, &mut app, vec![press(Tab), release(Tab)]);
            palette_frame(&ctx, &mut app, vec![]);
        }
        palette_frame(&ctx, &mut app, vec![press(Enter), release(Enter)]);
        assert!(!app.palette_open && app.wire_source.is_none(), "{query}");
        assert!(
            !app.shortcuts_open,
            "closing > キー must not run the command"
        );
        if choose {
            assert_eq!(app.project.graph.nodes.len(), 2);
            let node = app
                .project
                .graph
                .nodes
                .iter()
                .find(|n| n.id != source)
                .unwrap();
            assert_eq!(node.kind, NodeKind::Cylinder, "focused 円柱, not 円");
            assert!(node.inputs.values().any(|id| *id == source));
        } else {
            assert_eq!(
                app.project.graph, before,
                "closing {query} must not connect"
            );
        }
    }
}
