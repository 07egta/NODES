use super::*;

#[test]
fn held_activation_does_not_create_more_relative_points_or_move_the_anchor() {
    for activation in [egui::Key::Enter, egui::Key::Space] {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, None, Some(PathBuf::from("unused.png")));
        app.project = Project::new("relative point activation", Graph::default());
        app.edits = crate::app::EditTracker::new(&app.project);
        app.history = Default::default();
        app.work_plane.reference = Some([10., 0., 0.]);
        app.work_plane.input = "r1,0,0".into();

        let run = |app: &mut NodesApp, events| {
            ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(840., 620.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| app.work_plane.show(ui, None, None, None, true));
                    app.finish_work_plane_point(ctx, true);
                    app.edits
                        .finish(&app.project, false, false, &mut app.history);
                },
            )
        };
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = run(&mut app, vec![]);
        let id = ctx
            .data(|d| d.get_temp::<egui::Id>(egui::Id::new("test-work-plane-create-point")))
            .unwrap();
        for _ in 0..24 {
            if ctx.memory(|m| m.has_focus(id)) {
                break;
            }
            let _ = run(&mut app, vec![key(egui::Key::Tab, true)]);
            let _ = run(&mut app, vec![key(egui::Key::Tab, false)]);
        }
        assert!(
            ctx.memory(|m| m.has_focus(id)),
            "Tab did not reach the actual point button"
        );
        let selected_x = |app: &NodesApp| {
            let node = app.project.graph.nodes.last().unwrap();
            assert_eq!(node.kind, NodeKind::Point);
            node.params["x"]
        };
        let _ = run(&mut app, vec![key(activation, true)]);
        assert_eq!(app.project.graph.nodes.len(), 1);
        assert_eq!(selected_x(&app), 11.);
        assert_eq!(app.work_plane.reference, Some([11., 0., 0.]));
        assert!(ctx.memory(|m| m.has_focus(id)));
        let _ = run(&mut app, vec![key(activation, true)]);
        assert!(
            ctx.input(|i| i.events.iter().any(|e| matches!(e,
                egui::Event::Key {key,pressed:true,repeat:true,..} if *key==activation
            ))),
            "egui must observe a real key repeat"
        );
        assert_eq!(
            app.project.graph.nodes.len(),
            1,
            "held {activation:?} created an unintended relative point"
        );
        assert_eq!(app.work_plane.reference, Some([11., 0., 0.]));

        let _ = run(&mut app, vec![key(activation, false)]);
        let _ = run(&mut app, vec![key(activation, true)]);
        assert_eq!(app.project.graph.nodes.len(), 2);
        assert_eq!(selected_x(&app), 12.);
        assert_eq!(app.work_plane.reference, Some([12., 0., 0.]));
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project.graph.nodes.len(), 1);
        assert_eq!(selected_x(&app), 11.);
        assert!(app.history.undo(&mut app.project));
        assert!(app.project.graph.nodes.is_empty());
        assert!(
            !app.history.can_undo(),
            "held activation created a spurious history entry"
        );
    }
}
