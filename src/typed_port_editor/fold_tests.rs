//! Headless pointer fixtures for the opt-in editor's session-only folded rows.
use super::*;
use nodes::{model::Graph, persistence::Project};

struct Harness {
    editor: Editor,
    ctx: egui::Context,
    frame: eframe::Frame,
    width: f32,
    height: f32,
    ppp: f32,
}

fn text_center(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
    match shape {
        egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
        egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| text_center(s, label)),
        _ => None,
    }
}

fn visible(frame: &egui::FullOutput, label: &str) -> egui::Pos2 {
    frame
        .shapes
        .iter()
        .find_map(|s| text_center(&s.shape, label).filter(|pos| s.clip_rect.contains(*pos)))
        .unwrap_or_else(|| panic!("missing visible control: {label}"))
}

impl Harness {
    fn new(document: &PortProject, width: f32) -> Self {
        let editor = Editor {
            source: PathBuf::from("never-written-fold-fixture.morph"),
            session: PortSession::open_tagged(&document.encode().unwrap()).unwrap(),
            pending: None,
            filename: String::new(),
            copy_ime: CopyIme::default(),
            node_filter: NodeFilter::default(),
            folded_nodes: HashSet::new(),
            notice: String::new(),
            last_copy: None,
            close: CloseState::default(),
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        Self {
            editor,
            ctx,
            frame: eframe::Frame::_new_kittest(),
            width,
            height: 1000.,
            ppp: 1.,
        }
    }

    fn draw(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        let editor = &mut self.editor;
        let frame = &mut self.frame;
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(self.width, self.height),
            )),
            events,
            ..Default::default()
        };
        raw.viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(self.ppp);
        let output = self
            .ctx
            .run(raw, |ctx| eframe::App::update(editor, ctx, frame));
        assert!((output.pixels_per_point - self.ppp * self.ctx.zoom_factor()).abs() < 1e-4);
        output
    }

    fn click(&mut self, label: &str, button: egui::PointerButton) {
        let at = visible(&self.draw(vec![]), label);
        let event = |pressed| egui::Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = self.draw(vec![egui::Event::PointerMoved(at), event(true)]);
        let _ = self.draw(vec![event(false)]);
        let _ = self.draw(vec![]);
    }
}

