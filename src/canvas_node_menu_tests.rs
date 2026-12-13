//! Exercise the real egui node header menu, not a second command implementation.
use super::*;
use egui::{Event, Key, Modifiers, PointerButton};
use nodes::model::{Tree, Value};

const ORIGINAL_NAME: &str = "original rename target";

struct Fixture {
    ctx: egui::Context,
    canvas: GraphCanvas,
    project: Project,
    other: NodeId,
    target: NodeId,
}

impl Fixture {
    fn new() -> Self {
        let ctx = egui::Context::default();
        theme::configure(&ctx, theme::Mode::Melt);
        let mut graph = Graph::default();
        let other = graph.add(NodeKind::Number, [45., 70.]).unwrap();
        let target = graph.add(NodeKind::Add, [335., 70.]).unwrap();
        graph.connect(other, target, "a").unwrap();
        graph.node_mut(target).unwrap().name = ORIGINAL_NAME.into();
        graph.node_mut(target).unwrap().preview = true;
        let mut project = Project::new("node menu", graph);
        project.pan = [0., 0.];
        project.zoom = 1.;
        let mut canvas = GraphCanvas::default();
        canvas.select_only(other);
        let mut fixture = Self {
            ctx,
            canvas,
            project,
            other,
            target,
        };
        fixture.frame(vec![]);
        fixture
    }

    fn frame(&mut self, events: Vec<Event>) -> (egui::FullOutput, CanvasOutcome) {
        let mut outcome = CanvasOutcome::default();
        let output = self.ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1100., 760.))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    outcome = self.canvas.show(ui, &mut self.project, None, false);
                });
            },
        );
        (output, outcome)
    }

    fn click(&mut self, pos: Pos2, button: PointerButton) -> CanvasOutcome {
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![Event::PointerButton {
            pos,
            button,
            pressed: true,
            modifiers: Modifiers::NONE,
        }]);
        self.frame(vec![Event::PointerButton {
            pos,
            button,
            pressed: false,
            modifiers: Modifiers::NONE,
        }])
        .1
    }

    fn open(&mut self) -> egui::FullOutput {
        let before = self.project.graph.clone();
        let selected = self.canvas.selected.clone();
        let node = self.project.graph.node(self.target).unwrap();
        let rect = self.canvas.last_rect.unwrap();
        let start = to_screen(node.position, rect, self.project.pan, self.project.zoom);
        let result = self.click(
            start + egui::vec2(48., 19.) * self.project.zoom,
            PointerButton::Secondary,
        );
        assert_actions(&result, &[]);
        let (output, result) = self.frame(vec![]);
        assert_actions(&result, &[]);
        assert_eq!(self.project.graph, before);
        assert_eq!(self.canvas.selected, selected);
        output
    }

    fn choose(&mut self, label: &str) -> CanvasOutcome {
        let output = self.open();
        let point = find_text(&output, label).unwrap_or_else(|| panic!("missing menu: {label}"));
        let outcome = self.click(point, PointerButton::Primary);
        let (closed, next) = self.frame(vec![]);
        assert_actions(&next, &[]);
        assert!(find_text(&closed, label).is_none(), "menu must close");
        outcome
    }
}

fn find_text(output: &egui::FullOutput, expected: &str) -> Option<Pos2> {
    fn find(shape: &Shape, expected: &str) -> Option<Pos2> {
        match shape {
            Shape::Text(text) if text.galley.text() == expected => {
                Some(text.visual_bounding_rect().center())
            }
            Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, expected)),
            _ => None,
        }
    }
    // Search from the top: the node card title may show the same text as the
    // menu's name editor now that titles are measured by width (#1639).
    output.shapes.iter().rev().find_map(|shape| {
        find(&shape.shape, expected).filter(|point| shape.clip_rect.contains(*point))
    })
}

fn assert_actions(out: &CanvasOutcome, expected: &[&str]) {
    let mut actions = Vec::new();
    for (set, label) in [
        (out.duplicate, "duplicate"),
        (out.delete.is_some(), "delete"),
        (out.toggle_off, "toggle_off"),
        (out.bake, "bake"),
        (out.unbake, "unbake"),
        (out.view_values, "values"),
        (out.group, "group"),
        (out.help.is_some(), "help"),
    ] {
        if set {
            actions.push(label);
        }
    }
    assert_eq!(actions, expected);
    assert!(out.error.is_none());
    assert!(out.add_at.is_none());
    assert!(out.add_note_at.is_none());
    assert!(out.drop_wire.is_none());
    assert!(!out.help_index && !out.open_templates);
    assert!(out.coordinates.is_none());
}

