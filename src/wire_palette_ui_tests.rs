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
fn tab_to_clear_then_enter_does_not_add_a_node() {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(
        &cc,
        None,
        Some(std::path::PathBuf::from(
            "unused-palette-keyboard-clear.png",
        )),
    );
    app.project = Project::new("palette keyboard", Graph::default());
    app.open_palette([200.0, 100.0], None);
    app.palette_query = "足し算".into();
    palette_frame(&ctx, &mut app, vec![]);
    let query_focus = ctx.memory(|memory| memory.focused()).expect("query focus");
    palette_frame(&ctx, &mut app, vec![press(egui::Key::Tab)]);
    palette_frame(&ctx, &mut app, vec![release(egui::Key::Tab)]);
    assert_ne!(
        ctx.memory(|memory| memory.focused()),
        Some(query_focus),
        "Tab should move focus from the query to the clear button",
    );
    palette_frame(&ctx, &mut app, vec![press(egui::Key::Enter)]);
    assert!(app.palette_open, "clearing must keep the palette open");
    assert!(app.palette_query.is_empty(), "Enter should clear the query");
    assert!(app.project.graph.nodes.is_empty(), "no node was requested");
    palette_frame(&ctx, &mut app, vec![release(egui::Key::Enter)]);
    assert_eq!(ctx.memory(|memory| memory.focused()), Some(query_focus));

    palette_frame(&ctx, &mut app, vec![egui::Event::Text("足し算".into())]);
    palette_frame(&ctx, &mut app, vec![press(egui::Key::Enter)]);
    assert!(!app.palette_open, "Enter in the query should still add");
    let [added] = app.project.graph.nodes.as_slice() else {
        panic!("exactly one node should have been added");
    };
    assert_eq!(added.kind, NodeKind::Add);
}

#[test]
fn tab_and_left_in_one_frame_still_give_enter_to_clear() {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(
        &cc,
        None,
        Some(std::path::PathBuf::from("unused-palette-batch.png")),
    );
    app.project = Project::new("batched palette keyboard", Graph::default());
    app.open_palette([200.0, 100.0], None);
    app.palette_query = "足し算".into();
    palette_frame(&ctx, &mut app, vec![]);
    let before = ctx.memory(|memory| memory.focused()).expect("query focus");
    palette_frame(
        &ctx,
        &mut app,
        vec![press(egui::Key::Tab), press(egui::Key::ArrowLeft)],
    );
    palette_frame(
        &ctx,
        &mut app,
        vec![release(egui::Key::Tab), release(egui::Key::ArrowLeft)],
    );
    assert_ne!(ctx.memory(|memory| memory.focused()), Some(before));
    assert_eq!(app.palette_query, "足し算");
    palette_frame(&ctx, &mut app, vec![press(egui::Key::Enter)]);
    assert!(
        app.palette_open,
        "Enter must operate Clear, not add a result"
    );
    assert!(app.palette_query.is_empty());
    assert!(app.project.graph.nodes.is_empty());
}

#[test]
fn compact_japanese_results_stay_visible_for_tab_and_shift_tab_before_insert() {
    fn label_visible(output: &egui::FullOutput, label: &str) -> bool {
        fn shape_visible(clip: egui::Rect, shape: &egui::Shape, label: &str) -> bool {
            match shape {
                egui::Shape::Text(text) => {
                    text.galley.text() == label
                        && clip.contains(text.pos + text.galley.size() * 0.5)
                }
                egui::Shape::Vec(shapes) => shapes.iter().any(|s| shape_visible(clip, s, label)),
                _ => false,
            }
        }
        output
            .shapes
            .iter()
            .any(|shape| shape_visible(shape.clip_rect, &shape.shape, label))
    }
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(
        &cc,
        None,
        Some(std::path::PathBuf::from("unused-palette-tab-viewport.png")),
    );
    app.project = Project::new("キーボードで検索", Graph::default());
    app.open_palette([350., 160.], None);
    app.palette_query = "点".into();
    let expected =
        palette_type_filter::rank(ordered_kinds(), &app.palette_query, &app.recent, None);
    assert!(expected.len() > 12);
    let frame = |app: &mut NodesApp, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(520., 340.),
                )),
                events,
                ..Default::default()
            },
            |ctx| app.palette(ctx),
        )
    };
    let initial = frame(&mut app, vec![]);
    assert!(!label_visible(&initial, expected[8].spec().label));
    // The first two stops are outside the result rows; rank 0 is the third.
    for _ in 0..11 {
        frame(&mut app, vec![press(egui::Key::Tab)]);
        frame(&mut app, vec![release(egui::Key::Tab)]);
        frame(&mut app, vec![]);
    }
    let lower = frame(&mut app, vec![]);
    assert!(label_visible(&lower, expected[8].spec().label));
    assert_eq!(
        app.palette_cursor, 0,
        "Tab does not rewrite the arrow cursor"
    );
    for _ in 0..2 {
        frame(
            &mut app,
            vec![press_with(egui::Key::Tab, egui::Modifiers::SHIFT)],
        );
        frame(&mut app, vec![release(egui::Key::Tab)]);
        frame(&mut app, vec![]);
    }
    let higher = frame(&mut app, vec![]);
    assert!(label_visible(&higher, expected[6].spec().label));
    assert!(app.project.graph.nodes.is_empty());
    frame(&mut app, vec![press(egui::Key::Enter)]);
    let [node] = app.project.graph.nodes.as_slice() else {
        panic!("expected exactly one inserted candidate");
    };
    assert_eq!(node.kind, expected[6]);
}

#[test]
fn compact_prefixed_palette_reveals_help_before_space_dispatches() {
    fn label_visible(output: &egui::FullOutput, label: &str) -> bool {
        fn shape_visible(clip: egui::Rect, shape: &egui::Shape, label: &str) -> bool {
            match shape {
                egui::Shape::Text(text) => {
                    text.galley.text() == label
                        && clip.contains(text.pos + text.galley.size() * 0.5)
                }
                egui::Shape::Vec(shapes) => shapes.iter().any(|s| shape_visible(clip, s, label)),
                _ => false,
            }
        }
        output
            .shapes
            .iter()
            .any(|shape| shape_visible(shape.clip_rect, &shape.shape, label))
    }

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(
        &cc,
        None,
        Some(std::path::PathBuf::from(
            "unused-command-palette-tab-viewport.png",
        )),
    );
    app.project = Project::new("操作のキーボード検索", Graph::default());
    app.open_palette([350., 160.], None);
    app.palette_query = ">".into();
    let frame = |app: &mut NodesApp, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(520., 340.),
                )),
                events,
                ..Default::default()
            },
            |ctx| app.palette(ctx),
        )
    };

    let help = ui_polish::PaletteCommand::Help;
    let ranks = ui_polish::rank_commands(">").unwrap();
    let index = ranks.iter().position(|command| *command == help).unwrap();
    assert!(!label_visible(&frame(&mut app, vec![]), help.label()));
    for _ in 0..index + 3 {
        frame(&mut app, vec![press(egui::Key::Tab)]);
        frame(&mut app, vec![release(egui::Key::Tab)]);
        frame(&mut app, vec![]);
    }
    assert!(label_visible(&frame(&mut app, vec![]), help.label()));
    assert!(!app.help_window.open);
    frame(&mut app, vec![press(egui::Key::Space)]);
    assert!(!app.palette_open);
    assert!(app.help_window.open);
    assert!(app.project.graph.nodes.is_empty());
}