#[test]
fn typed_fold_keeps_xyz_routes_selection_and_history() {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
    let a = graph.add(NodeKind::Add, [0.; 2]).unwrap();
    let b = graph.add(NodeKind::Add, [0.; 2]).unwrap();
    let point_title = node_caption(graph.node(point).unwrap(), "点");
    let a_title = node_caption(graph.node(a).unwrap(), "足し算");
    let b_title = node_caption(graph.node(b).unwrap(), "足し算");
    let x = PortRef {
        node: point,
        port: X_PORT,
    };
    let y = PortRef {
        node: point,
        port: Y_PORT,
    };
    let z = PortRef {
        node: point,
        port: Z_PORT,
    };
    let mut doc = PortProject::from_legacy(Project::new("fold fixture", graph)).unwrap();
    doc.connect(x, a, "a").unwrap();
    doc.connect(y, a, "b").unwrap();
    doc.connect(z, b, "a").unwrap();
    let mut h = Harness::new(&doc, 1400.);
    let before = h.editor.session.encoded().to_vec();
    let lease = h.editor.session.lease();
    let z_label = format!("#{point} 出力 Z");
    h.click(&z_label, egui::PointerButton::Primary);
    let expanded = h.draw(vec![]);
    let distance = |frame: &egui::FullOutput| {
        (visible(frame, &z_label).y - visible(frame, &point_title).y).abs()
    };
    let expanded_distance = distance(&expanded);
    assert!(expanded_distance > 10.);

    h.click(&point_title, egui::PointerButton::Secondary);
    h.click(&a_title, egui::PointerButton::Primary);
    assert_eq!(h.editor.folded_nodes, HashSet::from([point, a]));
    let compact = h.draw(vec![]);
    assert!(distance(&compact) < expanded_distance);
    for (_, axis) in AXES {
        visible(&compact, &format!("#{point} 出力 {axis}"));
        visible(&compact, &format!("← #{point} 出力 {axis}"));
    }
    visible(&compact, &format!("#{a} Aを差し替え"));
    visible(&compact, &format!("#{a} Bを差し替え"));
    visible(&compact, &format!("#{a} 入力 A の配線を外す"));
    visible(&compact, &format!("#{b} 入力 B"));
    assert_eq!(h.editor.pending.as_ref().map(|p| p.0), Some(z));
    assert_eq!(h.editor.session.encoded(), before);
    assert!(h.editor.session.lease_is_current(&lease));
    assert!(!h.editor.session.can_undo());

    // Unfold one node without affecting any other fold or the selected port.
    h.click(&point_title, egui::PointerButton::Primary);
    let restored = h.draw(vec![]);
    assert!((distance(&restored) - expanded_distance).abs() < 0.1);
    assert_eq!(h.editor.folded_nodes, HashSet::from([a]));
    assert_eq!(h.editor.pending.as_ref().map(|p| p.0), Some(z));
    h.click(&point_title, egui::PointerButton::Primary);
    h.click(&b_title, egui::PointerButton::Secondary);
    h.click(&format!("#{b} 入力 B"), egui::PointerButton::Primary);
    assert!(h.editor.pending.is_none());
    assert_eq!(h.editor.input_source(a, "a"), Some(x));
    assert_eq!(h.editor.input_source(a, "b"), Some(y));
    assert_eq!(h.editor.input_source(b, "a"), Some(z));
    assert_eq!(h.editor.input_source(b, "b"), Some(z));
    assert!(h.editor.session.can_undo());
    h.click("元に戻す", egui::PointerButton::Primary);
    assert_eq!(h.editor.session.encoded(), before);
    assert!(h.editor.session.can_redo());
    let after_undo = h.editor.session.lease();
    for title in [&point_title, &a_title, &b_title] {
        h.click(title, egui::PointerButton::Primary);
    }
    assert!(h.editor.folded_nodes.is_empty());
    assert_eq!(h.editor.session.encoded(), before);
    assert!(h.editor.session.lease_is_current(&after_undo));
    assert!(h.editor.session.can_redo());
    assert!(!h.editor.session.can_undo());
}

#[test]
fn typed_fold_wraps_ports_and_starts_expanded_in_a_new_editor() {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
    let target = graph.add(NodeKind::Add, [0.; 2]).unwrap();
    let point_title = node_caption(graph.node(point).unwrap(), "点");
    let target_title = node_caption(graph.node(target).unwrap(), "足し算");
    let mut doc = PortProject::from_legacy(Project::new("narrow fold", graph)).unwrap();
    doc.connect(
        PortRef {
            node: point,
            port: X_PORT,
        },
        target,
        "a",
    )
    .unwrap();
    let mut h = Harness::new(&doc, 480.);
    let before = h.editor.session.encoded().to_vec();
    h.click(&point_title, egui::PointerButton::Primary);
    h.click(&target_title, egui::PointerButton::Primary);
    let folded = h.draw(vec![]);
    for (_, axis) in AXES {
        visible(&folded, &format!("#{point} 出力 {axis}"));
    }
    visible(&folded, &format!("#{target} 入力 A"));
    visible(&folded, &format!("#{target} 入力 B"));
    visible(&folded, &format!("← #{point} 出力 X"));
    visible(&folded, &format!("#{target} 入力 A の配線を外す"));
    assert_eq!(h.editor.session.encoded(), before);
    assert!(!h.editor.session.can_undo());

    let fresh = Harness::new(&doc, 480.);
    assert!(fresh.editor.folded_nodes.is_empty());
    assert_eq!(fresh.editor.session.encoded(), before);
}

fn whole_label(frame: &egui::FullOutput, label: &str) -> bool {
    fn whole(shape: &egui::Shape, clip: egui::Rect, label: &str) -> bool {
        match shape {
            egui::Shape::Text(t) => {
                t.galley.text() == label
                    && !t.galley.elided
                    && clip.contains(t.pos)
                    && clip.contains(t.pos + t.galley.size())
            }
            egui::Shape::Vec(shapes) => shapes.iter().any(|s| whole(s, clip, label)),
            _ => false,
        }
    }
    frame
        .shapes
        .iter()
        .any(|s| whole(&s.shape, s.clip_rect, label))
}