#[test]
fn node_menu_existing_single_node_commands_dispatch_once_to_the_clicked_node() {
    for (label, expected, selects_target) in [
        ("このノードを選択", "", true),
        ("このノードを複製", "duplicate", true),
        ("このノードを削除", "delete", false),
        ("値を見る", "values", true),
        ("値として固定", "bake", true),
        ("このノードのヘルプ", "help", false),
        ("無効にする（出力なし）", "toggle_off", true),
        ("グループにする", "group", true),
    ] {
        let mut f = Fixture::new();
        let before = f.project.graph.clone();
        let result = f.choose(label);
        if expected.is_empty() {
            assert_actions(&result, &[]);
        } else {
            assert_actions(&result, &[expected]);
        }
        assert_eq!(result.delete, (expected == "delete").then_some(f.target));
        assert_eq!(result.help, (expected == "help").then_some(NodeKind::Add));
        assert_eq!(
            f.canvas.selected,
            BTreeSet::from([if selects_target { f.target } else { f.other }])
        );
        // Canvas emits intents; the existing App remains responsible for edits.
        assert_eq!(f.project.graph, before);
    }
}

#[test]
fn node_menu_selection_commands_preserve_existing_multi_selection_scope() {
    for (label, expected) in [
        ("選択ノードの有効／無効を切り替え", "toggle_off"),
        ("選択ノードをグループにする", "group"),
    ] {
        let mut f = Fixture::new();
        f.project.graph.node_mut(f.other).unwrap().off = true;
        let selected = BTreeSet::from([f.other, f.target]);
        f.canvas.selected = selected.clone();
        let before = f.project.graph.clone();
        let result = f.choose(label);
        assert_actions(&result, &[expected]);
        assert_eq!(f.canvas.selected, selected);
        assert_eq!(f.project.graph, before);
    }
}

#[test]
fn node_menu_state_specific_enable_and_unbake_keep_existing_intents() {
    let mut f = Fixture::new();
    f.project.graph.node_mut(f.target).unwrap().off = true;
    let result = f.choose("有効にする");
    assert_actions(&result, &["toggle_off"]);
    assert_eq!(f.canvas.selected, BTreeSet::from([f.target]));

    let mut f = Fixture::new();
    f.project
        .graph
        .bake_node(f.target, &Tree::single(Value::Number(2.)))
        .unwrap();
    let before = f.project.graph.clone();
    let result = f.choose("固定を解除");
    assert_actions(&result, &["unbake"]);
    assert_eq!(f.canvas.selected, BTreeSet::from([f.target]));
    assert_eq!(f.project.graph, before);
}

#[test]
fn node_menu_preview_toggles_only_clicked_node_and_keeps_selection() {
    let mut f = Fixture::new();
    f.canvas.selected = BTreeSet::from([f.other, f.target]);
    let selected = f.canvas.selected.clone();
    let mut expected = f.project.graph.clone();
    for (label, visible) in [
        ("3D プレビューを隠す", false),
        ("3D プレビューを表示", true),
    ] {
        let result = f.choose(label);
        assert_actions(&result, &[]);
        expected.node_mut(f.target).unwrap().preview = visible;
        assert_eq!(f.project.graph, expected);
        assert_eq!(f.canvas.selected, selected);
    }
}

#[test]
fn node_menu_name_editor_reuses_validation_without_touching_other_nodes() {
    let mut f = Fixture::new();
    let mut expected = f.project.graph.clone();
    let output = f.open();
    let point = find_text(&output, ORIGINAL_NAME).expect("existing name editor is in the menu");
    let result = f.click(point, PointerButton::Primary);
    assert_actions(&result, &[]);
    assert!(f.ctx.wants_keyboard_input());
    for (name, accepted) in [("新しい名前".to_owned(), true), ("形".repeat(171), false)] {
        let (_, result) = f.frame(vec![
            Event::Key {
                key: Key::A,
                physical_key: Some(Key::A),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND,
            },
            Event::Paste(name.clone()),
        ]);
        assert_actions(&result, &[]);
        if accepted {
            expected.node_mut(f.target).unwrap().name = name;
        }
        assert_eq!(f.project.graph, expected);
        assert!(f.project.validate().is_ok());
        assert_eq!(f.canvas.selected, BTreeSet::from([f.other]));
    }
    let (_, result) = f.frame(vec![Event::Key {
        key: Key::Escape,
        physical_key: Some(Key::Escape),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    assert_actions(&result, &[]);
    let (closed, _) = f.frame(vec![]);
    assert!(find_text(&closed, "このノードを削除").is_none());
    assert_eq!(f.project.graph, expected);
}
