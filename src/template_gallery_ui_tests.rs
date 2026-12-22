//! Native egui event replay of the examples gallery.
use super::*;

struct Gallery {
    ctx: egui::Context,
    app: NodesApp,
}

impl Gallery {
    fn new() -> Self {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new_with_recovery_path(
            &cc,
            None,
            Some(PathBuf::from("unused-template-gallery.png")),
            None,
        );
        theme::configure(&ctx, theme::Mode::Melt);
        let original = Project::new("元の作品", Graph::default());
        app.project = original.clone();
        app.saved_document = Some(original);
        app.template_open = true;
        Self { ctx, app }
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        self.ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(520., 340.),
                )),
                focused: true,
                events,
                ..Default::default()
            },
            |ctx| {
                self.app.keyboard_bindings.observe_frame(ctx);
                self.app.template_dialog(ctx);
            },
        )
    }
}

fn key(key: egui::Key, pressed: bool) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        modifiers: egui::Modifiers::NONE,
        pressed,
        repeat: false,
    }
}

fn painted_center(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
    fn find(clip: egui::Rect, s: &egui::Shape, label: &str) -> Option<egui::Pos2> {
        match s {
            egui::Shape::Text(s) if s.galley.text() == label => {
                let center = s.pos + s.galley.size() * 0.5;
                clip.contains(center).then_some(center)
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(clip, s, label)),
            _ => None,
        }
    }
    output
        .shapes
        .iter()
        .find_map(|s| find(s.clip_rect, &s.shape, label))
}

#[test]
fn focus_reveals_second_card_and_space_respects_dirty_replace_confirmation() {
    let mut fixture = Gallery::new();
    fixture.app.project.name = "未保存の変更".into();
    let original = fixture.app.project.clone();
    let second = templates::TEMPLATES[1].name;
    assert!(painted_center(&fixture.frame(vec![]), second).is_none());
    let mut revealed = false;
    for _ in 0..templates::TEMPLATES.len() + 2 {
        fixture.frame(vec![key(egui::Key::Tab, true)]);
        fixture.frame(vec![key(egui::Key::Tab, false)]);
        if painted_center(&fixture.frame(vec![]), second).is_some() {
            revealed = true;
            break;
        }
    }
    assert!(revealed, "Tab should scroll the second card into view");
    fixture.frame(vec![key(egui::Key::Space, true)]);

    assert!(!fixture.app.template_open);
    assert!(matches!(
        fixture.app.confirm_action.as_ref(),
        Some(PendingAction::Template(1))
    ));
    assert_eq!(fixture.app.project, original);
}

#[test]
fn visible_gallery_button_remains_clickable() {
    let mut fixture = Gallery::new();
    fixture.frame(vec![]);
    let output = fixture.frame(vec![]);
    let position = painted_center(&output, "開く →").expect("first card action in the viewport");
    fixture.frame(vec![egui::Event::PointerMoved(position)]);
    for pressed in [true, false] {
        fixture.frame(vec![egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
            pressed,
        }]);
    }
    assert!(!fixture.app.template_open);
    assert_eq!(fixture.app.project.graph, templates::create(0).graph);
}

#[test]
fn fresh_escape_dismisses_gallery_but_not_ime_and_modal_keys() {
    for modal in [false, true] {
        let mut fixture = Gallery::new();
        let original = fixture.app.project.clone();
        fixture.frame(vec![]);
        if modal {
            fixture.app.confirm_action = Some(PendingAction::New);
        } else {
            fixture.frame(vec![egui::Event::Ime(egui::ImeEvent::Preedit(
                "変換中".into(),
            ))]);
        }
        fixture.frame(vec![key(egui::Key::Escape, true)]);
        assert!(fixture.app.template_open);
        if modal {
            assert!(fixture.app.confirm_action.take().is_some());
        } else {
            fixture.frame(vec![egui::Event::Ime(egui::ImeEvent::Disabled)]);
        }
        fixture.frame(vec![key(egui::Key::Escape, true)]);
        assert!(
            fixture.app.template_open,
            "a repeat cannot close the gallery"
        );
        fixture.frame(vec![key(egui::Key::Escape, false)]);
        fixture.frame(vec![key(egui::Key::Escape, true)]);
        assert!(!fixture.app.template_open);
        assert!(fixture.app.confirm_action.is_none());
        assert_eq!(fixture.app.project, original);
    }
}