#[test]
fn identical_z_ports_keep_their_source_in_the_menu_and_receipt() {
    for ppp in [1.5, 2.] {
        for first in [42, 104_242, 1_042_000_000_000_000_042] {
            let mut graph = Graph {
                next_id: first,
                ..Graph::default()
            };
            let left = graph.add(NodeKind::Point, [0.; 2]).unwrap();
            let right = graph.add(NodeKind::Point, [0.; 2]).unwrap();
            let target = graph.add(NodeKind::Add, [0.; 2]).unwrap();
            for source in [left, right] {
                graph.node_mut(source).unwrap().name = "寸法".into();
            }
            let mut doc = PortProject::from_legacy(Project::new("同名の点", graph)).unwrap();
            let z = |node| PortRef { node, port: Z_PORT };
            doc.connect(z(left), target, "a").unwrap();
            doc.connect(z(right), target, "b").unwrap();
            for (chosen, kept, removed, remaining) in
                [(left, right, "a", "b"), (right, left, "b", "a")]
            {
                let mut h = Harness::new(&doc, 360.);
                h.ppp = ppp;
                h.height = if first == 42 { 500. } else { 760. };
                h.ctx.style_mut(|style| style.animation_time = 0.);
                let before = h.editor.session.encoded().to_vec();
                let label = format!("#{chosen} 出力 Z");
                let tap = |h: &mut Harness, key| {
                    for pressed in [true, false] {
                        let _ = h.draw(vec![egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }]);
                    }
                };
                let _ = h.draw(vec![]);
                let mut focused = false;
                for _ in 0..18 {
                    tap(&mut h, egui::Key::Tab);
                    let f = h.draw(vec![]);
                    let at = visible(&f, &label);
                    if h.ctx
                        .memory(|m| m.focused())
                        .and_then(|id| h.ctx.read_response(id))
                        .is_some_and(|r| r.rect.center().distance(at) < 3.0)
                    {
                        assert!(whole_label(&f, &label));
                        focused = true;
                        break;
                    }
                }
                assert!(focused, "Tab failed for {label} at {ppp}");
                tap(&mut h, egui::Key::Enter);
                assert_eq!(h.editor.pending.as_ref().map(|p| p.0), Some(z(chosen)));
                assert!(whole_label(&h.draw(vec![]), &format!("選択中: {label}")));
                tap(&mut h, egui::Key::Escape);
                assert!(h.editor.pending.is_none());
                h.click(&label, egui::PointerButton::Secondary);
                let menu = h.draw(vec![]);
                let action = "この出力の配線をすべて外す（1 本）";
                assert!(whole_label(&menu, action));
                assert!(whole_label(&menu, "出力解除をキャンセル"));
                assert_eq!(h.editor.session.encoded(), before);
                let marked = whole_label(&menu, &format!("対象: {label}"));
                h.click(action, egui::PointerButton::Primary);
                let receipt = h.draw(vec![]);
                assert_eq!(h.editor.input_source(target, removed), None);
                assert_eq!(h.editor.input_source(target, remaining), Some(z(kept)));
                let identified =
                    whole_label(&receipt, &format!("{label} の配線を 1 本外しました。"));
                // The read-only declaration cards still report each exact route.
                h.height = 1200.;
                h.click("宣言順の出力一覧（表示のみ）", egui::PointerButton::Primary);
                let cards = h.draw(vec![]);
                let y = |label: &str| {
                    assert!(whole_label(&cards, label), "{label} clipped");
                    visible(&cards, label).y
                };
                let left_heading = y(&format!("#{left} 寸法"));
                let right_heading = y(&format!("#{right} 寸法"));
                let wired = y("Z · 数値 · 接続済み");
                let open = y("Z · 数値 · 未接続");
                let (left_z, right_z) = if chosen == left {
                    (open, wired)
                } else {
                    (wired, open)
                };
                assert!(left_heading < left_z && left_z < right_heading && right_heading < right_z);
                h.click("元に戻す", egui::PointerButton::Primary);
                assert_eq!(h.editor.session.encoded(), before);
                assert!(
                    marked && identified,
                    "{label} at {ppp}: menu={marked}, receipt={identified}"
                );
            }
        }
    }
}

