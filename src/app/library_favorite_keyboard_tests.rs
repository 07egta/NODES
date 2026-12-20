use super::*;

fn find_text(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
    match shape {
        egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() / 2.),
        egui::Shape::Vec(rows) => rows.iter().find_map(|s| find_text(s, label)),
        _ => None,
    }
}

fn painted(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
    output
        .shapes
        .iter()
        .find_map(|shape| find_text(&shape.shape, label).filter(|p| shape.clip_rect.contains(*p)))
}

#[test]
fn tab_to_a_library_favorite_names_the_node_and_space_changes_only_it() {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(
        &cc,
        None,
        Some(PathBuf::from("unused-library-favorite.png")),
    );
    let before = app.project.clone();
    let kind = NodeKind::Number;
    let neighbor = NodeKind::Circle;
    app.search.clear();
    app.library_filter = 2;
    app.library_purpose = None;
    app.recent = Recent::default();
    app.recent.push(neighbor);
    app.recent.push(kind);
    for favorite in app.shelf.favorites().to_vec() {
        app.shelf.toggle(favorite);
    }
    app.shelf.toggle(neighbor);
    let expected_add = format!("「{}」をお気に入りに追加", kind.spec().label);
    let expected_remove = format!("「{}」をお気に入りから外す", kind.spec().label);
    let draw = |app: &mut NodesApp, events| {
        ctx.run(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800., 600.),
                )),
                events,
                ..Default::default()
            },
            |ctx| app.library(ctx),
        )
    };
    let tap = |app: &mut NodesApp, key| {
        let evt = |pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = draw(app, vec![evt(true)]);
        draw(app, vec![evt(false)])
    };
    let _ = draw(&mut app, vec![]);
    let ready = draw(&mut app, vec![]);
    let target = painted(&ready, "☆").expect("the Number favorite button is visible");
    let target_info = || {
        ctx.data(|d| {
            d.get_temp::<(egui::Id, egui::Rect, egui::Rect)>(egui::Id::new((
                "library-favorite-test-response",
                std::mem::discriminant(&kind),
            )))
        })
        .expect("actual favorite widget not rendered")
    };
    let (initial_id, rect, clipped) = target_info();
    assert!(
        rect.contains(target) && clipped.contains(target),
        "painted hollow star must belong to the Number control"
    );
    let exact_focus = || {
        let (id, rect, clipped) = target_info();
        id == initial_id && clipped.contains(rect.center()) && ctx.memory(|m| m.has_focus(id))
    };
    let mut visited = Vec::new();
    for _ in 0..28 {
        if exact_focus() {
            break;
        }
        let _ = tap(&mut app, egui::Key::Tab);
        visited.push(ctx.memory(|m| m.focused()));
    }
    assert!(
        exact_focus(),
        "Tab did not reach the observed Number star {initial_id:?}; focus visits {visited:?}"
    );
    let _ = draw(&mut app, vec![]);
    let focused = draw(&mut app, vec![]);
    assert!(
        painted(&focused, &expected_add).is_some(),
        "focused favorite lacks its contextual node label"
    );
    assert_eq!(app.shelf.favorites(), &[neighbor]);
    let _ = tap(&mut app, egui::Key::Space);
    let _ = draw(&mut app, vec![]);
    let toggled = draw(&mut app, vec![]);
    assert_eq!(app.shelf.favorites(), &[neighbor, kind]);
    assert!(
        exact_focus(),
        "changing to a solid star must retain focus on the same node"
    );
    assert!(painted(&toggled, &expected_remove).is_some());
    assert!(painted(&toggled, &expected_add).is_none());
    let _ = tap(&mut app, egui::Key::Space);
    let _ = draw(&mut app, vec![]);
    assert_eq!(app.shelf.favorites(), &[neighbor]);
    assert_eq!(app.project, before);
    assert_eq!(app.recent.kinds(), &[kind, neighbor]);
    let _ = tap(&mut app, egui::Key::Tab);
    let _ = draw(&mut app, vec![]);
    let away = draw(&mut app, vec![]);
    assert!(!exact_focus());
    assert!(painted(&away, &expected_add).is_none());
    assert!(painted(&away, &expected_remove).is_none());
}
