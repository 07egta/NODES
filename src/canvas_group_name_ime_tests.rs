//! Actual group context-menu paint and input, not an OS IME transport test.
use super::*;

fn text_center(shape: &egui::Shape, text: &str) -> Option<Pos2> {
    match shape {
        egui::Shape::Text(label) if label.galley.text() == text => {
            Some(shape.visual_bounding_rect().center())
        }
        egui::Shape::Vec(children) => children.iter().find_map(|shape| text_center(shape, text)),
        _ => None,
    }
}

fn shows_text(output: &egui::FullOutput, text: &str) -> bool {
    output
        .shapes
        .iter()
        .any(|shape| text_center(&shape.shape, text).is_some_and(|p| shape.clip_rect.contains(p)))
}

fn group_popup_id(epoch: u64) -> egui::Id {
    egui::Id::new(("group_band", epoch, 0_usize)).with("popup")
}

struct Harness {
    canvas: GraphCanvas,
    project: Project,
    ctx: egui::Context,
    time: f64,
}
impl Harness {
    fn group(description: &str) -> Self {
        let mut graph = Graph::default();
        let node = graph.add(NodeKind::Number, [400., 350.]).unwrap();
        graph.groups.push(annotations::Group {
            name: "作品班".into(),
            color: GROUP_COLORS[0],
            nodes: vec![node],
            description: description.into(),
            collapsed: false,
        });
        let mut project = Project::new("グループ確認", graph);
        project.zoom = 1.;
        Self {
            canvas: GraphCanvas::default(),
            project,
            ctx: egui::Context::default(),
            time: 0.,
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        self.time += 0.04;
        self.ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1500., 980.))),
                focused: true,
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    self.canvas.show(ui, &mut self.project, None, false);
                });
            },
        )
    }

    fn find(&mut self, text: &str) -> Pos2 {
        self.frame(vec![]);
        self.frame(vec![])
            .shapes
            .iter()
            .find_map(|shape| {
                text_center(&shape.shape, text).filter(|p| shape.clip_rect.contains(*p))
            })
            .unwrap_or_else(|| panic!("missing visible group label: {text}"))
    }

    fn click(&mut self, pos: Pos2, button: egui::PointerButton) {
        // A new "open group menu" should not become an egui double-click.
        self.time += 0.55;
        self.frame(vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(vec![egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
    }

    fn open_group(&mut self, name: &str) -> egui::Id {
        let band = self.find(&format!("▾ {name}"));
        self.click(band, egui::PointerButton::Secondary);
        let id = group_popup_id(self.canvas.wire_menu_epoch);
        assert!(egui::Popup::is_id_open(&self.ctx, id));
        id
    }

    fn open_name(&mut self, name: &str) {
        let id = self.open_group(name);
        let input = self.find(name);
        self.click(input, egui::PointerButton::Primary);
        assert!(
            egui::Popup::is_id_open(&self.ctx, id),
            "the group menu must remain open after clicking its actual name field"
        );
        assert!(
            self.ctx.wants_keyboard_input(),
            "group name TextEdit not focused"
        );
        self.frame(vec![egui::Event::Key {
            key: egui::Key::End,
            physical_key: Some(egui::Key::End),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        self.frame(vec![egui::Event::Key {
            key: egui::Key::End,
            physical_key: Some(egui::Key::End),
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
}

#[test]
fn group_name_context_menu_publishes_only_committed_ime_text() {
    let mut h = Harness::group("元の説明");
    let original = serde_json::to_vec(&h.project.graph).unwrap();
    h.open_name("作品班");
    let composing = h.frame(vec![
        egui::Event::Ime(egui::ImeEvent::Enabled),
        egui::Event::Ime(egui::ImeEvent::Preedit("みかくてい".into())),
    ]);
    assert!(
        shows_text(&composing, "作品班みかくてい"),
        "actual painted editor must contain the tentative composition"
    );
    assert_eq!(
        serde_json::to_vec(&h.project.graph).unwrap(),
        original,
        "preedit changed committed graph"
    );
    let escape = |pressed| egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: Some(egui::Key::Escape),
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let old_popup = group_popup_id(h.canvas.wire_menu_epoch);
    assert!(egui::Popup::is_id_open(&h.ctx, old_popup));
    h.frame(vec![
        escape(true),
        egui::Event::Ime(egui::ImeEvent::Disabled),
    ]);
    assert!(egui::Popup::is_id_open(&h.ctx, old_popup));
    assert_eq!(serde_json::to_vec(&h.project.graph).unwrap(), original);
    h.frame(vec![escape(false)]);
    h.frame(vec![escape(true)]);
    assert!(!egui::Popup::is_id_open(&h.ctx, old_popup));
    assert_eq!(serde_json::to_vec(&h.project.graph).unwrap(), original);
    h.frame(vec![escape(false)]);

    h.open_name("作品班");
    h.frame(vec![
        egui::Event::Ime(egui::ImeEvent::Enabled),
        egui::Event::Ime(egui::ImeEvent::Preedit("取り消す候補".into())),
    ]);
    assert_eq!(serde_json::to_vec(&h.project.graph).unwrap(), original);
    // A new document may have the same group index, member IDs and name.
    // Its popup and backing TextEdit must not inherit the old composition.
    h.project = Project::new("同じ班名の別作品", h.project.graph.clone());
    h.project.zoom = 1.;
    assert!(egui::Popup::is_id_open(&h.ctx, old_popup));
    h.canvas.project_changed(&h.project.graph, &h.ctx);
    let new_popup = group_popup_id(h.canvas.wire_menu_epoch);
    assert_ne!(old_popup, new_popup);
    // A late nonempty commit would publish stale text if the old popup and
    // its focused editor were allowed to bind to the new group's name.
    let late = h.frame(vec![egui::Event::Ime(egui::ImeEvent::Commit(
        "前の作品の確定".into(),
    ))]);
    assert!(
        late.shapes
            .iter()
            .all(|shape| text_center(&shape.shape, "グループ名").is_none()),
        "replacement must not paint the old group menu during a late commit"
    );
    h.frame(vec![]);
    assert!(!egui::Popup::is_id_open(&h.ctx, old_popup));
    assert!(!egui::Popup::is_id_open(&h.ctx, new_popup));
    assert_eq!(serde_json::to_vec(&h.project.graph).unwrap(), original);

    h.open_name("作品班");
    assert!(egui::Popup::is_id_open(&h.ctx, new_popup));
    h.frame(vec![
        egui::Event::Ime(egui::ImeEvent::Enabled),
        egui::Event::Ime(egui::ImeEvent::Preedit("かくてい".into())),
    ]);
    assert_eq!(h.project.graph.groups[0].name, "作品班");
    h.frame(vec![egui::Event::Ime(egui::ImeEvent::Commit(
        "確定".into(),
    ))]);
    assert_eq!(h.project.graph.groups[0].name, "作品班確定");
    assert_eq!(h.project.graph.groups[0].description, "元の説明");
    h.frame(vec![]);
    assert_eq!(
        h.project.graph.groups[0].name, "作品班確定",
        "commit was applied twice"
    );
    h.click(egui::pos2(36., 820.), egui::PointerButton::Primary);
    assert!(!egui::Popup::is_id_open(&h.ctx, new_popup));
    assert_eq!(h.project.graph.groups[0].name, "作品班確定");
}

#[test]
fn group_description_only_publishes_committed_ime_and_plain_enter_inserts_newline() {
    fn key(key: egui::Key, pressed: bool, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers,
        }
    }

    const INITIAL: &str = "元の説明\n元の二行目";
    const EDITED: &str = "先頭\n二行目";
    let mut h = Harness::group(INITIAL);
    let popup = h.open_group("作品班");
    // The canvas annotation only paints its first line. Only the actual
    // multiline TextEdit paints this entire initial value.
    let input = h.find(INITIAL);
    h.click(input, egui::PointerButton::Primary);
    assert!(egui::Popup::is_id_open(&h.ctx, popup));
    assert!(h.ctx.wants_keyboard_input());

    h.frame(vec![
        key(egui::Key::A, true, egui::Modifiers::COMMAND),
        egui::Event::Text("先頭".into()),
    ]);
    h.frame(vec![key(egui::Key::A, false, egui::Modifiers::COMMAND)]);
    assert_eq!(h.project.graph.groups[0].description, "先頭");
    h.frame(vec![key(egui::Key::Enter, true, egui::Modifiers::NONE)]);
    h.frame(vec![key(egui::Key::Enter, false, egui::Modifiers::NONE)]);
    assert_eq!(h.project.graph.groups[0].description, "先頭\n");
    h.frame(vec![egui::Event::Text("二行目".into())]);
    assert_eq!(h.project.graph.groups[0].description, EDITED);
    let original = serde_json::to_vec(&h.project.graph).unwrap();

    let composing = h.frame(vec![
        egui::Event::Ime(egui::ImeEvent::Enabled),
        egui::Event::Ime(egui::ImeEvent::Preedit("みかくてい".into())),
    ]);
    assert!(shows_text(&composing, "先頭\n二行目みかくてい"));
    assert_eq!(serde_json::to_vec(&h.project.graph).unwrap(), original);
    h.frame(vec![egui::Event::Ime(egui::ImeEvent::Disabled)]);
    assert!(egui::Popup::is_id_open(&h.ctx, popup));
    assert_eq!(serde_json::to_vec(&h.project.graph).unwrap(), original);

    // Cancellation clears the TextEdit state; place the caret back at the
    // end without relying on egui's reconstructed cursor position.
    let input = h.find(EDITED);
    h.click(input, egui::PointerButton::Primary);
    let control = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
    h.frame(vec![key(egui::Key::End, true, control)]);
    h.frame(vec![key(egui::Key::End, false, control)]);
    h.frame(vec![
        egui::Event::Ime(egui::ImeEvent::Enabled),
        egui::Event::Ime(egui::ImeEvent::Preedit("かくてい".into())),
    ]);
    assert_eq!(serde_json::to_vec(&h.project.graph).unwrap(), original);
    h.frame(vec![
        key(egui::Key::Enter, true, egui::Modifiers::NONE),
        egui::Event::Ime(egui::ImeEvent::Commit("確定".into())),
    ]);
    h.frame(vec![key(egui::Key::Enter, false, egui::Modifiers::NONE)]);
    assert!(egui::Popup::is_id_open(&h.ctx, popup));
    assert_eq!(h.project.graph.groups[0].description, "先頭\n二行目確定");
    assert_eq!(h.project.graph.groups[0].name, "作品班");
}

#[test]
fn group_context_menu_color_swatch_commits_and_closes() {
    fn circle_center(shape: &egui::Shape, fill: Color32) -> Option<Pos2> {
        match shape {
            egui::Shape::Circle(circle) if circle.radius == 7. && circle.fill == fill => {
                Some(circle.center)
            }
            egui::Shape::Vec(children) => {
                children.iter().find_map(|shape| circle_center(shape, fill))
            }
            _ => None,
        }
    }

    let mut h = Harness::group("元の説明");
    let popup = h.open_group("作品班");
    let [r, g, b] = GROUP_COLORS[1];
    let fill = Color32::from_rgb(r, g, b);
    // egui fades its popup Area in. Wait for the final painted swatch
    // color before locating the actual clickable circle.
    h.time += f64::from(h.ctx.style().animation_time) + 0.05;
    h.frame(vec![]);
    let swatch = h
        .frame(vec![])
        .shapes
        .iter()
        .find_map(|shape| {
            circle_center(&shape.shape, fill).filter(|pos| shape.clip_rect.contains(*pos))
        })
        .expect("painted group color swatch");
    h.click(swatch, egui::PointerButton::Primary);
    assert_eq!(h.project.graph.groups[0].color, GROUP_COLORS[1]);
    assert!(!egui::Popup::is_id_open(&h.ctx, popup));
    assert_eq!(h.project.graph.groups[0].name, "作品班");
}