#[test]
fn long_ids_wrap_whole_xyz_buttons_without_retargeting() {
    for ppp in [1.5, 2.] {
        for kind in [NodeKind::Point, NodeKind::ConstructVector] {
            let mut graph = Graph::default();
            let to = graph.add(NodeKind::Add, [220., 0.]).unwrap();
            graph.next_id = 1_042_000_000_000_000_042;
            let id = graph.add(kind, [0.; 2]).unwrap();
            let doc = PortProject::from_legacy(Project::new("長い番号", graph)).unwrap();
            for folded in [false, true] {
                let mut h = Harness::new(&doc, 360.);
                h.height = 560.;
                h.ppp = ppp;
                h.ctx.style_mut(|s| s.animation_time = 0.);
                if folded {
                    h.editor.folded_nodes.insert(id);
                }
                let bytes = h.editor.session.encoded().to_vec();
                let _ = h.draw(vec![]);
                let initial = h.draw(vec![]);
                let mut y = 0.;
                for (port, axis) in AXES {
                    let label = format!("#{id} 出力 {axis}");
                    assert!(
                        whole_label(&initial, &label),
                        "{label}, {ppp}, folded={folded}"
                    );
                    let at = visible(&initial, &label);
                    assert!(at.y > y, "captions should use separate rows");
                    y = at.y;
                    h.click(&label, egui::PointerButton::Primary);
                    assert_eq!(
                        h.editor.pending.as_ref().map(|s| s.0),
                        Some(PortRef { node: id, port })
                    );
                    assert_eq!(h.editor.session.encoded(), bytes);
                }
                h.click(&format!("#{to} 入力 A"), egui::PointerButton::Primary);
                assert_eq!(
                    h.editor.input_source(to, "a"),
                    Some(PortRef {
                        node: id,
                        port: Z_PORT
                    })
                );
                assert!(h.editor.pending.is_none());
                h.click("元に戻す", egui::PointerButton::Primary);
                assert_eq!(h.editor.session.encoded(), bytes);
            }
        }
    }
}

