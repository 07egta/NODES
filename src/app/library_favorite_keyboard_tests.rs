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

#[test]
fn hovering_each_library_star_shows_its_label_without_editing_anything() {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(
        &cc,
        None,
        Some(PathBuf::from("unused-library-favorite-hover.png")),
    );
    let before = app.project.clone();
    let number = NodeKind::Number;
    let circle = NodeKind::Circle;
    app.search.clear();
    app.library_filter = 2;
    app.library_purpose = None;
    app.recent = Recent::default();
    app.recent.push(circle);
    app.recent.push(number);
    for favorite in app.shelf.favorites().to_vec() {
        app.shelf.toggle(favorite);
    }
    app.shelf.toggle(circle);
    let add = format!("「{}」をお気に入りに追加", number.spec().label);
    let remove = format!("「{}」をお気に入りから外す", circle.spec().label);
    let mut time = 0.0;
    let mut draw = |app: &mut NodesApp, dt: f64, events| {
        time += dt;
        ctx.run(
            egui::RawInput {
                focused: true,
                time: Some(time),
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
    let target_info = |kind| {
        ctx.data(|d| {
            d.get_temp::<(egui::Id, egui::Rect, egui::Rect)>(egui::Id::new((
                "library-favorite-test-response",
                std::mem::discriminant(&kind),
            )))
        })
        .expect("actual favorite widget not rendered")
    };
    let _ = draw(&mut app, 0., vec![]);
    let base = draw(&mut app, 0.02, vec![]);
    let (number_id, rect, clip) = target_info(number);
    let glyph = painted(&base, "☆").expect("Number star is visible");
    assert!(clip.contains(glyph) && clip.contains(rect.center()));
    assert!(painted(&base, &add).is_none() && painted(&base, &remove).is_none());
    let _ = draw(
        &mut app,
        0.02,
        vec![egui::Event::PointerMoved(rect.center())],
    );
    let _ = draw(&mut app, 1., vec![]);
    let add_hover = draw(&mut app, 0.05, vec![]);
    assert!(ctx.read_response(number_id).is_some_and(|r| r.hovered()));
    assert!(!ctx.memory(|m| m.has_focus(number_id)));
    assert!(painted(&add_hover, &add).is_some());
    assert!(painted(&add_hover, &remove).is_none());

    let (_, circle_rect, circle_clip) = target_info(circle);
    assert!(circle_clip.contains(circle_rect.center()));
    let _ = draw(
        &mut app,
        0.02,
        vec![egui::Event::PointerMoved(circle_rect.center())],
    );
    let _ = draw(&mut app, 1., vec![]);
    let remove_hover = draw(&mut app, 0.05, vec![]);
    let (circle_id, _, _) = target_info(circle);
    assert!(ctx.read_response(circle_id).is_some_and(|r| r.hovered()));
    assert!(!ctx.memory(|m| m.has_focus(circle_id)));
    assert!(painted(&remove_hover, &remove).is_some());
    assert!(painted(&remove_hover, &add).is_none());

    let _ = draw(&mut app, 0.02, vec![egui::Event::PointerGone]);
    let _ = draw(&mut app, 1., vec![]);
    let left = draw(&mut app, 0.05, vec![]);
    assert!(painted(&left, &add).is_none() && painted(&left, &remove).is_none());
    assert_eq!(app.shelf.favorites(), &[circle]);
    assert_eq!(app.recent.kinds(), &[number, circle]);
    assert_eq!(app.project, before);
}

#[test]
fn clipped_recent_favorite_requires_reveal_then_fresh_space() {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(
        &cc,
        None,
        Some(PathBuf::from("unused-library-favorite.png")),
    );
    // Real saved Parts share the Recent list's scroll area. Recent itself is
    // capped at eight rows, which can leave the first row visible at max scroll.
    for i in 0..12 {
        let seed = app.project.graph.add(NodeKind::Number, [0., 0.]).unwrap();
        nodes::cluster::group_nodes(&mut app.project.graph, &[seed], &format!("Part {i}")).unwrap();
    }
    assert_eq!(app.project.graph.clusters.len(), 12);
    let before_project = app.project.clone();
    let number = NodeKind::Number;
    let circle = NodeKind::Circle;
    app.search.clear();
    app.library_filter = 2;
    app.library_purpose = None;
    app.recent = Recent::default();
    for &kind in NodeKind::all()
        .iter()
        .filter(|kind| **kind != number && **kind != circle)
        .take(6)
    {
        app.recent.push(kind);
    }
    app.recent.push(circle);
    app.recent.push(number);
    let before_recent = app.recent.kinds().to_vec();
    assert_eq!(before_recent.len(), 8);
    assert_eq!(before_recent[..2], [number, circle]);
    for favorite in app.shelf.favorites().to_vec() {
        app.shelf.toggle(favorite);
    }
    app.shelf.toggle(circle);
    let time = std::cell::Cell::new(0.);
    let draw = |app: &mut NodesApp, events| {
        time.set(time.get() + 1. / 60.);
        ctx.run(
            egui::RawInput {
                focused: true,
                time: Some(time.get()),
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800., 460.),
                )),
                events,
                ..Default::default()
            },
            |ctx| app.library(ctx),
        )
    };
    let key = |key, pressed| egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let widget = |kind| {
        ctx.data(|d| {
            d.get_temp::<(egui::Id, egui::Rect, egui::Rect)>(egui::Id::new((
                "library-favorite-test-response",
                std::mem::discriminant(&kind),
            )))
        })
        .expect("unqualified: Recent favorite was not rendered")
    };
    let _ = draw(&mut app, vec![]);
    let _ = draw(&mut app, vec![]);
    let (id, top, clip) = widget(number);
    assert!(
        clip.contains(top.center()),
        "unqualified: Number starts clipped"
    );
    for _ in 0..28 {
        if ctx.memory(|memory| memory.has_focus(id)) {
            break;
        }
        let _ = draw(&mut app, vec![key(egui::Key::Tab, true)]);
        let _ = draw(&mut app, vec![key(egui::Key::Tab, false)]);
    }
    assert!(
        ctx.memory(|memory| memory.has_focus(id)),
        "unqualified: Tab did not focus Number"
    );
    let scroll = || {
        ctx.data(|d| {
            d.get_temp::<(egui::Rect, egui::Vec2, egui::Vec2)>(egui::Id::new(
                "library-favorite-test-scroll",
            ))
        })
        .expect("unqualified: missing real scroll geometry")
    };
    let (_, before_target, _) = widget(number);
    let (viewport, content, before) = scroll();
    assert!(
        viewport.is_positive() && content.y > viewport.height(),
        "unqualified: content does not overflow"
    );
    let layer = ctx
        .read_response(id)
        .expect("favorite response layer")
        .layer_id;
    let mut anchor = viewport.center();
    let mut admitted = false;
    for x in [0.83, 0.68, 0.93, 0.48] {
        for y in [0.90, 0.83, 0.72, 0.52] {
            anchor = viewport.min + egui::vec2(viewport.width() * x, viewport.height() * y);
            let _ = draw(&mut app, vec![egui::Event::PointerMoved(anchor)]);
            let hit_layer = ctx.layer_id_at(anchor);
            eprintln!("favorite-anchor {anchor:?} hit={hit_layer:?} requested={layer:?}");
            if hit_layer == Some(layer) && ctx.rect_contains_pointer(layer, viewport) {
                admitted = true;
                break;
            }
        }
        if admitted {
            break;
        }
    }
    assert!(
        admitted,
        "unqualified: no measured scroll anchor on the library layer"
    );
    let received = || {
        ctx.data(|data| {
            data.get_temp::<(Option<egui::Pos2>, egui::Vec2, egui::Vec2)>(egui::Id::new(
                "library-favorite-test-scroll-input-before",
            ))
        })
        .expect("recorded input at real scroll")
    };
    for turn in 0..30 {
        let (_, target, clip) = widget(number);
        let (_, _, offset) = scroll();
        eprintln!(
            "favorite-scroll step={turn} target={target:?} clip={clip:?} offset={offset:?} layer={:?}",
            ctx.layer_id_at(anchor)
        );
        if offset.y > before.y && !clip.is_positive() {
            break;
        }
        assert_eq!(
            ctx.layer_id_at(anchor),
            Some(layer),
            "unqualified: pointer entered an overlay"
        );
        let _ = draw(
            &mut app,
            vec![
                egui::Event::PointerMoved(anchor),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0., -7.),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let (pointer, raw, smooth_before) = received();
        let smooth_after = ctx.input(|input| input.smooth_scroll_delta);
        eprintln!(
            "favorite-wheel pointer={pointer:?} raw={raw:?} before={smooth_before:?} after={smooth_after:?}"
        );
        assert!(
            raw.y < 0. && pointer == Some(anchor),
            "unqualified: physical wheel/pointer unavailable at list"
        );
        let _ = draw(&mut app, vec![]);
    }
    assert!(
        scroll().2.y > before.y,
        "unqualified: true wheel offset did not advance; before={before:?}, after={:?}",
        scroll()
    );
    let _ = draw(&mut app, vec![egui::Event::PointerGone]);
    let (same_id, scrolled, offscreen) = widget(number);
    assert!(
        same_id == id
            && scrolled.center().y < before_target.center().y
            && !offscreen.is_positive()
            && ctx.memory(|memory| memory.has_focus(id)),
        "unqualified: wheel did not leave exact Number star clipped and focused: {top:?} -> {scrolled:?}, clip {offscreen:?}"
    );
    assert_eq!(app.shelf.favorites(), &[circle]);
    let _ = draw(&mut app, vec![key(egui::Key::Space, true)]);
    assert_eq!(
        app.shelf.favorites(),
        &[circle],
        "Space toggled a Recent favorite that was fully clipped and still Tab-focused"
    );
    let _ = draw(&mut app, vec![]);
    let (reveal_id, revealed, visible) = widget(number);
    assert!(
        reveal_id == id
            && visible.contains(revealed.center())
            && ctx.memory(|memory| memory.has_focus(id)),
        "first Space should reveal the exact focused favorite"
    );
    let _ = draw(&mut app, vec![key(egui::Key::Space, true)]);
    assert_eq!(
        app.shelf.favorites(),
        &[circle],
        "held Space toggled a revealed favorite"
    );
    let _ = draw(&mut app, vec![key(egui::Key::Space, false)]);
    let _ = draw(&mut app, vec![key(egui::Key::Space, true)]);
    let _ = draw(&mut app, vec![key(egui::Key::Space, false)]);
    assert_eq!(app.shelf.favorites(), &[circle, number]);
    assert!(ctx.memory(|memory| memory.has_focus(id)));
    let (_, row, visible) = widget(number);
    let p = row.center();
    assert!(visible.contains(p));
    let pointer = |pressed| egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let _ = draw(&mut app, vec![egui::Event::PointerMoved(p), pointer(true)]);
    let _ = draw(&mut app, vec![pointer(false)]);
    assert_eq!(
        app.shelf.favorites(),
        &[circle],
        "a real primary click on the visible star still toggles it"
    );
    assert_eq!(app.recent.kinds(), before_recent);
    assert_eq!(app.project, before_project);
}