#[test]
fn zoomed_tab_reveals_the_exact_output_without_pinning_manual_scroll() {
    use egui::{Event, Key, Modifiers};
    for [width, height] in [[360., 560.], [360., 540.], [486., 675.]] {
        let mut graph = Graph::default();
        let receiver = graph.add(NodeKind::Add, [240., 0.]).unwrap();
        graph.next_id = 1_042_000_000_000_000_042;
        let first = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let next = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        for node in [first, next] {
            graph.node_mut(node).unwrap().name = "寸法".into();
        }
        let z = |node| PortRef { node, port: Z_PORT };
        let mut doc = PortProject::from_legacy(Project::new("同名の出力", graph)).unwrap();
        doc.connect(z(first), receiver, "a").unwrap();
        doc.connect(z(next), receiver, "b").unwrap();
        let mut h = Harness::new(&doc, width);
        h.height = height;
        h.ppp = 2.;
        h.ctx.style_mut(|s| s.animation_time = 0.);
        let before = h.editor.session.encoded().to_vec();
        let _ = h.draw(vec![]);
        h.ctx.set_zoom_factor(1.35);
        h.width /= 1.35;
        h.height /= 1.35;
        let _ = h.draw(vec![]);
        let start = h.draw(vec![]);
        assert!((start.pixels_per_point - 2.7).abs() < 0.001);
        let label = format!("#{next} 出力 Z");
        if width == 360. {
            assert!(!whole_label(&start, &label));
        }
        let key = |h: &mut Harness, key, modifiers| {
            for pressed in [true, false] {
                let _ = h.draw(vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                }]);
            }
        };
        // Filter, filename, scroll area, then two XYZ triples.
        for _ in 0..9 {
            key(&mut h, Key::Tab, Modifiers::NONE);
        }
        for _ in 0..4 {
            let _ = h.draw(vec![]);
        }
        let focused = h.draw(vec![]);
        let button = h
            .ctx
            .memory(|m| m.focused())
            .and_then(|id| h.ctx.read_response(id))
            .unwrap();
        let shown = whole_label(&focused, &label);
        key(&mut h, Key::Enter, Modifiers::NONE);
        assert_eq!(h.editor.pending.as_ref().map(|p| p.0), Some(z(next)));
        assert!(
            shown,
            "Enter selected invisible {label}: {:?} at {width}x{height}",
            button.rect
        );
        assert!(
            button.rect.contains(visible(&focused, &label)),
            "focused {:?} at {:?} for {width}x{height}",
            button.rect,
            visible(&focused, &label)
        );
        assert!(whole_label(&h.draw(vec![]), &format!("選択中: {label}")));
        key(&mut h, Key::Escape, Modifiers::NONE);
        assert!(h.editor.pending.is_none());
        for _ in 0..9 {
            key(&mut h, Key::Tab, Modifiers::NONE);
        }
        for _ in 0..3 {
            key(&mut h, Key::Tab, Modifiers::SHIFT);
        }
        for _ in 0..4 {
            let _ = h.draw(vec![]);
        }
        let previous = h.draw(vec![]);
        let name = format!("#{first} 出力 Z");
        assert!(whole_label(&previous, &name), "reverse Tab missed {name}");
        let active = h
            .ctx
            .memory(|m| m.focused())
            .and_then(|id| h.ctx.read_response(id))
            .unwrap();
        assert!(
            active.rect.contains(visible(&previous, &name)),
            "back {:?} at {:?} for {width}x{height}",
            active.rect,
            visible(&previous, &name)
        );
        let bottom = |h: &mut Harness| {
            let at = egui::pos2(h.width * 0.5, h.height - 22.);
            let _ = h.draw(vec![
                Event::PointerMoved(at),
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0., -1200.),
                    modifiers: Modifiers::NONE,
                },
            ]);
            for _ in 0..20 {
                let _ = h.draw(vec![]);
            }
            h.draw(vec![])
        };
        let disclosure = "宣言順の出力一覧（表示のみ）";
        assert!(whole_label(&bottom(&mut h), disclosure));
        h.click(disclosure, egui::PointerButton::Primary);
        let cards = bottom(&mut h);
        assert!(whole_label(&cards, "Z · 数値 · 接続済み"));
        if height >= 560. {
            assert!(whole_label(&cards, &format!("#{next} 寸法")));
        }
        assert_eq!(h.editor.session.encoded(), before);
        assert!(!h.editor.session.can_undo() && h.editor.pending.is_none());
    }
}

#[test]
fn zoomed_click_xyz_then_tab_must_reveal_the_replacement_before_enter() {
    use egui::{Event, Key, Modifiers, PointerButton};
    let mut obscured = Vec::new();
    for (width, height) in [(486., 675.), (360., 648.)] {
        let mut g = Graph::default();
        let receiver = g.add(NodeKind::Add, [240., 0.]).unwrap();
        g.next_id = 1_042_000_000_000_000_042;
        let chosen = g.add(NodeKind::Point, [0.; 2]).unwrap();
        let previous = g.add(NodeKind::Point, [0.; 2]).unwrap();
        for n in [chosen, previous] {
            g.node_mut(n).unwrap().name = "寸法".into();
        }
        let mut doc = PortProject::from_legacy(Project::new("差し替え先", g)).unwrap();
        let old_a = PortRef {
            node: previous,
            port: Z_PORT,
        };
        let old_b = PortRef {
            node: previous,
            port: X_PORT,
        };
        doc.connect(old_a, receiver, "a").unwrap();
        doc.connect(old_b, receiver, "b").unwrap();
        for (index, (port, axis)) in AXES.into_iter().enumerate() {
            let mut h = Harness::new(&doc, width);
            h.height = height;
            h.ppp = 2.;
            h.ctx.style_mut(|s| s.animation_time = 0.);
            let initial = h.editor.session.encoded().to_vec();
            let _ = h.draw(vec![]);
            h.ctx.set_zoom_factor(1.35);
            h.width /= 1.35;
            h.height /= 1.35;
            let _ = h.draw(vec![]);
            let ready = h.draw(vec![]);
            assert!((ready.pixels_per_point - 2.7).abs() < 0.001);
            let name = format!("#{chosen} 出力 {axis}");
            assert!(
                whole_label(&ready, &name),
                "{name} not visible at {width}x{height}"
            );
            let pos = visible(&ready, &name);
            let click = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            let _ = h.draw(vec![Event::PointerMoved(pos), click(true)]);
            assert!(h.editor.pending.is_none());
            let _ = h.draw(vec![click(false)]);
            let after = h.draw(vec![]);
            let selected = PortRef { node: chosen, port };
            assert_eq!(h.editor.pending.as_ref().map(|p| p.0), Some(selected));
            assert!(whole_label(&after, &format!("選択中: {name}")));
            assert_eq!(h.editor.session.encoded(), initial);
            let tap = |h: &mut Harness, key| {
                for pressed in [true, false] {
                    let _ = h.draw(vec![Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    }]);
                }
            };
            // Remaining axes of first source, second XYZ, then the existing A wire.
            for _ in 0..(6 - index) {
                tap(&mut h, Key::Tab);
            }
            for _ in 0..12 {
                let _ = h.draw(vec![]);
            }
            let held = h.draw(vec![]);
            let target = format!("#{receiver} Aを差し替え");
            let shown = whole_label(&held, &target);
            let focus = h
                .ctx
                .memory(|m| m.focused())
                .and_then(|id| h.ctx.read_response(id))
                .unwrap();
            let present = shown && focus.rect.contains(visible(&held, &target));
            assert_eq!(h.editor.session.encoded(), initial);
            assert_eq!(h.editor.input_source(receiver, "a"), Some(old_a));
            if index == 2 && present {
                // Manual scrolling may hide the target again. Enter must first
                // reveal it, without consuming the pending wire.
                let pos = egui::pos2(h.width * 0.5, h.height - 22.);
                let _ = h.draw(vec![
                    Event::PointerMoved(pos),
                    Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0., 1200.),
                        modifiers: Modifiers::NONE,
                    },
                ]);
                for _ in 0..20 {
                    let _ = h.draw(vec![]);
                }
                assert!(!whole_label(&h.draw(vec![]), &target));
                // Holding the same key as the target comes into view is
                // still one activation, even if the OS sends autorepeat.
                let key = if width > 400. { Key::Enter } else { Key::Space };
                let held = |pressed, repeat| Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat,
                    modifiers: Modifiers::NONE,
                };
                let _ = h.draw(vec![held(true, false)]);
                assert_eq!(h.editor.input_source(receiver, "a"), Some(old_a));
                assert_eq!(h.editor.pending.as_ref().map(|p| p.0), Some(selected));
                for _ in 0..4 {
                    let _ = h.draw(vec![]);
                }
                assert!(whole_label(&h.draw(vec![]), &target));
                let _ = h.draw(vec![held(true, true)]);
                let _ = h.draw(vec![held(false, false)]);
                assert_eq!(h.editor.input_source(receiver, "a"), Some(old_a));
                assert_eq!(h.editor.pending.as_ref().map(|p| p.0), Some(selected));
                assert_eq!(h.editor.session.encoded(), initial);
            }
            tap(&mut h, Key::Enter);
            assert_eq!(h.editor.input_source(receiver, "a"), Some(selected));
            assert_eq!(h.editor.input_source(receiver, "b"), Some(old_b));
            assert!(h.editor.pending.is_none() && h.editor.session.can_undo());
            let reopened = PortProject::decode(h.editor.session.encoded()).unwrap();
            assert!(
                reopened
                    .wires
                    .iter()
                    .any(|w| w.to == receiver && w.input == "a" && w.from == selected)
            );
            h.click("元に戻す", PointerButton::Primary);
            assert_eq!(h.editor.session.encoded(), initial);
            if !present {
                obscured.push((width, height, axis));
            }
        }
    }
    assert!(
        obscured.is_empty(),
        "Enter replaced an unseen target in {obscured:?}"
    );
}

#[test]
fn deep_query_navigation_never_resumes_the_previous_results_scroll() {
    use egui::{Event, Key, Modifiers, PointerButton};
    let mut g = Graph::default();
    for (kind, name) in [
        (NodeKind::Point, "寸法の基点"),
        (NodeKind::Add, "寸法の合計"),
    ] {
        for i in 0..263 {
            let id = g.add(kind, [0., i as f32 * 100.]).unwrap();
            g.node_mut(id).unwrap().name = name.into();
        }
    }
    let mut doc = PortProject::from_legacy(Project::new("寸法の一覧", g)).unwrap();
    let old = PortRef {
        node: 1,
        port: X_PORT,
    };
    let next = PortRef {
        node: 0,
        port: Z_PORT,
    };
    for id in [263, 525] {
        doc.connect(old, id, "a").unwrap();
    }
    let before = doc.encode().unwrap();
    let mut h = Harness::new(&doc, 360.);
    h.height = 600.;
    h.ppp = 2.;
    let _ = h.draw(vec![]);
    h.click("#0 出力 Z", PointerButton::Primary);
    let key = |key, pressed, modifiers| Event::Key {
        key,
        pressed,
        modifiers,
        physical_key: None,
        repeat: false,
    };
    let query = |h: &mut Harness, text: &str| {
        for pressed in [true, false] {
            let _ = h.draw(vec![key(Key::F, pressed, Modifiers::COMMAND)]);
        }
        let _ = h.draw(vec![key(Key::A, true, Modifiers::COMMAND)]);
        let out = h.draw(vec![
            key(Key::A, false, Modifiers::COMMAND),
            Event::Paste(text.into()),
        ]);
        assert_eq!(h.editor.node_filter.applied, text);
        out
    };
    let down = |p| key(Key::ArrowDown, p, Modifiers::NONE);
    let enter = |p| key(Key::Enter, p, Modifiers::NONE);

    // With Z pending, Down jumps over 256 sources to the first matching input.
    // Refine before the former animated jump would have reached that row.
    let _ = query(&mut h, "寸法");
    let _ = h.draw(vec![down(true)]);
    let _ = h.draw(vec![down(false)]);
    for _ in 0..5 {
        let _ = h.draw(vec![]);
    }
    let top = "#263 Aを差し替え";
    assert!(whole_label(&query(&mut h, "合計"), top));
    for _ in 0..20 {
        assert!(
            whole_label(&h.draw(vec![]), top),
            "old scroll displaced the new matches"
        );
    }
    assert_eq!(h.editor.pending.as_ref().map(|p| p.0), Some(next));
    assert_eq!(h.editor.session.encoded(), before);
    assert!(!h.editor.session.can_undo());

    // A fresh activation still targets only the late full-width ID match.
    assert!(whole_label(&query(&mut h, "＃５２５"), "#525 Aを差し替え"));
    let _ = h.draw(vec![down(true), enter(true)]);
    let _ = h.draw(vec![down(false), enter(false)]);
    assert_eq!(h.editor.session.encoded(), before);
    let _ = h.draw(vec![enter(true)]);
    let _ = h.draw(vec![enter(false)]);
    doc.replace_input_wire(Some(old), Some(next), 525, "a")
        .unwrap();
    assert_eq!(h.editor.session.encoded(), doc.encode().unwrap());
    h.click("元に戻す", PointerButton::Primary);
    assert_eq!(h.editor.session.encoded(), before);
}

#[test]
fn filtered_dispatch_shows_read_only_outputs_without_stealing_the_pending_wire() {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
    let left = graph.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
    let right = graph.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
    let sum = graph.add(NodeKind::Add, [0.; 2]).unwrap();
    for id in [left, right] {
        graph.node_mut(id).unwrap().name = "寸法".into();
    }
    let mut doc = PortProject::from_legacy(Project::new("同名の振り分け", graph)).unwrap();
    let b = PortRef {
        node: right,
        port: nodes::multi_port::DISPATCH_B_PORT,
    };
    doc.connect(b, sum, "a").unwrap();
    let mut h = Harness::new(&doc, 360.);
    h.ppp = 2.;
    h.height = 600.;
    h.click(&format!("#{point} 出力 Z"), egui::PointerButton::Primary);
    h.click("ノード名または #番号", egui::PointerButton::Primary);
    let output = h.draw(vec![egui::Event::Paste("＃２".into())]);
    assert!(whole_label(&output, &format!("#{right} 寸法")));
    assert!(!whole_label(&output, &format!("#{left} 寸法")));
    assert!(whole_label(&output, "A · データ · 未接続"));
    assert!(whole_label(&output, "B · データ · 接続済み"));
    assert!(
        h.ctx
            .memory(|m| m.has_focus(egui::Id::new("typed-port-node-filter")))
    );
    assert_eq!(
        h.editor.pending.as_ref().map(|p| p.0),
        Some(PortRef {
            node: point,
            port: Z_PORT
        })
    );
    assert_eq!(h.editor.session.encoded(), doc.encode().unwrap());
    assert!(!h.editor.session.can_undo());
}

#[test]
fn hidden_disconnect_reveals_the_input_before_a_fresh_key_can_remove_it() {
    use egui::{Event, Key, Modifiers};
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
    let target = graph.add(NodeKind::Add, [0.; 2]).unwrap();
    for _ in 0..12 {
        graph.add(NodeKind::Add, [0.; 2]).unwrap();
    }
    let mut doc = PortProject::from_legacy(Project::new("入力の配線", graph)).unwrap();
    let a = PortRef {
        node: source,
        port: nodes::multi_port::DISPATCH_A_PORT,
    };
    let b = PortRef {
        node: source,
        port: nodes::multi_port::DISPATCH_B_PORT,
    };
    doc.connect(a, target, "a").unwrap();
    doc.connect(b, target, "b").unwrap();
    let before = doc.encode().unwrap();
    let mut h = Harness::new(&doc, 360.);
    h.height = 600.;
    h.ppp = 2.;
    let key = |key, pressed, repeat| Event::Key {
        key,
        pressed,
        repeat,
        physical_key: None,
        modifiers: Modifiers::NONE,
    };
    let _ = h.draw(vec![]);
    // Filter, filename, scroll area, then remove the A wire.
    for _ in 0..4 {
        let _ = h.draw(vec![key(Key::Tab, true, false)]);
        let _ = h.draw(vec![key(Key::Tab, false, false)]);
    }
    let label = format!("#{target} 入力 A の配線を外す");
    let at = visible(&h.draw(vec![]), &label);
    let focused = h.ctx.memory(|m| m.focused()).unwrap();
    let button = h.ctx.read_response(focused).unwrap();
    assert!(button.rect.center().distance(at) < 3.);
    let _ = h.draw(vec![
        Event::PointerMoved(egui::pos2(180., 580.)),
        Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0., -1400.),
            modifiers: Modifiers::NONE,
        },
    ]);
    for _ in 0..20 {
        let _ = h.draw(vec![]);
    }
    assert!(!whole_label(&h.draw(vec![]), &label));
    let _ = h.draw(vec![key(Key::Enter, true, false)]);
    assert_eq!(h.editor.input_source(target, "a"), Some(a));
    for _ in 0..4 {
        let _ = h.draw(vec![]);
    }
    assert!(whole_label(&h.draw(vec![]), &label));
    let _ = h.draw(vec![key(Key::Enter, true, true)]);
    let _ = h.draw(vec![key(Key::Enter, false, false)]);
    assert_eq!(h.editor.session.encoded(), before);
    assert!(!h.editor.session.can_undo());
    let _ = h.draw(vec![key(Key::Enter, true, false)]);
    let _ = h.draw(vec![key(Key::Enter, false, false)]);
    assert_eq!(h.editor.input_source(target, "a"), None);
    assert_eq!(h.editor.input_source(target, "b"), Some(b));
    h.click("元に戻す", egui::PointerButton::Primary);
    assert_eq!(h.editor.session.encoded(), before);
}
